use crate::display::{draw, format as fmt, style, table};
use anyhow::{Context, Result};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ARCH_MIRROR_STATUS_URL: &str = "https://archlinux.org/mirrors/status/json/";

#[derive(Debug, Clone, Deserialize)]
pub struct MirrorStatusResponse {
    pub urls: Vec<MirrorEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MirrorEntry {
    pub url: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub country_code: String,
    #[serde(default)]
    pub completion_pct: Option<f64>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub last_sync: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MirrorFilter {
    pub countries: Vec<String>,
    pub https_only: bool,
    pub max_age_hours: i64,
}

impl Default for MirrorFilter {
    fn default() -> Self {
        Self {
            countries: Vec::new(),
            https_only: true,
            max_age_hours: 24,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalGeo {
    pub country_code: String,
    pub lat: f64,
    pub lon: f64,
    pub nearby_countries: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RankedMirror {
    pub url: String,
    pub country: String,
    pub country_code: String,
    pub score: f64,
    pub latency_ms: u64,
    pub bytes_per_sec: f64,
}

#[derive(Debug, Clone)]
pub struct ZoneEntry {
    pub countries: Vec<String>,
    pub lat: f64,
    pub lon: f64,
    pub tz: String,
}

/// Parse ISO 6709 coordinates from zone1970.tab (`±DDMM±DDDMM` or `±DDMMSS±DDDMMSS`).
pub fn parse_iso6709(raw: &str) -> Option<(f64, f64)> {
    let bytes = raw.as_bytes();
    if bytes.len() < 11 {
        return None;
    }
    let split = bytes[1..]
        .iter()
        .position(|&b| b == b'+' || b == b'-')
        .map(|i| i + 1)?;
    let lat = parse_dms(&raw[..split], 2)?;
    let lon = parse_dms(&raw[split..], 3)?;
    Some((lat, lon))
}

fn parse_dms(part: &str, deg_digits: usize) -> Option<f64> {
    let sign = match part.as_bytes().first()? {
        b'+' => 1.0,
        b'-' => -1.0,
        _ => return None,
    };
    let digits = &part[1..];
    if digits.len() != deg_digits + 2 && digits.len() != deg_digits + 4 {
        return None;
    }
    let deg: f64 = digits[..deg_digits].parse().ok()?;
    let min: f64 = digits[deg_digits..deg_digits + 2].parse().ok()?;
    let sec: f64 = if digits.len() == deg_digits + 4 {
        digits[deg_digits + 2..].parse().ok()?
    } else {
        0.0
    };
    Some(sign * (deg + min / 60.0 + sec / 3600.0))
}

/// Parse `/usr/share/zoneinfo/zone1970.tab` content into timezone entries.
pub fn parse_zone1970_tab(content: &str) -> Vec<ZoneEntry> {
    let mut out = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut cols = line.split('\t');
        let Some(cc_col) = cols.next() else { continue };
        let Some(coord_col) = cols.next() else { continue };
        let Some(tz_col) = cols.next() else { continue };
        let Some((lat, lon)) = parse_iso6709(coord_col) else { continue };
        let countries: Vec<String> = cc_col
            .split(',')
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty())
            .collect();
        if countries.is_empty() {
            continue;
        }
        out.push(ZoneEntry {
            countries,
            lat,
            lon,
            tz: tz_col.trim().to_string(),
        });
    }
    out
}

/// Great-circle distance in kilometers between two latitude/longitude points.
pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6371.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    2.0 * r * a.sqrt().atan2((1.0 - a).max(0.0).sqrt())
}

/// Build `LocalGeo` from a timezone name (e.g. `Asia/Jakarta`) and `zone1970.tab` entries.
pub fn geo_from_timezone(tz: &str, zones: &[ZoneEntry]) -> Option<LocalGeo> {
    let entry = zones.iter().find(|z| z.tz == tz)?;
    let country_code = entry.countries.first()?.clone();

    let mut min_dist: HashMap<String, f64> = HashMap::new();
    for z in zones {
        let d = haversine_km(entry.lat, entry.lon, z.lat, z.lon);
        for cc in &z.countries {
            if cc == &country_code {
                continue;
            }
            min_dist
                .entry(cc.clone())
                .and_modify(|cur| {
                    if d < *cur {
                        *cur = d;
                    }
                })
                .or_insert(d);
        }
    }

    let mut ordered: Vec<(String, f64)> = min_dist.into_iter().collect();
    ordered.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

    Some(LocalGeo {
        country_code,
        lat: entry.lat,
        lon: entry.lon,
        nearby_countries: ordered.into_iter().map(|(cc, _)| cc).collect(),
    })
}

/// Detect the local country and nearest countries offline via `/etc/localtime`
/// and `/usr/share/zoneinfo/zone1970.tab`.
pub fn detect_local_geo() -> Option<LocalGeo> {
    let tz = detect_timezone_name()?;
    let tab = std::fs::read_to_string("/usr/share/zoneinfo/zone1970.tab").ok()?;
    let zones = parse_zone1970_tab(&tab);
    geo_from_timezone(&tz, &zones)
}

fn detect_timezone_name() -> Option<String> {
    if let Ok(target) = std::fs::canonicalize("/etc/localtime") {
        let s = target.to_string_lossy();
        if let Some((_, rest)) = s.split_once("zoneinfo/") {
            let trimmed = rest
                .strip_prefix("posix/")
                .or_else(|| rest.strip_prefix("right/"))
                .unwrap_or(rest);
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if let Ok(tz) = std::env::var("TZ") {
        let trimmed = tz.trim().trim_start_matches(':');
        if trimmed.contains('/') {
            return Some(trimmed.to_string());
        }
    }
    None
}

pub fn fetch_status(url: &str) -> Result<Vec<MirrorEntry>> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(15))
        .user_agent(&format!("waka/{}", crate::version::PKG_VERSION))
        .build();
    let resp: MirrorStatusResponse = agent
        .get(url)
        .call()
        .with_context(|| format!("failed to fetch mirror status from {url}"))?
        .into_json()
        .context("failed to parse mirror status JSON")?;
    Ok(resp.urls)
}

fn is_safe_mirror_url(url: &str) -> bool {
    let valid_scheme = url.starts_with("https://") || url.starts_with("http://");
    valid_scheme && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn is_worldwide(m: &MirrorEntry) -> bool {
    m.country_code.trim().is_empty()
        || m.country.eq_ignore_ascii_case("worldwide")
        || m.url.contains("geo.mirror.pkgbuild.com")
}

pub fn filter_mirrors(
    mirrors: Vec<MirrorEntry>,
    filter: &MirrorFilter,
    now: DateTime<Utc>,
) -> Vec<MirrorEntry> {
    let wanted_countries: Vec<String> = filter
        .countries
        .iter()
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty())
        .collect();
    let cutoff = now - ChronoDuration::hours(filter.max_age_hours);

    let mut filtered: Vec<MirrorEntry> = mirrors
        .into_iter()
        .filter(|m| m.active)
        .filter(|m| is_safe_mirror_url(&m.url))
        .filter(|m| m.completion_pct.unwrap_or(0.0) >= 0.999)
        .filter(|m| {
            if filter.https_only {
                m.protocol.eq_ignore_ascii_case("https")
            } else {
                m.protocol.eq_ignore_ascii_case("https") || m.protocol.eq_ignore_ascii_case("http")
            }
        })
        .filter(|m| {
            if wanted_countries.is_empty() {
                return true;
            }
            let code = m.country_code.to_ascii_uppercase();
            let name = m.country.to_ascii_uppercase();
            wanted_countries.iter().any(|w| w == &code || w == &name)
        })
        .filter(|m| {
            let Some(ts) = m.last_sync.as_deref() else {
                return false;
            };
            DateTime::parse_from_rfc3339(ts)
                .map(|dt| dt.with_timezone(&Utc) >= cutoff)
                .unwrap_or(false)
        })
        .collect();

    filtered.sort_by(|a, b| {
        let sa = a.score.unwrap_or(f64::INFINITY);
        let sb = b.score.unwrap_or(f64::INFINITY);
        sa.total_cmp(&sb).then_with(|| a.url.cmp(&b.url))
    });
    filtered
}

/// Select candidate mirrors to benchmark.
///
/// - Explicit `--country`: returns all matching mirrors in those countries.
/// - `--global` or no local geo: selects diverse mirrors round-robin across
///   countries (prioritizing Worldwide CDNs) up to `max_candidates`.
/// - Default with detected `LocalGeo`: includes all mirrors in the local
///   country, all `Worldwide` mirrors, and fills up to `max_candidates` from
///   geographically nearest countries (up to 4 mirrors per neighbor).
pub fn select_candidates(
    mirrors: Vec<MirrorEntry>,
    filter: &MirrorFilter,
    local_geo: Option<&LocalGeo>,
    global: bool,
    max_candidates: usize,
    now: DateTime<Utc>,
) -> Vec<MirrorEntry> {
    let filtered = filter_mirrors(mirrors, filter, now);
    if !filter.countries.is_empty() {
        return filtered;
    }

    let limit = max_candidates.max(1);
    let mut selected: Vec<MirrorEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    fn push_unique(selected: &mut Vec<MirrorEntry>, seen: &mut HashSet<String>, m: &MirrorEntry) -> bool {
        if seen.insert(m.url.clone()) {
            selected.push(m.clone());
            true
        } else {
            false
        }
    }

    if !global && let Some(geo) = local_geo {
        // 1. All active synced mirrors in the detected local country.
        for m in &filtered {
            if m.country_code.eq_ignore_ascii_case(&geo.country_code) {
                push_unique(&mut selected, &mut seen, m);
            }
        }
        // 2. All active synced Worldwide / geo-routed CDNs.
        for m in &filtered {
            if is_worldwide(m) {
                push_unique(&mut selected, &mut seen, m);
            }
        }
        // 3. Nearest neighboring countries in ascending physical distance order.
        if selected.len() < limit {
            for cc in &geo.nearby_countries {
                if selected.len() >= limit {
                    break;
                }
                let mut added_from_cc = 0usize;
                for m in &filtered {
                    if selected.len() >= limit || added_from_cc >= 4 {
                        break;
                    }
                    if m.country_code.eq_ignore_ascii_case(cc)
                        && push_unique(&mut selected, &mut seen, m)
                    {
                        added_from_cc += 1;
                    }
                }
            }
        }
        return selected;
    }

    // Global mode: Worldwide CDNs first, then round-robin across countries.
    for m in &filtered {
        if selected.len() >= limit {
            break;
        }
        if is_worldwide(m) {
            push_unique(&mut selected, &mut seen, m);
        }
    }

    let mut by_country: Vec<(String, Vec<&MirrorEntry>)> = Vec::new();
    let mut cc_index: HashMap<String, usize> = HashMap::new();
    for m in &filtered {
        if seen.contains(&m.url) {
            continue;
        }
        let key = m.country_code.to_ascii_uppercase();
        if let Some(&idx) = cc_index.get(&key) {
            by_country[idx].1.push(m);
        } else {
            cc_index.insert(key.clone(), by_country.len());
            by_country.push((key, vec![m]));
        }
    }

    let mut round = 0usize;
    while selected.len() < limit {
        let mut progressed = false;
        for (_, group) in &by_country {
            if selected.len() >= limit {
                break;
            }
            if let Some(m) = group.get(round)
                && push_unique(&mut selected, &mut seen, m)
            {
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
        round += 1;
    }

    selected
}

fn probe_latency(agent: &ureq::Agent, mirror: &MirrorEntry) -> Option<u64> {
    let base = mirror.url.trim_end_matches('/');
    let probe_url = format!("{base}/lastsync");
    let start = Instant::now();
    let resp = agent.get(&probe_url).call().ok()?;
    if resp.status() >= 400 {
        return None;
    }
    let _ = resp.into_string().ok()?;
    Some(start.elapsed().as_millis() as u64)
}

fn probe_throughput(
    agent: &ureq::Agent,
    mirror: &MirrorEntry,
    latency_ms: u64,
    arch: &str,
) -> Option<RankedMirror> {
    let base = mirror.url.trim_end_matches('/');
    let db_url = format!("{base}/core/os/{arch}/core.db");
    let start = Instant::now();
    let resp = agent.get(&db_url).call().ok()?;
    if resp.status() >= 400 {
        return None;
    }
    let mut reader = resp.into_reader().take(2 * 1024 * 1024);
    let mut buf = [0u8; 16384];
    let mut total_bytes = 0usize;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => total_bytes += n,
            Err(_) => return None,
        }
    }
    if total_bytes == 0 {
        return None;
    }
    let elapsed = start.elapsed().as_secs_f64().max(0.001);
    let bytes_per_sec = total_bytes as f64 / elapsed;
    Some(RankedMirror {
        url: mirror.url.clone(),
        country: if mirror.country.is_empty() {
            "Worldwide".to_string()
        } else {
            mirror.country.clone()
        },
        country_code: mirror.country_code.clone(),
        score: mirror.score.unwrap_or(0.0),
        latency_ms,
        bytes_per_sec,
    })
}

/// Two-stage parallel mirror benchmark:
/// 1. Fast `/lastsync` RTT check across candidates.
/// 2. Real `core/os/<arch>/core.db` throughput benchmark on the fastest
///    responding mirrors (matching `reflector --sort rate`).
pub fn benchmark_mirrors(
    candidates: &[MirrorEntry],
    max_candidates: usize,
    on_progress: impl Fn(usize, usize) + Sync,
) -> Vec<RankedMirror> {
    let slice = &candidates[..candidates.len().min(max_candidates)];
    if slice.is_empty() {
        return Vec::new();
    }
    let arch = std::env::consts::ARCH;
    let stage1_total = slice.len();
    let next_idx = AtomicUsize::new(0);
    let stage1_done = AtomicUsize::new(0);
    let stage1_ok: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());
    let stage1_workers = stage1_total.min(8);

    // Reserve progress units: stage1_total + up to min(stage1_total, 16) for stage 2.
    let stage2_cap = stage1_total.min(20);
    let est_total = stage1_total + stage2_cap;

    std::thread::scope(|scope| {
        for _ in 0..stage1_workers {
            scope.spawn(|| {
                let agent = ureq::AgentBuilder::new()
                    .timeout_connect(Duration::from_millis(2500))
                    .timeout_read(Duration::from_millis(2500))
                    .user_agent(&format!("waka/{}", crate::version::PKG_VERSION))
                    .build();
                loop {
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= stage1_total {
                        break;
                    }
                    if let Some(ms) = probe_latency(&agent, &slice[idx]) {
                        crate::lock_or_recover(&stage1_ok).push((idx, ms));
                    }
                    let done = stage1_done.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(done, est_total);
                }
            });
        }
    });

    let mut live = stage1_ok.into_inner().unwrap_or_else(|e| e.into_inner());
    if live.is_empty() {
        return Vec::new();
    }
    live.sort_by_key(|&(_, ms)| ms);
    live.truncate(stage2_cap);

    let stage2_total = live.len();
    let final_total = stage1_total + stage2_total;
    let next_s2 = AtomicUsize::new(0);
    let stage2_done = AtomicUsize::new(0);
    let results: Mutex<Vec<RankedMirror>> = Mutex::new(Vec::new());
    let stage2_workers = stage2_total.min(6);

    std::thread::scope(|scope| {
        for _ in 0..stage2_workers {
            scope.spawn(|| {
                let agent = ureq::AgentBuilder::new()
                    .timeout_connect(Duration::from_secs(4))
                    .timeout_read(Duration::from_secs(5))
                    .user_agent(&format!("waka/{}", crate::version::PKG_VERSION))
                    .build();
                loop {
                    let pos = next_s2.fetch_add(1, Ordering::Relaxed);
                    if pos >= stage2_total {
                        break;
                    }
                    let (idx, latency_ms) = live[pos];
                    if let Some(ranked) = probe_throughput(&agent, &slice[idx], latency_ms, arch) {
                        crate::lock_or_recover(&results).push(ranked);
                    }
                    let done = stage1_total + stage2_done.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(done, final_total);
                }
            });
        }
    });

    let mut out = results.into_inner().unwrap_or_else(|e| e.into_inner());
    out.sort_by(|a, b| {
        b.bytes_per_sec
            .total_cmp(&a.bytes_per_sec)
            .then_with(|| a.latency_ms.cmp(&b.latency_ms))
            .then_with(|| a.score.total_cmp(&b.score))
    });
    out
}

/// Parse mirror selection strings like `"1 2 3"`, `"1-5"`, `"1,3,5"`, or `"all"`.
/// Returns `Ok(None)` when the user enters `q` to abort.
pub fn parse_selection(input: &str, max: usize, default_count: usize) -> Result<Option<Vec<usize>>> {
    let trimmed = input.trim();
    if trimmed.eq_ignore_ascii_case("q") || trimmed.eq_ignore_ascii_case("quit") {
        return Ok(None);
    }
    if trimmed.is_empty() {
        let count = default_count.min(max);
        return Ok(Some((0..count).collect()));
    }
    if trimmed.eq_ignore_ascii_case("all") {
        return Ok(Some((0..max).collect()));
    }

    let mut indices = Vec::new();
    for token in trimmed.split(|c: char| c.is_whitespace() || c == ',') {
        if token.is_empty() {
            continue;
        }
        if let Some((a, b)) = token.split_once('-') {
            let start: usize = a
                .parse()
                .map_err(|_| anyhow::anyhow!("invalid mirror range '{token}'"))?;
            let end: usize = b
                .parse()
                .map_err(|_| anyhow::anyhow!("invalid mirror range '{token}'"))?;
            if start == 0 || end == 0 || start > end || end > max {
                return Err(anyhow::anyhow!("mirror range '{token}' out of bounds (1-{max})"));
            }
            for n in start..=end {
                let idx = n - 1;
                if !indices.contains(&idx) {
                    indices.push(idx);
                }
            }
        } else {
            let n: usize = token
                .parse()
                .map_err(|_| anyhow::anyhow!("invalid mirror index '{token}'"))?;
            if n == 0 || n > max {
                return Err(anyhow::anyhow!("mirror index '{token}' out of bounds (1-{max})"));
            }
            let idx = n - 1;
            if !indices.contains(&idx) {
                indices.push(idx);
            }
        }
    }
    if indices.is_empty() {
        return Err(anyhow::anyhow!("no mirrors selected"));
    }
    Ok(Some(indices))
}

pub fn format_mirrorlist(mirrors: &[RankedMirror]) -> String {
    let mut out = String::new();
    out.push_str("##\n");
    out.push_str(&format!(
        "## Arch Linux mirrorlist generated by waka ({})\n",
        Utc::now().format("%Y-%m-%d %H:%M:%S UTC")
    ));
    out.push_str("##\n\n");
    for m in mirrors {
        if !is_safe_mirror_url(&m.url) {
            continue;
        }
        let base = m.url.trim_end_matches('/');
        let country = draw::sanitize(&m.country);
        let speed = fmt::format_speed(m.bytes_per_sec);
        out.push_str(&format!(
            "# {} ({}, {} ms)\nServer = {base}/$repo/os/$arch\n",
            country, speed, m.latency_ms
        ));
    }
    out
}

/// Write mirrorlist atomically via a unique temp file in the target directory,
/// backing up any existing file to `<path>.bak`.
pub fn write_mirrorlist(path: &Path, content: &str) -> Result<Option<PathBuf>> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .with_context(|| format!("failed to create {}", parent.display()))?;
    let backup = if path.exists() {
        let bak = PathBuf::from(format!("{}.bak", path.display()));
        std::fs::copy(path, &bak)
            .with_context(|| format!("failed to back up {} to {}", path.display(), bak.display()))?;
        Some(bak)
    } else {
        None
    };
    let mut tmp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("failed to create temporary file in {}", parent.display()))?;
    std::io::Write::write_all(&mut tmp, content.as_bytes())
        .with_context(|| format!("failed to write temporary mirrorlist in {}", parent.display()))?;
    tmp.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o644))
        .with_context(|| format!("failed to set permissions on {}", path.display()))?;
    tmp.persist(path)
        .map_err(|e| anyhow::anyhow!("failed to replace {}: {}", path.display(), e.error))?;
    Ok(backup)
}

pub fn mirror_table_lines(mirrors: &[RankedMirror], w: usize) -> Vec<String> {
    if mirrors.is_empty() || w < 4 {
        return Vec::new();
    }
    let sep = if w < 3 {
        "\u{2500}".repeat(w)
    } else {
        format!(" {} ", "\u{2500}".repeat(w - 2))
    };
    let idx_w = mirrors.len().to_string().len().max(2);
    let lat_w = 7;
    let speed_w = 11;
    let country_w = 9;
    let mut out = Vec::new();

    if w >= 68 {
        let url_w = w.saturating_sub(idx_w + country_w + speed_w + lat_w + 10).max(12);
        let header = format!(
            " {}  {}  {}  {}  {} ",
            table::pad(&style::bold("#"), idx_w, true),
            table::pad(&style::bold("Mirror"), url_w, false),
            table::pad(&style::bold("Country"), country_w, false),
            table::pad(&style::bold("Speed"), speed_w, true),
            table::pad(&style::bold("Latency"), lat_w, true),
        );
        out.push(draw::truncate(&header, w));
        out.push(sep.clone());
        for (i, m) in mirrors.iter().enumerate() {
            let num = style::bold(&(i + 1).to_string());
            let url = style::green(&draw::sanitize(m.url.trim_end_matches('/')));
            let country = draw::sanitize(if m.country_code.is_empty() {
                &m.country
            } else {
                &m.country_code
            });
            let speed = style::green(&fmt::format_speed(m.bytes_per_sec));
            let latency = style::cyan(&format!("{} ms", m.latency_ms));
            let row = format!(
                " {}  {}  {}  {}  {} ",
                table::pad(&num, idx_w, true),
                table::pad(&url, url_w, false),
                table::pad(&country, country_w, false),
                table::pad(&speed, speed_w, true),
                table::pad(&latency, lat_w, true),
            );
            out.push(draw::truncate(&row, w));
        }
        out.push(sep);
    } else if w >= 42 {
        let url_w = w.saturating_sub(idx_w + speed_w + lat_w + 8).max(8);
        let header = format!(
            " {}  {}  {}  {} ",
            table::pad(&style::bold("#"), idx_w, true),
            table::pad(&style::bold("Mirror"), url_w, false),
            table::pad(&style::bold("Speed"), speed_w, true),
            table::pad(&style::bold("Latency"), lat_w, true),
        );
        out.push(draw::truncate(&header, w));
        out.push(sep.clone());
        for (i, m) in mirrors.iter().enumerate() {
            let num = style::bold(&(i + 1).to_string());
            let url = style::green(&draw::sanitize(m.url.trim_end_matches('/')));
            let speed = style::green(&fmt::format_speed(m.bytes_per_sec));
            let latency = style::cyan(&format!("{} ms", m.latency_ms));
            let row = format!(
                " {}  {}  {}  {} ",
                table::pad(&num, idx_w, true),
                table::pad(&url, url_w, false),
                table::pad(&speed, speed_w, true),
                table::pad(&latency, lat_w, true),
            );
            out.push(draw::truncate(&row, w));
        }
        out.push(sep);
    } else {
        let url_w = w.saturating_sub(idx_w + speed_w + 6).max(6);
        let header = format!(
            " {}  {}  {} ",
            table::pad(&style::bold("#"), idx_w, true),
            table::pad(&style::bold("Mirror"), url_w, false),
            table::pad(&style::bold("Speed"), speed_w, true),
        );
        out.push(draw::truncate(&header, w));
        out.push(sep.clone());
        for (i, m) in mirrors.iter().enumerate() {
            let num = style::bold(&(i + 1).to_string());
            let url = style::green(&draw::sanitize(m.url.trim_end_matches('/')));
            let speed = style::green(&fmt::format_speed(m.bytes_per_sec));
            let row = format!(
                " {}  {}  {} ",
                table::pad(&num, idx_w, true),
                table::pad(&url, url_w, false),
                table::pad(&speed, speed_w, true),
            );
            out.push(draw::truncate(&row, w));
        }
        out.push(sep);
    }
    out
}

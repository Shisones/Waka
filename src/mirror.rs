use crate::display::{draw, style, table};
use anyhow::{Context, Result};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Deserialize;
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
pub struct RankedMirror {
    pub url: String,
    pub country: String,
    pub country_code: String,
    pub score: f64,
    pub latency_ms: u64,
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

pub fn filter_mirrors(mirrors: Vec<MirrorEntry>, filter: &MirrorFilter, now: DateTime<Utc>) -> Vec<MirrorEntry> {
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

fn probe_mirror(agent: &ureq::Agent, mirror: &MirrorEntry) -> Option<RankedMirror> {
    let base = mirror.url.trim_end_matches('/');
    let probe_url = format!("{base}/lastsync");
    let start = Instant::now();
    let resp = agent.get(&probe_url).call().ok()?;
    if resp.status() >= 400 {
        return None;
    }
    let _ = resp.into_string().ok()?;
    let latency_ms = start.elapsed().as_millis() as u64;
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
    })
}

pub fn benchmark_mirrors(
    candidates: &[MirrorEntry],
    max_candidates: usize,
    on_progress: impl Fn(usize, usize) + Sync,
) -> Vec<RankedMirror> {
    let slice = &candidates[..candidates.len().min(max_candidates)];
    if slice.is_empty() {
        return Vec::new();
    }
    let total = slice.len();
    let next_idx = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    let results: Mutex<Vec<RankedMirror>> = Mutex::new(Vec::new());
    let workers = total.min(6);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let agent = ureq::AgentBuilder::new()
                    .timeout_connect(Duration::from_secs(3))
                    .timeout_read(Duration::from_secs(3))
                    .user_agent(&format!("waka/{}", crate::version::PKG_VERSION))
                    .build();
                loop {
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= total {
                        break;
                    }
                    if let Some(ranked) = probe_mirror(&agent, &slice[idx])
                        && let Ok(mut guard) = results.lock()
                    {
                        guard.push(ranked);
                    }
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(done, total);
                }
            });
        }
    });

    let mut out = results.into_inner().unwrap_or_default();
    out.sort_by(|a, b| {
        a.latency_ms
            .cmp(&b.latency_ms)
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
        let base = m.url.trim_end_matches('/');
        out.push_str(&format!(
            "# {} ({} ms, score {:.1})\nServer = {base}/$repo/os/$arch\n",
            m.country, m.latency_ms, m.score
        ));
    }
    out
}

/// Write mirrorlist atomically, backing up any existing file to `<path>.bak`.
pub fn write_mirrorlist(path: &Path, content: &str) -> Result<Option<PathBuf>> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let backup = if path.exists() {
        let bak = PathBuf::from(format!("{}.bak", path.display()));
        std::fs::copy(path, &bak)
            .with_context(|| format!("failed to back up {} to {}", path.display(), bak.display()))?;
        Some(bak)
    } else {
        None
    };
    let tmp = PathBuf::from(format!("{}.waka.tmp", path.display()));
    std::fs::write(&tmp, content)
        .with_context(|| format!("failed to write {}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .with_context(|| format!("failed to replace {}", path.display()))?;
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
    let score_w = 5;
    let country_w = 9;
    let mut out = Vec::new();

    if w >= 60 {
        let url_w = w.saturating_sub(idx_w + country_w + score_w + lat_w + 10).max(12);
        let header = format!(
            " {}  {}  {}  {}  {} ",
            table::pad(&style::bold("#"), idx_w, true),
            table::pad(&style::bold("Mirror"), url_w, false),
            table::pad(&style::bold("Country"), country_w, false),
            table::pad(&style::bold("Score"), score_w, true),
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
            let score = format!("{:.1}", m.score);
            let latency = style::cyan(&format!("{} ms", m.latency_ms));
            let row = format!(
                " {}  {}  {}  {}  {} ",
                table::pad(&num, idx_w, true),
                table::pad(&url, url_w, false),
                table::pad(&country, country_w, false),
                table::pad(&score, score_w, true),
                table::pad(&latency, lat_w, true),
            );
            out.push(draw::truncate(&row, w));
        }
        out.push(sep);
    } else {
        let url_w = w.saturating_sub(idx_w + lat_w + 6).max(8);
        let header = format!(
            " {}  {}  {} ",
            table::pad(&style::bold("#"), idx_w, true),
            table::pad(&style::bold("Mirror"), url_w, false),
            table::pad(&style::bold("Latency"), lat_w, true),
        );
        out.push(draw::truncate(&header, w));
        out.push(sep.clone());
        for (i, m) in mirrors.iter().enumerate() {
            let num = style::bold(&(i + 1).to_string());
            let url = style::green(&draw::sanitize(m.url.trim_end_matches('/')));
            let latency = style::cyan(&format!("{} ms", m.latency_ms));
            let row = format!(
                " {}  {}  {} ",
                table::pad(&num, idx_w, true),
                table::pad(&url, url_w, false),
                table::pad(&latency, lat_w, true),
            );
            out.push(draw::truncate(&row, w));
        }
        out.push(sep);
    }
    out
}

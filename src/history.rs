use crate::display::{draw, style, table};
use anyhow::{Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PkgRecord {
    pub name: String,
    pub version: String,
    #[serde(default = "default_reason")]
    pub reason: String,
}

fn default_reason() -> String {
    "explicit".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeRecord {
    pub name: String,
    pub old_version: String,
    pub new_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: u64,
    pub date: String,
    pub command: Vec<String>,
    pub requested_by: String,
    #[serde(default)]
    pub installed: Vec<PkgRecord>,
    #[serde(default)]
    pub removed: Vec<PkgRecord>,
    #[serde(default)]
    pub upgraded: Vec<UpgradeRecord>,
    #[serde(default)]
    pub downgraded: Vec<UpgradeRecord>,
}

impl HistoryEntry {
    pub fn altered_count(&self) -> usize {
        self.installed.len() + self.removed.len() + self.upgraded.len() + self.downgraded.len()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryJournal {
    #[serde(default)]
    pub entries: Vec<HistoryEntry>,
}

#[derive(Debug, Default, Clone)]
pub struct TransactionSnapshot {
    pub installed: Vec<PkgRecord>,
    pub removed: Vec<PkgRecord>,
    pub upgraded: Vec<UpgradeRecord>,
    pub downgraded: Vec<UpgradeRecord>,
}

impl TransactionSnapshot {
    pub fn is_empty(&self) -> bool {
        self.installed.is_empty()
            && self.removed.is_empty()
            && self.upgraded.is_empty()
            && self.downgraded.is_empty()
    }

    pub fn capture(h: &alpm::Alpm, explicit: &[String], as_deps: bool) -> Self {
        let local = h.localdb();
        let mut snap = Self::default();
        for pkg in h.trans_add() {
            let name = pkg.name().to_string();
            let new_ver = pkg.version().to_string();
            match local.pkg(name.as_str()) {
                Ok(old) => {
                    let old_ver = old.version().to_string();
                    match alpm::vercmp(new_ver.as_str(), old_ver.as_str()) {
                        Ordering::Greater => snap.upgraded.push(UpgradeRecord {
                            name,
                            old_version: old_ver,
                            new_version: new_ver,
                        }),
                        Ordering::Less => snap.downgraded.push(UpgradeRecord {
                            name,
                            old_version: old_ver,
                            new_version: new_ver,
                        }),
                        Ordering::Equal => {}
                    }
                }
                Err(_) => {
                    let is_explicit = !as_deps && explicit.iter().any(|e| e == &name);
                    snap.installed.push(PkgRecord {
                        name,
                        version: new_ver,
                        reason: if is_explicit { "explicit" } else { "depend" }.to_string(),
                    });
                }
            }
        }
        for pkg in h.trans_remove() {
            let reason = match pkg.reason() {
                alpm::PackageReason::Explicit => "explicit",
                alpm::PackageReason::Depend => "depend",
            };
            snap.removed.push(PkgRecord {
                name: pkg.name().to_string(),
                version: pkg.version().to_string(),
                reason: reason.to_string(),
            });
        }
        snap
    }
}

pub fn load_journal(path: &Path) -> Result<HistoryJournal> {
    if !path.exists() {
        return Ok(HistoryJournal::default());
    }
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(HistoryJournal::default());
    }
    serde_json::from_str(&raw).with_context(|| format!("failed to parse {}", path.display()))
}

pub fn save_journal(path: &Path, journal: &HistoryJournal) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .with_context(|| format!("failed to create {}", parent.display()))?;
    let data = serde_json::to_string_pretty(journal)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("failed to create temporary file in {}", parent.display()))?;
    std::io::Write::write_all(&mut tmp, data.as_bytes())
        .with_context(|| format!("failed to write temporary journal in {}", parent.display()))?;
    tmp.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o644))
        .with_context(|| format!("failed to set permissions on {}", path.display()))?;
    tmp.persist(path)
        .map_err(|e| anyhow::anyhow!("failed to update {}: {}", path.display(), e.error))?;
    Ok(())
}

pub fn current_user() -> String {
    std::env::var("SUDO_USER")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("USER").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "root".to_string())
}

pub fn current_command() -> Vec<String> {
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(first) = args.first_mut() {
        *first = "waka".to_string();
    }
    args
}

pub fn record_entry(path: &Path, command: Vec<String>, snap: TransactionSnapshot) -> Result<Option<u64>> {
    if snap.is_empty() {
        return Ok(None);
    }
    let mut journal = load_journal(path).unwrap_or_default();
    let id = journal.entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
    journal.entries.push(HistoryEntry {
        id,
        date: Utc::now().format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        command,
        requested_by: current_user(),
        installed: snap.installed,
        removed: snap.removed,
        upgraded: snap.upgraded,
        downgraded: snap.downgraded,
    });
    save_journal(path, &journal)?;
    Ok(Some(id))
}

pub fn record_current(snap: TransactionSnapshot) {
    let path = crate::constants::history_file();
    if let Err(e) = record_entry(&path, current_command(), snap) {
        eprintln!(
            "  {} failed to record history: {}",
            style::yellow("warn"),
            draw::sanitize(&e.to_string())
        );
    }
}

/// Locate a cached `.pkg.tar*` archive matching `name` and `version`.
pub fn find_cached_archive(cachedirs: &[PathBuf], name: &str, version: &str) -> Option<PathBuf> {
    let no_epoch = version
        .split_once(':')
        .map(|(_, v)| v)
        .unwrap_or(version);
    let prefixes = [format!("{name}-{version}-"), format!("{name}-{no_epoch}-")];
    for dir in cachedirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.ends_with(".sig") || fname.ends_with(".part") {
                continue;
            }
            if !(fname.contains(".pkg.tar.") || fname.ends_with(".pkg.tar")) {
                continue;
            }
            if prefixes.iter().any(|p| fname.starts_with(p)) {
                return Some(path);
            }
        }
    }
    None
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayPlan {
    pub remove: Vec<String>,
    pub archives: Vec<(String, PathBuf, bool)>,
    pub sync_install: Vec<(String, bool)>,
    pub missing_archives: Vec<(String, String)>,
}

/// Build the inverse transaction plan for `waka history undo <id>`.
pub fn plan_undo(entry: &HistoryEntry, cachedirs: &[PathBuf]) -> ReplayPlan {
    let mut plan = ReplayPlan::default();
    for pkg in &entry.installed {
        plan.remove.push(pkg.name.clone());
    }
    for pkg in &entry.removed {
        let as_dep = pkg.reason == "depend";
        if let Some(archive) = find_cached_archive(cachedirs, &pkg.name, &pkg.version) {
            plan.archives.push((pkg.name.clone(), archive, as_dep));
        } else {
            plan.sync_install.push((pkg.name.clone(), as_dep));
        }
    }
    for up in entry.upgraded.iter().chain(entry.downgraded.iter()) {
        if let Some(archive) = find_cached_archive(cachedirs, &up.name, &up.old_version) {
            plan.archives.push((up.name.clone(), archive, false));
        } else {
            plan.missing_archives.push((up.name.clone(), up.old_version.clone()));
        }
    }
    plan
}

/// Build the replay transaction plan for `waka history redo <id>`.
pub fn plan_redo(entry: &HistoryEntry, cachedirs: &[PathBuf]) -> ReplayPlan {
    let mut plan = ReplayPlan::default();
    for pkg in &entry.removed {
        plan.remove.push(pkg.name.clone());
    }
    for pkg in &entry.installed {
        let as_dep = pkg.reason == "depend";
        if let Some(archive) = find_cached_archive(cachedirs, &pkg.name, &pkg.version) {
            plan.archives.push((pkg.name.clone(), archive, as_dep));
        } else {
            plan.sync_install.push((pkg.name.clone(), as_dep));
        }
    }
    for up in entry.upgraded.iter().chain(entry.downgraded.iter()) {
        if let Some(archive) = find_cached_archive(cachedirs, &up.name, &up.new_version) {
            plan.archives.push((up.name.clone(), archive, false));
        } else {
            plan.sync_install.push((up.name.clone(), false));
        }
    }
    plan
}

pub fn history_table_lines(entries: &[HistoryEntry], w: usize) -> Vec<String> {
    if entries.is_empty() || w < 4 {
        return Vec::new();
    }
    let sep = if w < 3 {
        "\u{2500}".repeat(w)
    } else {
        format!(" {} ", "\u{2500}".repeat(w - 2))
    };
    let mut out = Vec::new();

    if w >= 68 {
        let id_w = entries
            .iter()
            .map(|e| e.id.to_string().len())
            .max()
            .unwrap_or(2)
            .max(2);
        let date_w = 23;
        let alt_w = 7;
        let user_w = entries
            .iter()
            .map(|e| draw::display_width(&draw::sanitize(&e.requested_by)))
            .max()
            .unwrap_or(12)
            .clamp(4, 14);
        let fixed = id_w + date_w + alt_w + user_w + 10;
        let cmd_w = w.saturating_sub(fixed).max(10);

        let header = format!(
            " {}  {}  {}  {}  {} ",
            table::pad(&style::bold("ID"), id_w, true),
            table::pad(&style::bold("Command"), cmd_w, false),
            table::pad(&style::bold("Date and Time"), date_w, false),
            table::pad(&style::bold("Altered"), alt_w, true),
            table::pad(&style::bold("Requested-By"), user_w, false),
        );
        out.push(draw::truncate(&header, w));
        out.push(sep.clone());

        for entry in entries {
            let id = style::bold(&entry.id.to_string());
            let cmd = draw::sanitize(&entry.command.join(" "));
            let date = style::dim(&draw::sanitize(&entry.date));
            let altered = entry.altered_count().to_string();
            let user = draw::sanitize(&entry.requested_by);
            let row = format!(
                " {}  {}  {}  {}  {} ",
                table::pad(&id, id_w, true),
                table::pad(&cmd, cmd_w, false),
                table::pad(&date, date_w, false),
                table::pad(&altered, alt_w, true),
                table::pad(&user, user_w, false),
            );
            out.push(draw::truncate(&row, w));
        }
        out.push(sep);
    } else {
        let id_w = entries
            .iter()
            .map(|e| e.id.to_string().len())
            .max()
            .unwrap_or(2)
            .max(2);
        let alt_w = 4;
        let cmd_w = w.saturating_sub(id_w + alt_w + 6).max(6);
        let header = format!(
            " {}  {}  {} ",
            table::pad(&style::bold("ID"), id_w, true),
            table::pad(&style::bold("Command"), cmd_w, false),
            table::pad(&style::bold("Alt"), alt_w, true),
        );
        out.push(draw::truncate(&header, w));
        out.push(sep.clone());
        for entry in entries {
            let id = style::bold(&entry.id.to_string());
            let cmd = draw::sanitize(&entry.command.join(" "));
            let altered = entry.altered_count().to_string();
            let row = format!(
                " {}  {}  {} ",
                table::pad(&id, id_w, true),
                table::pad(&cmd, cmd_w, false),
                table::pad(&altered, alt_w, true),
            );
            out.push(draw::truncate(&row, w));
        }
        out.push(sep);
    }
    out
}

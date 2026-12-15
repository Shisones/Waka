use crate::alpm::transaction;
use crate::display::{db, draw, render, style};
use anyhow::Result;
use std::sync::{Arc, Mutex};

struct DbLockGuard;

impl Drop for DbLockGuard {
    fn drop(&mut self) {
        crate::clear_lockfile();
    }
}

/// Claim the lock while libalpm updates sync databases.
pub(crate) fn with_db_lock<T>(f: impl FnOnce() -> T) -> T {
    let lock = crate::constants::lock_file();
    if let Some(path) = lock.to_str() {
        crate::set_lockfile(path);
    }
    let _guard = DbLockGuard;
    f()
}

/// Synchronize pacman sync databases and print the final progress bars.
pub(crate) fn sync_databases(h: &mut alpm::Alpm, force: bool) -> Result<()> {
    let state = Arc::new(Mutex::new(db::DbSyncState::default()));
    {
        let mut s = crate::lock_or_recover(&state);
        for syncdb in h.syncdbs() {
            s.bytes.insert(syncdb.name().to_string(), (0, 0));
        }
    }
    let cb = Arc::clone(&state);
    h.set_dl_cb(cb, |fname, event, arc| {
        if let Ok(mut s) = arc.lock() {
            match event.event() {
                alpm::DownloadEvent::Init(_) => s.update(fname, 0, 0),
                alpm::DownloadEvent::Progress(p) => s.update(fname, p.downloaded, p.total),
                alpm::DownloadEvent::Completed(c) => s.update(fname, c.total, c.total),
                _ => {}
            }
        }
    });

    with_db_lock(|| h.syncdbs_mut().update(force))
        .map_err(|e| anyhow::anyhow!("database update failed: {}", e))?;

    let names: Vec<String> = h.syncdbs().iter().map(|d| d.name().to_string()).collect();
    let mut b = crate::lock_or_recover(&state);
    b.done();
    for line in db::db_sync_lines(&b.bytes, &names) {
        println!("{line}");
    }
    Ok(())
}

pub(crate) fn detail_from_prep_err(e: alpm::PrepareError<'_>) -> Option<String> {
    match e.data() {
        Some(alpm::PrepareData::UnsatisfiedDeps(deps)) => Some(
            deps.iter()
                .map(|d| format!("{} (needs {})", d.target(), d.depend()))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        Some(alpm::PrepareData::ConflictingDeps(deps)) => Some(
            deps.iter()
                .map(|d| format!("{} conflicts {}", d.package1().name(), d.package2().name()))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        Some(alpm::PrepareData::PkgInvalidArch(pkgs)) => Some(format!(
            "invalid architecture: {}",
            pkgs.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
        )),
        _ => None,
    }
}

/// Format a file conflict entry.
pub fn format_file_conflict(
    target: &str,
    file: &str,
    conflict_type: alpm::FileConflictType,
    other: Option<&str>,
) -> String {
    let target = draw::sanitize(target);
    let file = draw::sanitize(file);
    match conflict_type {
        alpm::FileConflictType::Filesystem => {
            if let Some(owner) = other.filter(|s| !s.is_empty()) {
                format!("{file} exists in filesystem (owned by {})", draw::sanitize(owner))
            } else {
                format!("{file} exists in filesystem (target: {target})")
            }
        }
        alpm::FileConflictType::Target => {
            if let Some(other) = other.filter(|s| !s.is_empty()) {
                format!("{file} exists in both {target} and {}", draw::sanitize(other))
            } else {
                format!("{file} conflicts in {target}")
            }
        }
    }
}

fn commit_detail(e: &alpm::CommitError) -> String {
    match e.data() {
        // alpm 5.x types CommitData::FileConflict as AlpmList<&Conflict> even
        // though libalpm populates alpm_fileconflict_t entries; cast back.
        Some(alpm::CommitData::FileConflict(list)) => {
            let items: Vec<String> = list
                .iter()
                .map(|raw| {
                    let fc = unsafe { &*(raw as *const alpm::Conflict as *const alpm::FileConflict) };
                    format_file_conflict(
                        fc.target(),
                        fc.file(),
                        fc.conflict_type(),
                        fc.conflicting_target(),
                    )
                })
                .collect();
            if items.is_empty() {
                e.to_string()
            } else {
                format!("file conflict: {}", items.join(", "))
            }
        }
        Some(alpm::CommitData::PkgInvalid(list)) => {
            format!("invalid package: {}", list.iter().collect::<Vec<_>>().join(", "))
        }
        _ => e.to_string(),
    }
}


pub(crate) fn commit_epilogue(
    shared: &Arc<Mutex<render::DownloadState>>,
    tx: transaction::TransactionGuard<'_>,
    commit_result: Result<(), alpm::CommitError>,
    filter: &str,
) -> Result<()> {
    tx.finish();
    let interrupted = transaction::was_interrupted();
    {
        let mut state = crate::lock_or_recover(shared);
        state.phase = true;
        state.log.retain(|l| !l.contains(filter));
        match &commit_result {
            _ if interrupted => state.log.push(style::red("Aborted.").to_string()),
            Ok(_) => state.log.push(style::green("Transaction completed successfully").to_string()),
            Err(e) => state.log.push(format!("{}: {}", style::red("Failed"), commit_detail(e))),
        }
        state.render_force();
    }
    if interrupted {
        return Err(crate::aborted());
    }
    commit_result.map_err(|e| anyhow::anyhow!("commit failed: {}", commit_detail(&e)))?;
    Ok(())
}


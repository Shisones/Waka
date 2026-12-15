use crate::alpm::conf::PacmanPaths;
use std::path::PathBuf;
use std::sync::RwLock;

/// Root filesystem prefix (empty for live system, can be set for chroot).
pub(crate) const ROOT: &str = "";

/// Path to pacman configuration file.
pub fn pacman_conf() -> PathBuf {
    PathBuf::from(format!("{ROOT}/etc/pacman.conf"))
}

static PATHS: RwLock<Option<PacmanPaths>> = RwLock::new(None);

/// Record the directories read from pacman.conf.
pub fn set_paths(paths: PacmanPaths) {
    if let Ok(mut guard) = PATHS.write() {
        *guard = Some(paths);
    }
}

fn paths() -> PacmanPaths {
    PATHS.read().ok().and_then(|guard| guard.clone()).unwrap_or_default()
}

/// Path to pacman log file.
pub fn pacman_log() -> PathBuf {
    PathBuf::from(paths().log_file)
}

/// Path to the package cache directory.
pub fn cache_dir() -> PathBuf {
    PathBuf::from(paths().cache_dir)
}

/// Path to the pacman database directory.
pub fn db_path() -> PathBuf {
    PathBuf::from(paths().db_path)
}

/// Path to the pacman database lock file.
pub fn lock_file() -> PathBuf {
    db_path().join("db.lck")
}

/// Path to the GNUPG directory used for package signature verification.
pub fn gpg_dir() -> PathBuf {
    PathBuf::from(paths().gpg_dir)
}

/// Path to Waka's structured transaction history journal.
pub fn history_file() -> PathBuf {
    PathBuf::from(paths().history_file)
}

/// Path to the system mirrorlist.
pub fn mirrorlist() -> PathBuf {
    PathBuf::from(format!(
        "{}/etc/pacman.d/mirrorlist",
        paths().root.trim_end_matches('/')
    ))
}

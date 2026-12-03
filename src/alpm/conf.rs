use alpm::SigLevel;

/// Match `Key = Value` (or `Key=Value`, tabs, extra spaces) like pacman.
pub fn option_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (name, value) = line.split_once('=')?;
    if name.trim() == key {
        Some(value.trim())
    } else {
        None
    }
}

/// Pacman's built-in default: `Required TrustedOnly`.
pub fn default_siglevel() -> SigLevel {
    SigLevel::PACKAGE | SigLevel::DATABASE
}

/// Apply one SigLevel value on top of an existing level.
pub fn apply_siglevel(mut level: SigLevel, val: &str) -> SigLevel {
    let package_trust = SigLevel::PACKAGE_MARGINAL_OK | SigLevel::PACKAGE_UNKNOWN_OK;
    let database_trust = SigLevel::DATABASE_MARGINAL_OK | SigLevel::DATABASE_UNKNOWN_OK;
    for part in val.split_whitespace() {
        match part {
            "Never" => level.remove(SigLevel::PACKAGE | SigLevel::DATABASE),
            "PackageNever" => level.remove(SigLevel::PACKAGE),
            "DatabaseNever" => level.remove(SigLevel::DATABASE),
            "Optional" => {
                level |= SigLevel::PACKAGE
                    | SigLevel::PACKAGE_OPTIONAL
                    | SigLevel::DATABASE
                    | SigLevel::DATABASE_OPTIONAL;
            }
            "Required" => {
                level |= SigLevel::PACKAGE | SigLevel::DATABASE;
                level.remove(SigLevel::PACKAGE_OPTIONAL | SigLevel::DATABASE_OPTIONAL);
            }
            "Package" => level |= SigLevel::PACKAGE,
            "PackageOptional" => level |= SigLevel::PACKAGE | SigLevel::PACKAGE_OPTIONAL,
            "PackageRequired" => {
                level |= SigLevel::PACKAGE;
                level.remove(SigLevel::PACKAGE_OPTIONAL);
            }
            "PackageTrustedOnly" => level.remove(package_trust),
            "PackageTrustAll" => level |= SigLevel::PACKAGE | package_trust,
            "Database" => level |= SigLevel::DATABASE,
            "DatabaseOptional" => level |= SigLevel::DATABASE | SigLevel::DATABASE_OPTIONAL,
            "DatabaseRequired" => {
                level |= SigLevel::DATABASE;
                level.remove(SigLevel::DATABASE_OPTIONAL);
            }
            "DatabaseTrustedOnly" => level.remove(database_trust),
            "DatabaseTrustAll" => level |= SigLevel::DATABASE | database_trust,
            "TrustedOnly" => level.remove(package_trust | database_trust),
            "TrustAll" => level |= package_trust | database_trust,
            other => eprintln!(
                "  {} unknown SigLevel token '{other}'",
                crate::display::style::yellow("warn")
            ),
        }
    }
    level
}

/// Parse a standalone SigLevel value, starting from pacman's built-in default.
pub fn parse_siglevel(val: &str) -> SigLevel {
    apply_siglevel(default_siglevel(), val)
}

/// Directory settings from the `[options]` section of pacman.conf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacmanPaths {
    pub root: String,
    pub db_path: String,
    pub log_file: String,
    pub gpg_dir: String,
    pub cache_dir: String,
    pub hook_dirs: Vec<String>,
}

fn under(root: &str, rel: &str) -> String {
    format!("{}/{}", root.trim_end_matches('/'), rel)
}

impl PacmanPaths {
    /// Read the path directives. Unset directories default under `RootDir`
    /// like pacman does; `HookDir` is always an absolute path.
    pub fn parse(content: &str) -> Self {
        let mut root = None;
        let mut db_path = None;
        let mut log_file = None;
        let mut gpg_dir = None;
        let mut hook_dirs = Vec::new();
        let mut in_options = false;
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_options = &line[1..line.len() - 1] == "options";
                continue;
            }
            if !in_options {
                continue;
            }
            if let Some(v) = option_value(line, "RootDir") {
                root = Some(v.to_string());
            } else if let Some(v) = option_value(line, "DBPath") {
                db_path = Some(v.to_string());
            } else if let Some(v) = option_value(line, "LogFile") {
                log_file = Some(v.to_string());
            } else if let Some(v) = option_value(line, "GPGDir") {
                gpg_dir = Some(v.to_string());
            } else if let Some(v) = option_value(line, "HookDir") {
                hook_dirs.push(v.to_string());
            }
        }
        let root = root.unwrap_or_else(|| "/".to_string());
        if hook_dirs.is_empty() {
            hook_dirs.push(under(&root, "etc/pacman.d/hooks/"));
        }
        PacmanPaths {
            db_path: db_path.unwrap_or_else(|| under(&root, "var/lib/pacman/")),
            log_file: log_file.unwrap_or_else(|| under(&root, "var/log/pacman.log")),
            gpg_dir: gpg_dir.unwrap_or_else(|| under(&root, "etc/pacman.d/gnupg/")),
            cache_dir: under(&root, "var/cache/pacman/pkg/"),
            hook_dirs,
            root,
        }
    }
}

impl Default for PacmanPaths {
    fn default() -> Self {
        Self::parse("")
    }
}

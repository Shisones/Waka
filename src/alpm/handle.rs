use crate::alpm::conf;
use crate::constants;
use alpm::SigLevel;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::ffi::CString;
use std::path::PathBuf;

struct Options {
    default_sig: SigLevel,
    local_sig_raw: Vec<String>,
    remote_sig_raw: Vec<String>,
    cache_dirs: Vec<String>,
    architectures: Vec<String>,
    hold_pkgs: Vec<String>,
}

#[derive(Debug)]
pub struct AlpmHandle {
    pub handle: alpm::Alpm,
    pub hold_pkgs: Vec<String>,
}

impl AlpmHandle {
    pub fn new() -> Result<Self> {
        Self::with_conf(&constants::pacman_conf())
    }

    /// Read directory paths from a pacman.conf file (following `[options]`
    /// includes) and record them in `constants`.
    pub fn load_paths(conf_path: &std::path::Path) -> Result<conf::PacmanPaths> {
        let content = Self::read_conf_file(conf_path)?;
        let paths = conf::PacmanPaths::parse_with_includes(&content, &mut |inc| {
            Self::resolve_include(inc).unwrap_or_default()
        });
        constants::set_paths(paths.clone());
        Ok(paths)
    }

    pub fn with_conf(conf_path: &std::path::Path) -> Result<Self> {
        let content = Self::read_conf_file(conf_path)?;
        let paths = conf::PacmanPaths::parse_with_includes(&content, &mut |inc| {
            Self::resolve_include(inc).unwrap_or_default()
        });
        constants::set_paths(paths.clone());
        let mut handle = alpm::Alpm::new(paths.root.as_str(), paths.db_path.as_str())
            .map_err(|e| anyhow::anyhow!("failed to init alpm: {e}"))?;

        handle.set_dbext(".db");

        if let Err(e) = handle.set_gpgdir(paths.gpg_dir.as_str()) {
            eprintln!("  {} set_gpgdir failed: {e}", crate::display::style::yellow("warn"));
        }
        if let Err(e) = handle.set_logfile(paths.log_file.as_str()) {
            eprintln!("  {} set_logfile failed: {e}", crate::display::style::yellow("warn"));
        }
        if let Err(e) = handle.set_cachedirs(std::iter::once(paths.cache_dir.as_str())) {
            eprintln!("  {} set_cachedirs failed: {e}", crate::display::style::yellow("warn"));
        }
        for dir in &paths.hook_dirs {
            if let Err(e) = handle.add_hookdir(dir.as_str()) {
                eprintln!("  {} add_hookdir('{dir}') failed: {e}", crate::display::style::yellow("warn"));
            }
        }
        handle.set_parallel_downloads(1);

        let hold_pkgs = Self::configure_from_file(&mut handle, &content)?;

        Ok(AlpmHandle { handle, hold_pkgs })
    }

    fn configure_from_file(handle: &mut alpm::Alpm, content: &str) -> Result<Vec<String>> {
        let mut current: Option<String> = None;
        let mut servers: Vec<String> = Vec::new();
        let mut include_paths: Vec<String> = Vec::new();
        let mut db_sig: HashMap<String, String> = HashMap::new();
        let mut db_usage: HashMap<String, alpm::Usage> = HashMap::new();
        let mut opts = Options {
            default_sig: conf::default_siglevel(),
            local_sig_raw: Vec::new(),
            remote_sig_raw: Vec::new(),
            cache_dirs: Vec::new(),
            architectures: Vec::new(),
            hold_pkgs: Vec::new(),
        };

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') { continue; }
            if line.starts_with('[') && line.ends_with(']') {
                Self::finalize_prev_db(handle, &current, &servers, &db_sig, &db_usage, &opts, &include_paths)?;
                current = Some(line[1..line.len() - 1].to_string());
                servers.clear();
                include_paths.clear();
                continue;
            }
            let Some(section) = current.as_ref() else { continue; };
            if section == "options" {
                Self::apply_options_line(handle, line, &mut opts, 0);
            } else if let Some(v) = conf::option_value(line, "SigLevel") {
                db_sig.insert(section.clone(), v.to_string());
            } else if let Some(v) = conf::option_value(line, "Usage") {
                db_usage.insert(section.clone(), Self::parse_usage(v));
            } else if let Some(v) = conf::option_value(line, "Include") {
                include_paths.push(v.to_string());
            } else {
                Self::handle_repo_line(line, &mut servers);
            }
        }

        Self::finalize_prev_db(handle, &current, &servers, &db_sig, &db_usage, &opts, &include_paths)?;

        if let Err(e) = handle.set_default_siglevel(opts.default_sig) {
            eprintln!("  {} set_default_siglevel failed: {e}", crate::display::style::yellow("warn"));
        }
        let local_sig = opts
            .local_sig_raw
            .iter()
            .fold(opts.default_sig, |acc, raw| conf::apply_siglevel(acc, raw));
        let remote_sig = opts
            .remote_sig_raw
            .iter()
            .fold(opts.default_sig, |acc, raw| conf::apply_siglevel(acc, raw));
        if let Err(e) = handle.set_local_file_siglevel(local_sig) {
            eprintln!("  {} set_local_file_siglevel failed: {e}", crate::display::style::yellow("warn"));
        }
        if let Err(e) = handle.set_remote_file_siglevel(remote_sig) {
            eprintln!("  {} set_remote_file_siglevel failed: {e}", crate::display::style::yellow("warn"));
        }
        if !opts.cache_dirs.is_empty()
            && let Err(e) = handle.set_cachedirs(opts.cache_dirs.iter().map(|s| s.as_str())) {
                eprintln!("  {} set_cachedirs from config failed: {e}", crate::display::style::yellow("warn"));
            }
        if opts.architectures.is_empty() {
            if let Err(e) = handle.set_architectures(std::iter::once(std::env::consts::ARCH)) {
                eprintln!("  {} set_architectures failed: {e}", crate::display::style::yellow("warn"));
            }
        } else {
            let mut first = true;
            for arch in &opts.architectures {
                if first {
                    if let Err(e) = handle.set_architectures(std::iter::once(arch.as_str())) {
                        eprintln!("  {} set_architectures failed: {e}", crate::display::style::yellow("warn"));
                    }
                    first = false;
                } else if let Err(e) = handle.add_architecture(arch.as_str()) {
                    eprintln!("  {} add_architecture('{arch}') failed: {e}", crate::display::style::yellow("warn"));
                }
            }
        }
        if let Err(e) = handle.add_architecture("any") {
            eprintln!("  {} add_architecture('any') failed: {e}", crate::display::style::yellow("warn"));
        }

        Ok(opts.hold_pkgs)
    }

    fn apply_options_line(
        handle: &mut alpm::Alpm,
        line: &str,
        opts: &mut Options,
        depth: usize,
    ) {
        if let Some(v) = conf::option_value(line, "SigLevel") {
            opts.default_sig = conf::apply_siglevel(opts.default_sig, v);
        } else if let Some(v) = conf::option_value(line, "LocalFileSigLevel") {
            opts.local_sig_raw.push(v.to_string());
        } else if let Some(v) = conf::option_value(line, "RemoteFileSigLevel") {
            opts.remote_sig_raw.push(v.to_string());
        } else if let Some(v) = conf::option_value(line, "CacheDir") {
            opts.cache_dirs.push(v.to_string());
        } else if let Some(v) = conf::option_value(line, "Architecture") {
            for arch in v.split_whitespace() {
                opts.architectures.push(if arch == "auto" {
                    std::env::consts::ARCH.to_string()
                } else {
                    arch.to_string()
                });
            }
        } else if let Some(v) = conf::option_value(line, "HoldPkg") {
            opts.hold_pkgs.extend(v.split_whitespace().map(|name| name.to_string()));
        } else if let Some(v) = conf::option_value(line, "IgnorePkg") {
            for name in v.split_whitespace() {
                if let Err(e) = handle.add_ignorepkg(name) {
                    eprintln!("  {} add_ignorepkg('{name}') failed: {e}", crate::display::style::yellow("warn"));
                }
            }
        } else if let Some(v) = conf::option_value(line, "IgnoreGroup") {
            for name in v.split_whitespace() {
                if let Err(e) = handle.add_ignoregroup(name) {
                    eprintln!("  {} add_ignoregroup('{name}') failed: {e}", crate::display::style::yellow("warn"));
                }
            }
        } else if let Some(v) = conf::option_value(line, "NoUpgrade") {
            for path in v.split_whitespace() {
                if let Err(e) = handle.add_noupgrade(path) {
                    eprintln!("  {} add_noupgrade('{path}') failed: {e}", crate::display::style::yellow("warn"));
                }
            }
        } else if let Some(v) = conf::option_value(line, "NoExtract") {
            for path in v.split_whitespace() {
                if let Err(e) = handle.add_noextract(path) {
                    eprintln!("  {} add_noextract('{path}') failed: {e}", crate::display::style::yellow("warn"));
                }
            }
        } else if let Some(v) = conf::option_value(line, "Include") {
            if depth < 8
                && let Ok(lines) = Self::resolve_include(v) {
                    for nested in lines {
                        let nested = nested.trim();
                        if nested.is_empty() || nested.starts_with('#') {
                            continue;
                        }
                        Self::apply_options_line(handle, nested, opts, depth + 1);
                    }
                }
        } else {
            Self::handle_option(handle, line);
        }
    }

    fn parse_usage(value: &str) -> alpm::Usage {
        let mut usage = alpm::Usage::empty();
        for part in value.split_whitespace() {
            match part {
                "Sync" => usage |= alpm::Usage::SYNC,
                "Search" => usage |= alpm::Usage::SEARCH,
                "Install" => usage |= alpm::Usage::INSTALL,
                "Upgrade" => usage |= alpm::Usage::UPGRADE,
                "All" => usage |= alpm::Usage::SYNC | alpm::Usage::SEARCH | alpm::Usage::INSTALL | alpm::Usage::UPGRADE,
                other => eprintln!(
                    "  {} unknown Usage token '{other}'",
                    crate::display::style::yellow("warn")
                ),
            }
        }
        usage
    }

    fn read_conf_file(path: &std::path::Path) -> Result<String> {
        if !path.exists() { return Ok(String::new()); }
        std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read {}", path.display()))
    }

    fn glob_paths(path: &str) -> Vec<PathBuf> {
        let Ok(path) = CString::new(path) else { return Vec::new(); };
        let mut glob: libc::glob_t = unsafe { std::mem::zeroed() };
        let result = unsafe { libc::glob(path.as_ptr(), 0, None, &mut glob) };
        if result != 0 {
            unsafe { libc::globfree(&mut glob) };
            return Vec::new();
        }
        let mut paths = Vec::new();
        for index in 0..glob.gl_pathc {
            let ptr = unsafe { *glob.gl_pathv.add(index) };
            if ptr.is_null() {
                continue;
            }
            if let Ok(value) = unsafe { std::ffi::CStr::from_ptr(ptr) }.to_str() {
                paths.push(PathBuf::from(value));
            }
        }
        unsafe { libc::globfree(&mut glob) };
        paths
    }

    fn resolve_include(path: &str) -> Result<Vec<String>> {
        let path = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/etc/pacman.d/{path}")
        };
        let mut results = Vec::new();
        for file in Self::glob_paths(&path) {
            if let Ok(content) = Self::read_conf_file(&file) {
                results.extend(content.lines().map(|line| line.to_string()));
            }
        }
        Ok(results)
    }

    fn resolve_include_servers(path: &str, servers: &mut Vec<String>, depth: usize) {
        if depth > 8 {
            return;
        }
        let path = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/etc/pacman.d/{path}")
        };
        for file in Self::glob_paths(&path) {
            if let Ok(content) = Self::read_conf_file(&file) {
                Self::collect_servers(&content, servers, depth);
            }
        }
    }

    fn collect_servers(content: &str, servers: &mut Vec<String>, depth: usize) {
        for line in content.lines() {
            let line = line.trim();
            if let Some(v) = conf::option_value(line, "Server") {
                servers.push(v.to_string());
            } else if let Some(v) = conf::option_value(line, "Include") {
                Self::resolve_include_servers(v, servers, depth + 1);
            }
        }
    }

    fn handle_option(handle: &mut alpm::Alpm, line: &str) {
        if line == "CheckSpace" {
            handle.set_check_space(true);
        }
        if line == "DisableDownloadTimeout" {
            handle.set_disable_dl_timeout(true);
        }
        if let Some(v) = conf::option_value(line, "DownloadUser")
            && let Err(e) = handle.set_sandbox_user(Some(v)) {
                eprintln!("  {} set_sandbox_user failed: {e}", crate::display::style::yellow("warn"));
            }
        if let Some(rest) = line.strip_prefix("DisableSandbox")
            && (rest.is_empty() || rest.starts_with(' ') || rest.starts_with('=')) {
                handle.set_disable_sandbox_filesystem(true);
                handle.set_disable_sandbox_syscalls(true);
            }
        if let Some(v) = conf::option_value(line, "ParallelDownloads")
            && let Ok(n) = v.parse::<u32>() {
                handle.set_parallel_downloads(n);
            }
    }

    fn handle_repo_line(line: &str, servers: &mut Vec<String>) {
        if let Some(v) = conf::option_value(line, "Server") {
            servers.push(v.to_string());
        }
    }

    fn finalize_prev_db(handle: &mut alpm::Alpm, current: &Option<String>, servers: &[String],
                        db_sig: &HashMap<String, String>, db_usage: &HashMap<String, alpm::Usage>,
                        opts: &Options, include_paths: &[String]) -> Result<()> {
        if let Some(name) = current
            && name != "options" {
                let mut final_servers = servers.to_vec();
                for inc in include_paths {
                    Self::resolve_include_servers(inc, &mut final_servers, 0);
                }
                let sig = match db_sig.get(name.as_str()) {
                    Some(raw) => conf::apply_siglevel(opts.default_sig, raw),
                    None => opts.default_sig,
                };
                let usage = db_usage.get(name.as_str()).copied();
                let arch = opts.architectures.first().map(String::as_str).unwrap_or(std::env::consts::ARCH);
                Self::finalize_db(handle, name, &final_servers, sig, usage, arch)?;
            }
        Ok(())
    }

    fn finalize_db(handle: &mut alpm::Alpm, name: &str, servers: &[String], sig: SigLevel,
                   usage: Option<alpm::Usage>, arch: &str) -> Result<()> {
        let db = handle.register_syncdb_mut(name, sig)
            .with_context(|| format!("Failed to register db '{name}'"))?;
        if let Some(usage) = usage
            && let Err(e) = db.set_usage(usage) {
                eprintln!("  {} set_usage('{name}') failed: {e}", crate::display::style::yellow("warn"));
            }
        for s in servers {
            let expanded = s.replace("$repo", name).replace("$arch", arch);
            db.add_server(expanded.as_str())
                .with_context(|| format!("Failed to add server '{s}' to '{name}'"))?;
        }
        Ok(())
    }

    pub fn find_local_pkg(&self, name: &str) -> Option<&alpm::Package> {
        self.handle.localdb().pkg(name).ok()
    }

    fn db_allows_install(db: &alpm::Db) -> bool {
        match db.usage() {
            Ok(usage) if !usage.is_empty() => usage.contains(alpm::Usage::INSTALL),
            _ => true,
        }
    }

    /// True if `pkg` matches `IgnorePkg` or `IgnoreGroup` in pacman.conf.
    pub fn is_ignored(&self, pkg: &alpm::Package) -> bool {
        if self
            .handle
            .ignorepkgs()
            .iter()
            .any(|pat| crate::sys::glob_match(pat, pkg.name()))
        {
            return true;
        }
        for group in pkg.groups() {
            if self
                .handle
                .ignoregroups()
                .iter()
                .any(|pat| crate::sys::glob_match(pat, group))
            {
                return true;
            }
        }
        false
    }

    /// Upgradable `(local, sync)` package pairs, respecting `IgnorePkg`,
    /// `IgnoreGroup`, and repo priority/usage.
    pub fn upgradable_packages(&self) -> Vec<(&alpm::Package, &alpm::Package)> {
        let local = self.handle.localdb();
        let syncdbs = self.handle.syncdbs();
        local
            .pkgs()
            .iter()
            .filter_map(|pkg| {
                let sync_pkg = pkg.sync_new_version(syncdbs)?;
                if self.is_ignored(sync_pkg) {
                    None
                } else {
                    Some((pkg, sync_pkg))
                }
            })
            .collect()
    }

    /// All `(repo, name, version)` packages in install-enabled sync DBs that
    /// satisfy a virtual provide `target` (when no exact package name matches).
    pub fn find_providers(&self, target: &str) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for db in self.handle.syncdbs() {
            if !Self::db_allows_install(db) {
                continue;
            }
            for pkg in db.pkgs() {
                let matches = pkg.provides().iter().any(|prov| prov.name() == target);
                if matches && !out.iter().any(|(_, n, _): &(String, String, String)| n == pkg.name()) {
                    out.push((
                        db.name().to_string(),
                        pkg.name().to_string(),
                        pkg.version().to_string(),
                    ));
                }
            }
        }
        out
    }

    /// Resolve an install target to `(repo, package)` pairs the way pacman
    /// does: `repo/pkg` (or `repo/group`), then a package name or provider,
    /// then a group. An empty result means the target does not exist.
    pub fn resolve_target(&self, target: &str) -> Vec<(String, String)> {
        let dbs = self.handle.syncdbs();
        if let Some((repo, name)) = target.split_once('/') {
            let Some(db) = dbs.iter().find(|db| db.name() == repo && Self::db_allows_install(db)) else {
                return Vec::new();
            };
            if db.pkg(name).is_ok() {
                return vec![(repo.to_string(), name.to_string())];
            }
            if let Ok(group) = db.group(name) {
                return group
                    .packages()
                    .iter()
                    .map(|pkg| (repo.to_string(), pkg.name().to_string()))
                    .collect();
            }
            return Vec::new();
        }
        for db in dbs {
            if !Self::db_allows_install(db) {
                continue;
            }
            if db.pkg(target).is_ok() {
                return vec![(db.name().to_string(), target.to_string())];
            }
        }
        if let Some(pkg) = dbs.find_satisfier(target)
            && let Some(db) = pkg.db()
            && Self::db_allows_install(db)
        {
            return vec![(db.name().to_string(), pkg.name().to_string())];
        }
        let mut found: Vec<(String, String)> = Vec::new();
        for db in dbs {
            if !Self::db_allows_install(db) {
                continue;
            }
            if let Ok(group) = db.group(target) {
                for pkg in group.packages() {
                    if !found.iter().any(|(_, name)| name == pkg.name()) {
                        found.push((db.name().to_string(), pkg.name().to_string()));
                    }
                }
            }
        }
        found
    }

    pub fn find_sync_pkg(&self, name: &str) -> Option<&alpm::Package> {
        if let Some((repo, pkg_name)) = name.split_once('/') {
            return self
                .handle
                .syncdbs()
                .iter()
                .find(|db| db.name() == repo)
                .and_then(|db| db.pkg(pkg_name).ok());
        }
        for db in self.handle.syncdbs() {
            if let Ok(pkg) = db.pkg(name) { return Some(pkg); }
        }
        None
    }

    pub fn glob_paths_public(path: &str) -> Vec<PathBuf> {
        Self::glob_paths(path)
    }
}

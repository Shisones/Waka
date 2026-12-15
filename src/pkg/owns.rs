use crate::alpm::handle::AlpmHandle;
use crate::display::{draw, style};
use crate::pkg::list::UNKNOWN_REPO;
use anyhow::Result;
use std::path::{Path, PathBuf};

/// Resolve a file argument into a root-relative path without a leading slash.
/// Bare command names (without `/`) are searched along `PATH`.
pub fn resolve_query_path(input: &str, root: &str) -> Result<PathBuf> {
    let candidate = if !input.contains('/') && !Path::new(input).exists() {
        find_in_path(input).ok_or_else(|| anyhow::anyhow!("no file found for '{input}'"))?
    } else {
        PathBuf::from(input)
    };

    let abs = if candidate.is_absolute() {
        candidate
    } else {
        std::env::current_dir()?.join(candidate)
    };

    let resolved = std::fs::canonicalize(&abs).unwrap_or(abs);
    let root_path = Path::new(root);
    let rel = resolved.strip_prefix(root_path).unwrap_or(&resolved);
    Ok(rel.to_path_buf())
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let full = dir.join(name);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}

/// Find installed packages owning a root-relative path (no leading `/`).
pub fn find_owners<'a>(handle: &'a AlpmHandle, rel_path: &str) -> Vec<(&'a alpm::Package, String)> {
    let rel = rel_path.trim_start_matches('/');
    let syncdbs: Vec<&alpm::Db> = handle.handle.syncdbs().iter().collect();
    let mut owners = Vec::new();
    for pkg in handle.handle.localdb().pkgs() {
        let files = pkg.files();
        let matched = files.contains(rel).is_some()
            || files.contains(format!("{rel}/")).is_some();
        if matched {
            let repo = syncdbs
                .iter()
                .find(|db| db.pkg(pkg.name()).is_ok())
                .map(|db| db.name().to_string())
                .unwrap_or_else(|| UNKNOWN_REPO.to_string());
            owners.push((pkg, repo));
        }
    }
    owners
}

pub fn run(handle: &AlpmHandle, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Err(anyhow::anyhow!("no file paths specified"));
    }
    let root = handle.handle.root();
    let mut missing = Vec::new();

    for raw in paths {
        let rel = match resolve_query_path(raw, root) {
            Ok(p) => p,
            Err(_) => {
                missing.push(raw.clone());
                continue;
            }
        };
        let rel_str = rel.to_string_lossy();
        let owners = find_owners(handle, &rel_str);
        if owners.is_empty() {
            missing.push(raw.clone());
            continue;
        }
        let display_path = format!("/{}", draw::sanitize(&rel_str));
        for (pkg, repo) in owners {
            println!(
                " {}/{} {} owns {}",
                style::bold(&draw::sanitize(&repo)),
                style::green(&draw::sanitize(pkg.name())),
                style::color(&draw::sanitize(pkg.version().as_str()), style::Color::Blue),
                display_path,
            );
        }
    }

    if !missing.is_empty() {
        return Err(anyhow::anyhow!(
            "no package owns: {}",
            missing.join(", ")
        ));
    }
    Ok(())
}

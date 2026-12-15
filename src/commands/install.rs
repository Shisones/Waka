use crate::alpm::{callbacks, handle::AlpmHandle, transaction};
use crate::commands::common::{commit_epilogue, detail_from_prep_err};
use crate::config::Config;
use crate::display::summary::show_install_summary;
use crate::display::{render, style};
use crate::history::TransactionSnapshot;
use crate::sys::require_root;
use anyhow::Result;

fn is_local_archive(name: &str) -> bool {
    std::path::Path::new(name).is_file()
        && (name.contains(".pkg.tar.") || name.ends_with(".pkg.tar"))
}

pub fn run(packages: &[String], needed: bool, asdeps: bool, assume_yes: bool) -> Result<()> {
    if packages.is_empty() { return Err(anyhow::anyhow!("no packages specified")); }
    require_root()?;
    let config = Config::load()?;
    let assume_yes = assume_yes || config.waka.assume_yes;
    render::require_confirmation_possible(assume_yes)?;
    let mut handle = AlpmHandle::new()?;

    let mut targets: Vec<(String, String)> = Vec::new();
    let mut local: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for name in packages {
        if is_local_archive(name) {
            local.push(name.clone());
            continue;
        }
        // Prompt when a virtual provide has multiple providers and no exact match exists.
        if !name.contains('/') && handle.find_sync_pkg(name).is_none() {
            let providers = handle.find_providers(name);
            if providers.len() > 1 {
                let idx = if assume_yes {
                    0
                } else {
                    let options: Vec<String> = providers
                        .iter()
                        .map(|(repo, pkg, ver)| format!("{repo}/{pkg} {ver}"))
                        .collect();
                    render::select(&format!("\n Providers for {name}:"), &options, 0)
                };
                let (repo, pkg, _) = &providers[idx];
                let pair = (repo.clone(), pkg.clone());
                if !targets.contains(&pair) {
                    targets.push(pair);
                }
                continue;
            }
        }
        let found = handle.resolve_target(name);
        if found.is_empty() {
            missing.push(name.clone());
        }
        for pair in found {
            if !targets.contains(&pair) {
                targets.push(pair);
            }
        }
    }
    if !missing.is_empty() {
        return Err(anyhow::anyhow!(
            "target not found: {}",
            missing.join(", ")
        ));
    }
    if targets.is_empty() && local.is_empty() {
        return Err(anyhow::anyhow!("no valid packages to install"));
    }

    let local_level = handle.handle.local_file_siglevel();
    let staging = tempfile::tempdir()?;
    let h = &mut handle.handle;

    let mut flags = alpm::TransFlag::NONE;
    if needed {
        flags |= alpm::TransFlag::NEEDED;
    }
    if asdeps {
        flags |= alpm::TransFlag::ALL_DEPS;
    }

    let mut tx = transaction::start_trans(h, flags)?;
    for (repo, name) in &targets {
        let mut found = false;
        for db in tx.syncdbs() {
            if db.name() != repo.as_str() { continue; }
            if let Ok(pkg) = db.pkg(name.as_str()) {
                match tx.trans_add_pkg(pkg) {
                    Ok(()) => {}
                    Err(e) if needed && e.error == alpm::Error::PkgIgnored => {}
                    Err(e) => return Err(anyhow::anyhow!("add '{name}': {}", e.error)),
                }
                found = true;
            }
            break;
        }
        if !found { return Err(anyhow::anyhow!("package '{name}' disappeared")); }
    }
    let mut explicit: Vec<String> = targets.iter().map(|(_, name)| name.clone()).collect();
    for (index, path) in local.iter().enumerate() {
        let source = std::path::Path::new(path);
        let meta = std::fs::metadata(source)
            .map_err(|e| anyhow::anyhow!("cannot read '{path}': {e}"))?;
        if !meta.file_type().is_file() {
            return Err(anyhow::anyhow!("'{path}' is not a regular file"));
        }
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "package".to_string());
        let staged = staging.path().join(format!("{index}-{name}"));
        std::fs::copy(source, &staged)
            .map_err(|e| anyhow::anyhow!("cannot stage '{path}': {e}"))?;
        let mut sig = source.as_os_str().to_os_string();
        sig.push(".sig");
        let sig = std::path::PathBuf::from(sig);
        if sig.is_file() {
            let mut staged_sig = staged.as_os_str().to_os_string();
            staged_sig.push(".sig");
            std::fs::copy(&sig, std::path::PathBuf::from(staged_sig))
                .map_err(|e| anyhow::anyhow!("cannot stage '{}.sig': {e}", sig.display()))?;
        }
        let staged = staged
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("staged path is not UTF-8"))?;
        let loaded = tx.pkg_load(staged, true, local_level)
            .map_err(|e| anyhow::anyhow!("load '{path}': {e}"))?;
        explicit.push(loaded.pkg().name().to_string());
        tx.trans_add_pkg(loaded)
            .map_err(|e| anyhow::anyhow!("add '{path}': {}", e.error))?;
    }

    if tx.trans_add().is_empty() {
        tx.finish();
        println!("{} All packages are up to date", style::green("\u{2713}"));
        return Ok(());
    }

    let shared = callbacks::callbacks(&tx, "Install", assume_yes);
    let prep_err = match tx.trans_prepare() {
        Ok(_) => None,
        Err(e) => Some((e.error().to_string(), detail_from_prep_err(e))),
    };
    if let Some((msg, detail)) = prep_err {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        if let Some(d) = detail { return Err(anyhow::anyhow!("{}: {}", msg, d)); }
        return Err(anyhow::anyhow!("{}", msg));
    }

    // Keep the prepare box visible above the summary; reset only its row count.
    crate::lock_or_recover(&shared).rendered = 0;

    let add = tx.trans_add();
    let rm = tx.trans_remove();
    let local_db = tx.localdb();
    let cachedirs: Vec<String> = tx.cachedirs().iter().map(|dir| dir.to_string()).collect();
    show_install_summary(&add, &rm, local_db, &explicit, &cachedirs);

    if !assume_yes && !render::confirm(&style::bold("\n Do you want to continue? [Y/n] ")) {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        eprintln!(" {}", style::red("Aborted."));
        return Err(crate::aborted());
    }

    let snapshot = TransactionSnapshot::capture(&tx, &explicit, asdeps);
    let sizes: Vec<(String, i64)> = add
        .iter()
        .map(|pkg| (pkg.name().to_string(), pkg.download_size()))
        .collect();
    {
        let mut state = crate::lock_or_recover(&shared);
        state.prepare_download(add.len(), &sizes);
        state.render();
    }
    tx.begin_commit();
    let commit_result = tx.trans_commit();
    commit_epilogue(&shared, tx, commit_result, "Downloading packages")?;
    crate::history::record_current(snapshot);
    Ok(())
}

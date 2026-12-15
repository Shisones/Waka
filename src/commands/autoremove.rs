use crate::alpm::{callbacks, handle::AlpmHandle, transaction};
use crate::commands::common::{commit_epilogue, detail_from_prep_err};
use crate::config::Config;
use crate::display::{draw, format as fmt, render, style, table};
use crate::history::TransactionSnapshot;
use crate::sys::require_root;
use anyhow::Result;

/// Installed dependency packages not required or optionally used by anything.
pub fn find_orphans(handle: &alpm::Alpm) -> Vec<(String, String, i64)> {
    handle
        .localdb()
        .pkgs()
        .iter()
        .filter(|p| p.reason() == alpm::PackageReason::Depend)
        .filter(|p| p.required_by().is_empty() && p.optional_for().is_empty())
        .map(|p| (p.name().to_string(), p.version().to_string(), p.isize()))
        .collect()
}

pub fn run(assume_yes: bool) -> Result<()> {
    require_root()?;
    let config = Config::load()?;
    let assume_yes = assume_yes || config.waka.assume_yes;
    render::require_confirmation_possible(assume_yes)?;
    let mut handle = AlpmHandle::new()?;
    let h = &mut handle.handle;

    let orphans = find_orphans(h);
    if orphans.is_empty() {
        println!(" {} no orphaned packages found", style::green("\u{2713}"));
        return Ok(());
    }

    eprintln!(" {} {} {}", style::yellow("warn"), orphans.len(), table::plural("orphaned package", orphans.len()));
    for (name, ver, _) in &orphans {
        println!("  {} ({})", style::red(&draw::sanitize(name)), style::dim(&draw::sanitize(ver)));
    }
    let freed: i64 = orphans.iter().map(|(_, _, size)| *size).sum();
    println!("  {} will be freed", fmt::format_size(freed));

    eprintln!(" {} {} This will remove orphaned packages. It can delete critical dependencies.",
        style::red("WARNING"), style::bold("PROCEED WITH CAUTION"));

    if !assume_yes && !render::confirm(&style::bold("\n Do you want to continue? [Y/n] ")) {
        eprintln!(" {}", style::red("Aborted."));
        return Err(crate::aborted());
    }

    let shared = callbacks::callbacks(h, "Autoremove", assume_yes);
    crate::lock_or_recover(&shared).render();

    let mut tx = transaction::start_trans(h, alpm::TransFlag::CASCADE | alpm::TransFlag::RECURSE)?;
    for (name, _, _) in &orphans {
        let pkg = tx.localdb().pkg(name.as_str())
            .map_err(|_| anyhow::anyhow!("package '{name}' not found"))?;
        tx.trans_remove_pkg(pkg)
            .map_err(|e| anyhow::anyhow!("remove '{name}': {e}"))?;
    }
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

    if let Some(held) = tx
        .trans_remove()
        .iter()
        .find(|pkg| handle.hold_pkgs.iter().any(|pattern| crate::sys::glob_match(pattern, pkg.name())))
        .map(|pkg| pkg.name().to_string())
    {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        return Err(anyhow::anyhow!(
            "refusing to remove held package '{held}' (HoldPkg in pacman.conf)"
        ));
    }

    let requested: std::collections::HashSet<&str> =
        orphans.iter().map(|(name, _, _)| name.as_str()).collect();
    let extras: Vec<String> = tx
        .trans_remove()
        .iter()
        .filter(|pkg| !requested.contains(pkg.name()))
        .map(|pkg| pkg.name().to_string())
        .collect();
    if !extras.is_empty() && !assume_yes {
        crate::lock_or_recover(&shared).done();
        println!();
        println!(" Additional packages will be removed:");
        for name in &extras {
            println!("  {}", style::red(&draw::sanitize(name)));
        }
        if !render::confirm(&style::bold("\n Remove them too? [Y/n] ")) {
            tx.finish();
            eprintln!(" {}", style::red("Aborted."));
            return Err(crate::aborted());
        }
    }

    let snapshot = TransactionSnapshot::capture(&tx, &[], false);
    {
        let mut state = crate::lock_or_recover(&shared);
        state.log.push(format!("{}...", style::cyan("Removing orphaned packages")));
    }
    tx.begin_commit();
    let commit_result = tx.trans_commit();
    commit_epilogue(&shared, tx, commit_result, "Removing orphaned packages")?;
    crate::history::record_current(snapshot);
    Ok(())
}

use crate::alpm::{callbacks, handle::AlpmHandle, transaction};
use crate::commands::common::{commit_epilogue, detail_from_prep_err};
use crate::config::Config;
use crate::display::summary::count_line;
use crate::display::{draw, format as fmt, render, style, table};
use crate::history::TransactionSnapshot;
use crate::sys::require_root;
use anyhow::Result;

/// `-Rcns`: remove targets, reverse dependencies, unneeded deps, and config files.
pub fn remove_flags() -> alpm::TransFlag {
    alpm::TransFlag::CASCADE | alpm::TransFlag::RECURSE | alpm::TransFlag::NO_SAVE
}

pub fn run(packages: &[String], assume_yes: bool) -> Result<()> {
    if packages.is_empty() { return Err(anyhow::anyhow!("no packages specified")); }
    require_root()?;
    let config = Config::load()?;
    let assume_yes = assume_yes || config.waka.assume_yes;
    render::require_confirmation_possible(assume_yes)?;
    let mut handle = AlpmHandle::new()?;
    let h = &mut handle.handle;
    let mut targets: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    {
        let local = h.localdb();
        for name in packages {
            if local.pkg(name.as_str()).is_ok() {
                if !targets.contains(name) {
                    targets.push(name.clone());
                }
            } else if let Ok(group) = local.group(name.as_str()) {
                for pkg in group.packages() {
                    let pname = pkg.name().to_string();
                    if !targets.contains(&pname) {
                        targets.push(pname);
                    }
                }
            } else {
                missing.push(name.clone());
            }
        }
    }
    if !missing.is_empty() {
        return Err(anyhow::anyhow!("target not found: {}", missing.join(", ")));
    }
    if targets.is_empty() { return Err(anyhow::anyhow!("no packages to remove")); }

    let shared = callbacks::callbacks(h, "Remove", assume_yes);
    let flags = remove_flags();
    let mut tx = transaction::start_trans(h, flags)?;
    for name in &targets {
        let pkg = tx.localdb().pkg(name.as_str()).map_err(|_| anyhow::anyhow!("package '{name}' not found"))?;
        tx.trans_remove_pkg(pkg).map_err(|e| anyhow::anyhow!("remove '{name}': {e}"))?;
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

    // Keep the prepare box visible above the summary; reset only its row count.
    crate::lock_or_recover(&shared).rendered = 0;

    let rm = tx.trans_remove();
    if let Some(held) = rm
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
    println!();
    table::write_summary_row(&style::bold("Package"), &style::bold("Old Ver"), &style::bold("New Ver"), &style::bold("Net Change"), &style::bold("Size"));
    table::write_separator();
    let mut total_freed: i64 = 0;
    let mut dep_count = 0;
    for pkg in rm.iter() {
        if pkg.reason() == alpm::PackageReason::Depend {
            dep_count += 1;
        }
        table::write_summary_row(&style::red(&draw::sanitize(pkg.name())), &draw::sanitize(pkg.version().as_str()), "", &fmt::format_size(-pkg.isize()), "0 B");
        total_freed += pkg.isize();
    }
    table::write_separator();
    println!("{}", count_line(rm.len(), dep_count, "package"));
    println!();
    table::write_summary_footer(&[
        ("Total Removed Size", &fmt::format_size(total_freed)),
        ("Net Upgrade Size", &fmt::format_size(-total_freed)),
    ]);

    if !assume_yes && !render::confirm(&style::bold("\n Do you want to continue? [Y/n] ")) {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        eprintln!(" {}", style::red("Aborted."));
        return Err(crate::aborted());
    }

    let snapshot = TransactionSnapshot::capture(&tx, &[], false);
    {
        let mut state = crate::lock_or_recover(&shared);
        state.log.push(format!("{}...", style::cyan("Removing packages")));
    }
    tx.begin_commit();
    let commit_result = tx.trans_commit();
    commit_epilogue(&shared, tx, commit_result, "Removing packages")?;
    crate::history::record_current(snapshot);
    Ok(())
}

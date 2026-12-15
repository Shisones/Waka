use crate::alpm::{callbacks, handle::AlpmHandle, transaction};
use crate::commands::common::{commit_epilogue, detail_from_prep_err, sync_databases};
use crate::config::Config;
use crate::display::summary::show_upgrade_summary;
use crate::display::{render, style};
use crate::history::TransactionSnapshot;
use crate::sys::require_root;
use anyhow::Result;

pub fn run(assume_yes: bool, autoremove: bool, force: bool, ignore: &[String]) -> Result<()> {
    require_root()?;
    let config = Config::load()?;
    let assume_yes = assume_yes || config.waka.assume_yes;
    let autoremove = autoremove || config.waka.auto_remove;
    render::require_confirmation_possible(assume_yes)?;
    let mut handle = AlpmHandle::new()?;
    let h = &mut handle.handle;

    for pkg in ignore {
        let pkg = pkg.trim();
        if !pkg.is_empty()
            && let Err(e) = h.add_ignorepkg(pkg)
        {
            eprintln!("  {} add_ignorepkg('{pkg}') failed: {e}", style::yellow("warn"));
        }
    }

    sync_databases(h, force)?;
    println!();

    let mut tx = transaction::start_trans(h, alpm::TransFlag::NONE)?;
    // Install the question callback before sysupgrade. Do not render before
    // prepare: the summary and prompt follow the DB bars.
    let title = "Upgrade".to_string();
    let shared = callbacks::callbacks(&tx, &title, assume_yes);
    tx.sync_sysupgrade(false).map_err(|e| anyhow::anyhow!("sysupgrade: {e}"))?;
    let add_count = tx.trans_add().len();
    if add_count == 0 {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        println!("{} All packages are up to date", style::green("\u{2713}"));
        return Ok(());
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

    // Keep any prepare output visible above the summary; reset only its row count.
    crate::lock_or_recover(&shared).rendered = 0;

    let add = tx.trans_add();
    let rm = tx.trans_remove();
    let local = tx.localdb();
    let cachedirs: Vec<String> = tx.cachedirs().iter().map(|dir| dir.to_string()).collect();
    show_upgrade_summary(&add, &rm, local, &cachedirs);

    if !assume_yes && !render::confirm(&style::bold("\n Do you want to continue? [Y/n] ")) {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        eprintln!(" {}", style::red("Aborted."));
        return Err(crate::aborted());
    }

    let snapshot = TransactionSnapshot::capture(&tx, &[], false);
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

    if autoremove {
        super::autoremove::run(assume_yes)?;
    }

    Ok(())
}

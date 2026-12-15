use crate::alpm::{callbacks, handle::AlpmHandle, transaction};
use crate::cli::HistoryAction;
use crate::commands::common::{commit_epilogue, detail_from_prep_err};
use crate::config::Config;
use crate::constants;
use crate::display::summary::show_install_summary;
use crate::display::{draw, format as fmt, render, style, table};
use crate::history::{self, HistoryEntry, ReplayPlan, TransactionSnapshot};
use crate::sys::require_root;
use anyhow::Result;
use std::path::PathBuf;

/// Lines belonging to one transaction in pacman.log, starting at `txn_line`
/// and stopping at the next transaction.
pub fn transaction_lines<'a>(entries: &'a [String], txn_line: &str) -> Vec<&'a str> {
    let start = entries.iter().position(|line| line.as_str() == txn_line).unwrap_or(0);
    let mut out = Vec::new();
    for line in entries.iter().skip(start) {
        if line.contains("transaction started") && line.as_str() != txn_line {
            break;
        }
        out.push(line.as_str());
    }
    out
}

pub fn run(id: Option<String>, action: Option<HistoryAction>) -> Result<()> {
    let _ = AlpmHandle::load_paths(&constants::pacman_conf());

    if let Some(action) = action {
        return match action {
            HistoryAction::Info { id } => show_entry_by_id(id),
            HistoryAction::Undo { id, assume_yes } => replay_entry(id, true, assume_yes),
            HistoryAction::Redo { id, assume_yes } => replay_entry(id, false, assume_yes),
            HistoryAction::Clear { assume_yes } => clear_history(assume_yes),
        };
    }

    let journal_path = constants::history_file();
    let journal = history::load_journal(&journal_path).unwrap_or_default();

    if let Some(tid) = id {
        let idx: u64 = tid
            .parse()
            .map_err(|_| anyhow::anyhow!("'{tid}' is not a valid transaction number"))?;
        if !journal.entries.is_empty() {
            return show_entry(&journal.entries, idx);
        }
        return run_pacman_log(Some(idx as usize));
    }

    if !journal.entries.is_empty() {
        for line in history::history_table_lines(&journal.entries, draw::term_width()) {
            println!("{line}");
        }
        println!();
        println!(
            " {} {} {} in history \u{00b7} run 'waka history info <id>' or 'waka history undo <id>'",
            style::green("\u{2713}"),
            journal.entries.len(),
            table::plural("transaction", journal.entries.len())
        );
        return Ok(());
    }

    run_pacman_log(None)
}

fn show_entry_by_id(id: u64) -> Result<()> {
    let journal = history::load_journal(&constants::history_file())?;
    if !journal.entries.is_empty() {
        return show_entry(&journal.entries, id);
    }
    run_pacman_log(Some(id as usize))
}

fn show_entry(entries: &[HistoryEntry], id: u64) -> Result<()> {
    let Some(entry) = entries.iter().find(|e| e.id == id) else {
        let max = entries.iter().map(|e| e.id).max().unwrap_or(0);
        return Err(anyhow::anyhow!("transaction id {id} not found (1-{max})"));
    };

    let mut lines = vec![
        format!("{} {}", style::bold("ID:"), entry.id),
        format!("{} {}", style::bold("Command:"), draw::sanitize(&entry.command.join(" "))),
        format!("{} {}", style::bold("Date:"), draw::sanitize(&entry.date)),
        format!("{} {}", style::bold("Requested-By:"), draw::sanitize(&entry.requested_by)),
        format!("{} {}", style::bold("Altered:"), entry.altered_count()),
    ];

    if !entry.installed.is_empty() {
        lines.push(style::green("Installed:").to_string());
        for pkg in &entry.installed {
            lines.push(format!(
                "  {} {}",
                style::green(&draw::sanitize(&pkg.name)),
                style::color(&draw::sanitize(&pkg.version), style::Color::Blue)
            ));
        }
    }
    if !entry.upgraded.is_empty() {
        lines.push(style::cyan("Upgraded:").to_string());
        for up in &entry.upgraded {
            lines.push(format!(
                "  {} {} \u{2192} {}",
                style::green(&draw::sanitize(&up.name)),
                style::color(&draw::sanitize(&up.old_version), style::Color::Blue),
                style::color(&draw::sanitize(&up.new_version), style::Color::Blue),
            ));
        }
    }
    if !entry.downgraded.is_empty() {
        lines.push(style::yellow("Downgraded:").to_string());
        for dn in &entry.downgraded {
            lines.push(format!(
                "  {} {} \u{2192} {}",
                style::yellow(&draw::sanitize(&dn.name)),
                style::color(&draw::sanitize(&dn.old_version), style::Color::Blue),
                style::color(&draw::sanitize(&dn.new_version), style::Color::Blue),
            ));
        }
    }
    if !entry.removed.is_empty() {
        lines.push(style::red("Removed:").to_string());
        for pkg in &entry.removed {
            lines.push(format!(
                "  {} {}",
                style::red(&draw::sanitize(&pkg.name)),
                style::dim(&draw::sanitize(&pkg.version))
            ));
        }
    }

    println!("{}", draw::box_top(&format!(" Transaction {} ", entry.id)));
    for line in &lines {
        println!("{}", draw::box_row(line));
    }
    println!("{}", draw::box_bottom());
    Ok(())
}

fn clear_history(assume_yes: bool) -> Result<()> {
    require_root()?;
    let config = Config::load()?;
    let assume_yes = assume_yes || config.waka.assume_yes;
    render::require_confirmation_possible(assume_yes)?;
    let path = constants::history_file();
    if !path.exists() {
        println!(" {} history is already empty", style::green("\u{2713}"));
        return Ok(());
    }
    if !assume_yes && !render::confirm(&style::bold("\n Clear transaction history? [Y/n] ")) {
        eprintln!(" {}", style::red("Aborted."));
        return Err(crate::aborted());
    }
    std::fs::remove_file(&path)?;
    println!(" {} cleared transaction history", style::green("\u{2713}"));
    Ok(())
}

fn replay_entry(id: u64, undo: bool, assume_yes: bool) -> Result<()> {
    require_root()?;
    let config = Config::load()?;
    let assume_yes = assume_yes || config.waka.assume_yes;
    render::require_confirmation_possible(assume_yes)?;

    let journal = history::load_journal(&constants::history_file())?;
    let Some(entry) = journal.entries.iter().find(|e| e.id == id) else {
        return Err(anyhow::anyhow!("transaction id {id} not found in Waka history"));
    };

    let mut handle = AlpmHandle::new()?;
    let cachedirs: Vec<PathBuf> = handle
        .handle
        .cachedirs()
        .iter()
        .map(PathBuf::from)
        .collect();
    let plan: ReplayPlan = if undo {
        history::plan_undo(entry, &cachedirs)
    } else {
        history::plan_redo(entry, &cachedirs)
    };

    if !plan.missing_archives.is_empty() {
        let verb = if undo { "undo" } else { "redo" };
        let missing: Vec<String> = plan
            .missing_archives
            .iter()
            .map(|(n, v)| format!("{n}-{v}"))
            .collect();
        return Err(anyhow::anyhow!(
            "cannot {verb} transaction {id}: previous package archive(s) not in cache: {}",
            missing.join(", ")
        ));
    }

    let local_level = handle.handle.local_file_siglevel();
    let staging = tempfile::tempdir()?;
    let h = &mut handle.handle;
    let label = if undo { "Undo" } else { "Redo" };

    let mut tx = transaction::start_trans(h, alpm::TransFlag::NONE)?;
    let mut explicit: Vec<String> = Vec::new();
    let mut dep_names: Vec<String> = Vec::new();

    for name in &plan.remove {
        if let Ok(pkg) = tx.localdb().pkg(name.as_str()) {
            tx.trans_remove_pkg(pkg)
                .map_err(|e| anyhow::anyhow!("remove '{name}': {e}"))?;
        }
    }

    for (index, (name, path, as_dep)) in plan.archives.iter().enumerate() {
        let fname = path
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| "package".to_string());
        let staged = staging.path().join(format!("{index}-{fname}"));
        std::fs::copy(path, &staged)
            .map_err(|e| anyhow::anyhow!("cannot stage '{}': {e}", path.display()))?;
        let mut sig = path.as_os_str().to_os_string();
        sig.push(".sig");
        let sig = PathBuf::from(sig);
        if sig.is_file() {
            let mut staged_sig = staged.as_os_str().to_os_string();
            staged_sig.push(".sig");
            let _ = std::fs::copy(&sig, PathBuf::from(staged_sig));
        }
        let staged_str = staged
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("staged path is not UTF-8"))?;
        let loaded = tx
            .pkg_load(staged_str, true, local_level)
            .map_err(|e| anyhow::anyhow!("load '{}': {e}", path.display()))?;
        if *as_dep {
            dep_names.push(name.clone());
        } else {
            explicit.push(name.clone());
        }
        tx.trans_add_pkg(loaded)
            .map_err(|e| anyhow::anyhow!("add '{name}': {}", e.error))?;
    }

    for (name, as_dep) in &plan.sync_install {
        let mut added = false;
        for db in tx.syncdbs() {
            if let Ok(pkg) = db.pkg(name.as_str()) {
                tx.trans_add_pkg(pkg)
                    .map_err(|e| anyhow::anyhow!("add '{name}': {}", e.error))?;
                if *as_dep {
                    dep_names.push(name.clone());
                } else {
                    explicit.push(name.clone());
                }
                added = true;
                break;
            }
        }
        if !added {
            return Err(anyhow::anyhow!(
                "package '{name}' not found in cache or sync databases"
            ));
        }
    }

    if tx.trans_add().is_empty() && tx.trans_remove().is_empty() {
        tx.finish();
        println!(" {} nothing to change for transaction {id}", style::green("\u{2713}"));
        return Ok(());
    }

    let shared = callbacks::callbacks(&tx, label, assume_yes);
    let prep_err = match tx.trans_prepare() {
        Ok(_) => None,
        Err(e) => Some((e.error().to_string(), detail_from_prep_err(e))),
    };
    if let Some((msg, detail)) = prep_err {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        if let Some(d) = detail {
            return Err(anyhow::anyhow!("{}: {}", msg, d));
        }
        return Err(anyhow::anyhow!("{}", msg));
    }

    // Keep the prepare box visible above the summary; reset only its row count.
    crate::lock_or_recover(&shared).rendered = 0;

    let rm = tx.trans_remove();
    if let Some(held) = rm
        .iter()
        .find(|pkg| {
            handle
                .hold_pkgs
                .iter()
                .any(|pattern| crate::sys::glob_match(pattern, pkg.name()))
        })
        .map(|pkg| pkg.name().to_string())
    {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        return Err(anyhow::anyhow!(
            "refusing to remove held package '{held}' (HoldPkg in pacman.conf)"
        ));
    }

    let add = tx.trans_add();
    let local_db = tx.localdb();
    let cachedir_strs: Vec<String> = tx.cachedirs().iter().map(|d| d.to_string()).collect();
    if !add.is_empty() {
        show_install_summary(&add, &rm, local_db, &explicit, &cachedir_strs);
    } else {
        println!();
        table::write_summary_row(
            &style::bold("Package"),
            &style::bold("Old Ver"),
            &style::bold("New Ver"),
            &style::bold("Net Change"),
            &style::bold("Size"),
        );
        table::write_separator();
        let mut total_freed: i64 = 0;
        for pkg in rm.iter() {
            table::write_summary_row(
                &style::red(&draw::sanitize(pkg.name())),
                &draw::sanitize(pkg.version().as_str()),
                "",
                &fmt::format_size(-pkg.isize()),
                "0 B",
            );
            total_freed += pkg.isize();
        }
        table::write_separator();
        println!(" {} {}", rm.len(), table::plural("package", rm.len()));
        println!();
        table::write_summary_footer(&[("Total Removed Size", &fmt::format_size(total_freed))]);
    }

    if !assume_yes && !render::confirm(&style::bold("\n Do you want to continue? [Y/n] ")) {
        tx.finish();
        crate::lock_or_recover(&shared).done();
        eprintln!(" {}", style::red("Aborted."));
        return Err(crate::aborted());
    }

    let snapshot = TransactionSnapshot::capture(&tx, &explicit, false);
    if !add.is_empty() {
        let sizes: Vec<(String, i64)> = add
            .iter()
            .map(|pkg| (pkg.name().to_string(), pkg.download_size()))
            .collect();
        let mut state = crate::lock_or_recover(&shared);
        state.prepare_download(add.len(), &sizes);
        state.render();
    }
    tx.begin_commit();
    let commit_result = tx.trans_commit();
    commit_epilogue(&shared, tx, commit_result, "Downloading packages")?;

    // Restore original dependency reasons for packages reinstalled as deps.
    if !dep_names.is_empty() {
        let reason_tx = transaction::start_trans(&mut handle.handle, alpm::TransFlag::NONE)?;
        for name in &dep_names {
            if let Ok(pkg) = reason_tx.localdb().pkg(name.as_str()) {
                let _ = pkg.set_reason(alpm::PackageReason::Depend);
            }
        }
        reason_tx.finish();
    }

    history::record_current(snapshot);
    Ok(())
}

fn run_pacman_log(id: Option<usize>) -> Result<()> {
    let log_path = constants::pacman_log();
    if !log_path.exists() {
        eprintln!(" {} no pacman log found", style::yellow("warn"));
        return Ok(());
    }
    let content = std::fs::read_to_string(&log_path)?;

    let mut entries: Vec<String> = Vec::new();
    for line in content.lines() {
        if line.contains("[ALPM]") {
            entries.push(line.to_string());
        }
    }

    if entries.is_empty() {
        eprintln!(" {} no transaction history found", style::yellow("warn"));
        return Ok(());
    }

    if let Some(idx) = id {
        let txn_entries: Vec<&str> = entries
            .iter()
            .filter(|l| l.contains("transaction started"))
            .map(|l| l.as_str())
            .collect();
        if idx == 0 || idx > txn_entries.len() {
            return Err(anyhow::anyhow!(
                "transaction id out of range (1-{})",
                txn_entries.len()
            ));
        }
        let txn_line = txn_entries[idx - 1];
        let txn_time = txn_line.trim_start_matches('[').split(']').next().unwrap_or("");
        println!(" {} {}", style::bold("Transaction"), idx);
        println!(" {}", style::dim(txn_time));
        for line in transaction_lines(&entries, txn_line) {
            let text = line
                .trim_start_matches('[')
                .split_once(']')
                .map(|x| x.1)
                .unwrap_or("")
                .trim();
            println!(" {}", draw::sanitize(text));
        }
    } else {
        let mut count = 0;
        let mut prev_date = String::new();
        for line in &entries {
            let date = line.trim_start_matches('[').split('T').next().unwrap_or("");
            if date != prev_date {
                if !prev_date.is_empty() {
                    println!();
                }
                prev_date = date.to_string();
            }
            if line.contains("transaction started") {
                count += 1;
                let date_str = line.trim_start_matches('[').split(']').next().unwrap_or("");
                println!(
                    " {}  {} {}",
                    style::bold(&format!("{:>3}", count)),
                    style::dim(date_str),
                    draw::sanitize(line.split("[ALPM] ").nth(1).unwrap_or(""))
                );
            }
        }
        println!();
        println!(" {} {} in history", style::green("\u{2713}"), count);

        if entries.iter().any(|l| l.contains("transaction started")) {
            println!("  run 'waka history -i <id>' for details");
        }
    }

    Ok(())
}

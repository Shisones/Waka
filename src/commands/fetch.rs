use crate::alpm::handle::AlpmHandle;
use crate::config::Config;
use crate::constants;
use crate::display::{draw, style, table};
use crate::mirror::{self, MirrorFilter};
use crate::sys::require_root;
use anyhow::Result;
use chrono::Utc;
use std::io::{BufRead, IsTerminal, Write};
use std::sync::Mutex;

struct ProgressBox {
    rendered: usize,
    tty: bool,
    last_done: usize,
    last_total: usize,
}

impl ProgressBox {
    fn new() -> Self {
        Self {
            rendered: 0,
            tty: std::io::stdout().is_terminal(),
            last_done: 0,
            last_total: 0,
        }
    }

    fn update(&mut self, done: usize, total: usize, subtitle: &str) {
        if !self.tty {
            return;
        }
        let done = done.min(total);
        if total == self.last_total && done < self.last_done {
            return;
        }
        self.last_done = done;
        self.last_total = total;
        let w = draw::term_width();
        let pct = if total > 0 {
            (done as f64 / total as f64 * 100.0).min(100.0)
        } else {
            100.0
        };
        let pct_s = format!("{pct:.1}%");
        let content_w = w.saturating_sub(4);
        let pct_w = draw::display_width(&pct_s);
        let bar_row = if content_w >= pct_w + 8 {
            let bar = draw::progress_bar(pct, content_w - pct_w - 3);
            draw::box_row_w(&format!("[{bar}] {}", style::bold(&pct_s)), w)
        } else {
            draw::box_row_w(&style::bold(&pct_s), w)
        };
        let lines = vec![
            draw::box_top_w(&style::bold("Testing Mirrors"), w),
            draw::box_row_w(&format!("Tested {done}/{total} mirrors ({subtitle})"), w),
            bar_row,
            draw::box_bottom_w(w),
        ];
        print!("{}", draw::clear_block(self.rendered));
        for line in &lines {
            print!("{line}\x1b[K\r\n");
        }
        print!("\x1b[J");
        self.rendered = lines.len();
        let _ = std::io::stdout().flush();
    }
}

pub fn run(
    countries: &[String],
    count: Option<usize>,
    include_http: bool,
    global: bool,
    auto: bool,
    dry_run: bool,
) -> Result<()> {
    if !dry_run {
        require_root()?;
        if !auto && !std::io::stdin().is_terminal() {
            return Err(anyhow::anyhow!(
                "cannot prompt without a TTY; pass --auto or --dry-run"
            ));
        }
    }
    let _ = AlpmHandle::load_paths(&constants::pacman_conf());
    let config = Config::load()?;

    let countries = if countries.is_empty() && !global {
        config.waka.fetch_country
    } else if global {
        Vec::new()
    } else {
        countries.to_vec()
    };
    let https_only = !include_http && config.waka.fetch_https_only;
    let default_count = count.unwrap_or(config.waka.fetch_count).max(1);
    let local_geo = if countries.is_empty() && !global {
        mirror::detect_local_geo()
    } else {
        None
    };

    let all = mirror::fetch_status(mirror::ARCH_MIRROR_STATUS_URL)?;
    let filter = MirrorFilter {
        countries: countries.clone(),
        https_only,
        max_age_hours: 24,
    };
    let max_probe = (default_count * 6).clamp(24, 40);
    let candidates = mirror::select_candidates(
        all,
        &filter,
        local_geo.as_ref(),
        global,
        max_probe,
        Utc::now(),
    );
    if candidates.is_empty() {
        return Err(anyhow::anyhow!(
            "no active mirrors matched the filter (try broadening --country or passing --http)"
        ));
    }

    let proto_label = if https_only { "https" } else { "http/https" };
    let scope_label = if !countries.is_empty() {
        countries.join(",")
    } else if global {
        "global".to_string()
    } else if let Some(ref geo) = local_geo {
        format!("{} + nearby", geo.country_code)
    } else {
        "global".to_string()
    };
    let subtitle = format!("{scope_label}, {proto_label}, synced within 24h");
    let progress = Mutex::new(ProgressBox::new());
    let ranked = mirror::benchmark_mirrors(&candidates, candidates.len(), |done, total| {
        if let Ok(mut box_ui) = progress.lock() {
            box_ui.update(done, total, &subtitle);
        }
    });

    if ranked.is_empty() {
        return Err(anyhow::anyhow!("all candidate mirrors failed speed checks"));
    }

    let shown = ranked.len().min(default_count.max(10));
    let displayed = &ranked[..shown];

    println!();
    for line in mirror::mirror_table_lines(displayed, draw::term_width()) {
        println!("{line}");
    }
    println!();

    if dry_run {
        println!(
            " {} {} fastest {} ranked (dry run, mirrorlist unchanged)",
            style::green("\u{2713}"),
            displayed.len(),
            table::plural("mirror", displayed.len())
        );
        return Ok(());
    }

    let chosen_indices = if auto {
        let n = default_count.min(displayed.len());
        (0..n).collect::<Vec<usize>>()
    } else {
        if !std::io::stdin().is_terminal() {
            return Err(anyhow::anyhow!(
                "cannot prompt without a TTY; pass --auto or --dry-run"
            ));
        }
        let default_end = default_count.min(displayed.len());
        let prompt = format!(
            " Mirrors to write (e.g. '1 2 3', '1-{default_end}', or 'q' to abort) [1-{default_end}]: "
        );
        print!("{}", style::bold(&prompt));
        std::io::stdout().flush().ok();
        let mut line = String::new();
        let read = std::io::stdin().lock().read_line(&mut line);
        println!();
        if !matches!(read, Ok(n) if n > 0) {
            eprintln!(" {}", style::red("Aborted."));
            return Err(crate::aborted());
        }
        match mirror::parse_selection(&line, displayed.len(), default_count)? {
            Some(indices) => indices,
            None => {
                eprintln!(" {}", style::red("Aborted."));
                return Err(crate::aborted());
            }
        }
    };

    let selected: Vec<mirror::RankedMirror> = chosen_indices
        .into_iter()
        .map(|i| displayed[i].clone())
        .collect();
    let content = mirror::format_mirrorlist(&selected);
    let target = constants::mirrorlist();
    let backup = mirror::write_mirrorlist(&target, &content)?;
    if let Some(bak) = backup {
        println!(
            " {} Backed up {} to {}",
            style::green("\u{2713}"),
            target.display(),
            bak.display()
        );
    }
    println!(
        " {} Wrote {} {} to {}",
        style::green("\u{2713}"),
        selected.len(),
        table::plural("mirror", selected.len()),
        target.display()
    );
    Ok(())
}

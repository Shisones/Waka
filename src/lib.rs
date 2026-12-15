pub mod alpm;
pub mod cli;
pub mod commands;
pub mod config;
pub mod constants;
pub mod display;
pub mod history;
pub mod mirror;
pub mod pkg;
pub mod sys;
pub mod version;

use std::sync::{Mutex, MutexGuard};

/// Lock a mutex, recovering the inner value if a previous holder panicked.
pub(crate) fn lock_or_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

static LOCKFILE: Mutex<Option<String>> = Mutex::new(None);

/// The user declined a prompt. Exit non-zero without another error.
#[derive(Debug)]
pub struct Aborted;

impl std::fmt::Display for Aborted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("aborted")
    }
}

impl std::error::Error for Aborted {}

pub fn aborted() -> anyhow::Error {
    anyhow::Error::new(Aborted)
}

pub const CAT: &str = r#"
   |\---/|
   | ,_, |
    \_`_/-..----.
 ___/ `   ' ,""+ \  
(__...'   __\    |`.___.';
  (_,...'(_,.`__)/'.....+

"#;

pub fn run(cli: cli::Cli) -> anyhow::Result<()> {
    match cli.command {
        cli::Command::Update { force } => commands::update::run(force),
        cli::Command::Upgrade { assume_yes, autoremove, force, ignore } => {
            commands::upgrade::run(assume_yes, autoremove, force, &ignore)
        }
        cli::Command::Install { packages, needed, asdeps, assume_yes } => {
            commands::install::run(&packages, needed, asdeps, assume_yes)
        }
        cli::Command::Remove { packages, assume_yes } => commands::remove::run(&packages, assume_yes),
        cli::Command::Autoremove { assume_yes } => commands::autoremove::run(assume_yes),
        cli::Command::Info { packages } => {
            let handle = alpm::handle::AlpmHandle::new()?;
            pkg::info::print_packages(&handle, &packages)
        }
        cli::Command::Search { names, installed, terms } => {
            let handle = alpm::handle::AlpmHandle::new()?;
            pkg::search::search_packages(&handle, &terms, names, installed)
        }
        cli::Command::List { installed, upgradable, orphans, foreign, packages } => {
            let handle = alpm::handle::AlpmHandle::new()?;
            pkg::list::run_list(&handle, installed, upgradable, orphans, foreign, &packages)
        }
        cli::Command::Owns { paths } => {
            let handle = alpm::handle::AlpmHandle::new()?;
            pkg::owns::run(&handle, &paths)
        }
        cli::Command::Files { packages } => {
            let handle = alpm::handle::AlpmHandle::new()?;
            pkg::files::run(&handle, &packages)
        }
        cli::Command::Mark { asexplicit, asdeps, packages } => {
            commands::mark::run(asexplicit, asdeps, &packages)
        }
        cli::Command::Clean { all, assume_yes } => commands::clean::run(all, assume_yes),
        cli::Command::History { id, action } => commands::history::run(id, action),
        cli::Command::Fetch { country, count, http, global, auto, dry_run } => {
            commands::fetch::run(&country, count, http, global, auto, dry_run)
        }
        cli::Command::Meow => {
            println!("{CAT}");
            println!("\"I got kidnapped from the source code of nala\"");
            Ok(())
        }
    }
}

pub fn set_lockfile(path: &str) {
    if let Ok(mut guard) = LOCKFILE.lock() {
        *guard = Some(path.to_string());
    }
}

pub fn clear_lockfile() {
    if let Ok(mut guard) = LOCKFILE.lock() {
        *guard = None;
    }
}

/// True only when this process created the ALPM lock.
pub fn owns_lockfile() -> bool {
    LOCKFILE.lock().map(|guard| guard.is_some()).unwrap_or(false)
}

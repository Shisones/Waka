use crate::alpm::handle::AlpmHandle;
use crate::commands::common::sync_databases;
use crate::display::table;
use crate::sys::require_root;
use anyhow::Result;

pub fn run(force: bool) -> Result<()> {
    require_root()?;
    let mut handle = AlpmHandle::new()?;
    sync_databases(&mut handle.handle, force)?;

    let upgradable = handle.upgradable_packages().len();
    if upgradable > 0 {
        println!(
            " {} {} can be upgraded. Run 'waka upgrade' to see them.",
            upgradable,
            table::plural("package", upgradable)
        );
    }

    Ok(())
}

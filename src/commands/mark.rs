use crate::alpm::{handle::AlpmHandle, transaction};
use crate::display::{draw, style};
use crate::sys::require_root;
use anyhow::Result;

pub fn run(asexplicit: bool, asdeps: bool, packages: &[String]) -> Result<()> {
    if packages.is_empty() {
        return Err(anyhow::anyhow!("no packages specified"));
    }
    if !asexplicit && !asdeps {
        return Err(anyhow::anyhow!(
            "specify --asexplicit or --asdeps"
        ));
    }
    require_root()?;
    let mut handle = AlpmHandle::new()?;

    let reason = if asexplicit {
        alpm::PackageReason::Explicit
    } else {
        alpm::PackageReason::Depend
    };
    let label = if asexplicit { "explicit" } else { "dependency" };

    let tx = transaction::start_trans(&mut handle.handle, alpm::TransFlag::NONE)?;
    let local = tx.localdb();

    let mut missing = Vec::new();
    for name in packages {
        if local.pkg(name.as_str()).is_err() {
            missing.push(name.clone());
        }
    }
    if !missing.is_empty() {
        tx.finish();
        return Err(anyhow::anyhow!("target not found: {}", missing.join(", ")));
    }

    for name in packages {
        let pkg = local
            .pkg(name.as_str())
            .map_err(|_| anyhow::anyhow!("target not found: {name}"))?;
        pkg.set_reason(reason)
            .map_err(|e| anyhow::anyhow!("failed to mark '{name}': {e}"))?;
        println!(
            " {} {} marked as {label}",
            style::green("\u{2713}"),
            style::green(&draw::sanitize(name))
        );
    }
    tx.finish();
    Ok(())
}

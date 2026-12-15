use crate::alpm::handle::AlpmHandle;
use crate::display::{draw, style, table};
use anyhow::Result;

pub fn package_files(pkg: &alpm::Package) -> Vec<String> {
    pkg.files()
        .files()
        .iter()
        .map(|f| format!("/{}", String::from_utf8_lossy(f.name())))
        .collect()
}

pub fn run(handle: &AlpmHandle, packages: &[String]) -> Result<()> {
    if packages.is_empty() {
        return Err(anyhow::anyhow!("no packages specified"));
    }
    let mut missing = Vec::new();
    let mut total = 0usize;

    for name in packages {
        match handle.find_local_pkg(name) {
            Some(pkg) => {
                let pname = style::green(&draw::sanitize(pkg.name()));
                for file in package_files(pkg) {
                    println!(" {pname} {}", draw::sanitize(&file));
                    total += 1;
                }
            }
            None => missing.push(name.clone()),
        }
    }

    if !missing.is_empty() {
        return Err(anyhow::anyhow!(
            "target not found: {}",
            missing.join(", ")
        ));
    }
    println!(
        " {} {} {}",
        style::green("\u{2713}"),
        total,
        table::plural("file", total)
    );
    Ok(())
}

use std::fs;

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{}", env!("CARGO_MANIFEST_DIR"), path)).unwrap()
}

#[test]
fn pkgbuild_disables_the_debug_package() {
    let pkgbuild = read("PKGBUILD");
    assert!(pkgbuild.contains("'!debug'"), "{pkgbuild}");
    assert!(pkgbuild.contains("'!lto'"), "{pkgbuild}");
    assert!(
        pkgbuild.contains("cargo fetch --locked --target"),
        "PKGBUILD must scope cargo fetch to the host target: {pkgbuild}"
    );
    assert!(
        !pkgbuild.contains("check()"),
        "PKGBUILD must not run tests during AUR install (covered by CI): {pkgbuild}"
    );
    assert!(read("dist/PKGBUILD").contains("'!debug'"));
}

#[test]
fn all_versions_match() {
    let expected = env!("CARGO_PKG_VERSION");
    assert!(read("Cargo.toml").contains(&format!("version = \"{expected}\"")));
    assert!(read("PKGBUILD").contains(&format!("pkgver={expected}")));
    assert!(read("dist/PKGBUILD").contains(&format!("pkgver={expected}")));
    assert!(read(".SRCINFO").contains(&format!("pkgver = {expected}")));
    assert!(read("dist/.SRCINFO").contains(&format!("pkgver = {expected}")));
}

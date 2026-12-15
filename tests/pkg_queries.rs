use std::path::Path;
use std::process::Command;
use waka::alpm::handle::AlpmHandle;
use waka::pkg::files::package_files;
use waka::pkg::owns::find_owners;
use waka::pkg::search::matches_name_terms;

fn setup_local_db() -> (tempfile::TempDir, AlpmHandle) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("db/local/demo-1.0-1")).unwrap();
    std::fs::create_dir_all(root.join("root")).unwrap();
    std::fs::write(root.join("db/local/ALPM_DB_VERSION"), "9\n").unwrap();
    std::fs::write(
        root.join("db/local/demo-1.0-1/desc"),
        "%NAME%\ndemo\n\n%VERSION%\n1.0-1\n\n%ARCH%\nx86_64\n\n%SIZE%\n100\n\n",
    )
    .unwrap();
    std::fs::write(
        root.join("db/local/demo-1.0-1/files"),
        "%FILES%\nusr/\nusr/bin/\nusr/bin/demo\n",
    )
    .unwrap();
    let conf = root.join("pacman.conf");
    std::fs::write(
        &conf,
        format!(
            "[options]\nSigLevel = Never\nRootDir = {r}/root\nDBPath = {r}/db\nLogFile = {r}/l.log\nGPGDir = {r}/gpg\n",
            r = root.display()
        ),
    )
    .unwrap();
    let handle = AlpmHandle::with_conf(&conf).unwrap();
    (dir, handle)
}

#[test]
fn owns_and_files_read_local_filelists() {
    let (_dir, handle) = setup_local_db();
    let owners = find_owners(&handle, "usr/bin/demo");
    assert_eq!(owners.len(), 1);
    assert_eq!(owners[0].0.name(), "demo");
    assert!(find_owners(&handle, "usr/bin/missing").is_empty());

    let pkg = handle.find_local_pkg("demo").unwrap();
    let files = package_files(pkg);
    assert!(files.contains(&"/usr/bin/demo".to_string()));
}

#[test]
fn matches_name_terms_checks_only_package_name() {
    assert!(matches_name_terms("ripgrep", &["rip".into()]));
    assert!(!matches_name_terms("ripgrep", &["fast".into()]));
}

#[test]
fn cli_rejects_empty_info_owns_files_mark() {
    for args in [
        &["info"][..],
        &["owns"][..],
        &["files"][..],
        &["mark", "bash"][..],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_waka"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "args={args:?}");
    }
}

#[test]
fn cli_owns_and_files_work_on_system_bash() {
    if Path::new("/usr/bin/bash").exists() {
        let out = Command::new(env!("CARGO_BIN_EXE_waka"))
            .args(["owns", "/usr/bin/bash"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains("bash"));

        let out = Command::new(env!("CARGO_BIN_EXE_waka"))
            .args(["files", "bash"])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("/usr/bin/bash"));
    }
}

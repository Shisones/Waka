use std::path::Path;
use std::process::Command;
use waka::alpm::handle::AlpmHandle;
use waka::alpm::transaction;
use waka::commands::autoremove::find_orphans;
use waka::commands::common::format_file_conflict;

fn write_local_pkg(root: &Path, name: &str, version: &str, reason: u8, optdeps: &[&str], files: &[&str]) {
    let dir = root.join(format!("db/local/{name}-{version}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut desc = format!(
        "%NAME%\n{name}\n\n%VERSION%\n{version}\n\n%ARCH%\nx86_64\n\n%SIZE%\n1024\n\n"
    );
    if reason == 1 {
        desc.push_str("%REASON%\n1\n\n");
    }
    if !optdeps.is_empty() {
        desc.push_str("%OPTDEPENDS%\n");
        for dep in optdeps {
            desc.push_str(dep);
            desc.push('\n');
        }
        desc.push('\n');
    }
    std::fs::write(dir.join("desc"), desc).unwrap();

    let mut flist = String::from("%FILES%\n");
    for f in files {
        flist.push_str(f);
        flist.push('\n');
    }
    std::fs::write(dir.join("files"), flist).unwrap();
}

fn make_sync_db(root: &Path, repo: &str, pkgs: &[(&str, &str, &str)]) {
    let src = root.join(format!("src-{repo}"));
    for (name, ver, extra) in pkgs {
        let dir = src.join(format!("{name}-{ver}"));
        std::fs::create_dir_all(&dir).unwrap();
        let desc = format!(
            "%FILENAME%\n{name}-{ver}-x86_64.pkg.tar.zst\n\n%NAME%\n{name}\n\n%VERSION%\n{ver}\n\n%ARCH%\nx86_64\n\n{extra}"
        );
        std::fs::write(dir.join("desc"), desc).unwrap();
    }
    let sync = root.join("db/sync");
    std::fs::create_dir_all(&sync).unwrap();
    let entries: Vec<String> = pkgs.iter().map(|(n, v, _)| format!("{n}-{v}")).collect();
    let status = Command::new("tar")
        .arg("-czf")
        .arg(sync.join(format!("{repo}.db")))
        .arg("-C")
        .arg(&src)
        .args(&entries)
        .status()
        .unwrap();
    assert!(status.success());
}

fn setup_env(options: &str) -> (tempfile::TempDir, AlpmHandle) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("db/local")).unwrap();
    std::fs::create_dir_all(root.join("root")).unwrap();
    std::fs::write(root.join("db/local/ALPM_DB_VERSION"), "9\n").unwrap();

    write_local_pkg(root, "app", "1.0-1", 0, &["optlib: optional feature"], &["usr/bin/app"]);
    write_local_pkg(root, "optlib", "1.0-1", 1, &[], &["usr/lib/libopt.so"]);
    write_local_pkg(root, "orphan", "1.0-1", 1, &[], &["usr/lib/liborphan.so"]);

    make_sync_db(
        root,
        "core",
        &[
            ("app", "2.0-1", "%GROUPS%\nmygrp\n\n"),
            ("optlib", "2.0-1", ""),
            ("other", "1.0-1", "%GROUPS%\nmygrp\n\n"),
        ],
    );

    let conf = root.join("pacman.conf");
    std::fs::write(
        &conf,
        format!(
            "[options]\nSigLevel = Never\nRootDir = {r}/root\nDBPath = {r}/db\nLogFile = {r}/l.log\nGPGDir = {r}/gpg\n{options}\n[core]\nServer = file:///none\n",
            r = root.display()
        ),
    )
    .unwrap();
    let handle = AlpmHandle::with_conf(&conf).unwrap();
    (dir, handle)
}

#[test]
fn transaction_guard_releases_lock_on_early_drop() {
    let (dir, mut handle) = setup_env("");
    let lock = dir.path().join("db/db.lck");
    {
        let _tx = transaction::start_trans(&mut handle.handle, alpm::TransFlag::NONE).unwrap();
        assert!(lock.exists());
        assert!(waka::owns_lockfile());
    }
    assert!(!lock.exists());
    assert!(!waka::owns_lockfile());
}

#[test]
fn autoremove_skips_optional_dependencies() {
    let (_dir, handle) = setup_env("");
    let names: Vec<String> = find_orphans(&handle.handle)
        .into_iter()
        .map(|(n, _, _)| n)
        .collect();
    assert_eq!(names, vec!["orphan".to_string()]);
}

#[test]
fn upgradable_packages_respect_ignore_pkg() {
    let (_dir, handle) = setup_env("IgnorePkg = app\n");
    let names: Vec<&str> = handle
        .upgradable_packages()
        .into_iter()
        .map(|(l, _)| l.name())
        .collect();
    assert!(!names.contains(&"app"));
    assert!(names.contains(&"optlib"));
}

#[test]
fn resolve_target_handles_repo_qualified_groups() {
    let (_dir, handle) = setup_env("");
    let mut names: Vec<String> = handle
        .resolve_target("core/mygrp")
        .into_iter()
        .map(|(_, n)| n)
        .collect();
    names.sort();
    assert_eq!(names, vec!["app".to_string(), "other".to_string()]);
}

#[test]
fn format_file_conflict_includes_file_path() {
    let fs_msg = format_file_conflict(
        "foo",
        "/usr/bin/foo",
        alpm::FileConflictType::Filesystem,
        Some("bar"),
    );
    assert!(fs_msg.contains("/usr/bin/foo"));
    assert!(fs_msg.contains("bar"));

    let tgt_msg = format_file_conflict(
        "foo",
        "/usr/share/doc/a",
        alpm::FileConflictType::Target,
        Some("baz"),
    );
    assert!(tgt_msg.contains("/usr/share/doc/a"));
    assert!(tgt_msg.contains("foo"));
    assert!(tgt_msg.contains("baz"));
}

#[test]
fn set_reason_succeeds_under_transaction_lock_and_releases_lock() {
    let (dir, mut handle) = setup_env("");
    let lock = dir.path().join("db/db.lck");
    {
        let tx = transaction::start_trans(&mut handle.handle, alpm::TransFlag::NONE).unwrap();
        assert!(lock.exists());
        let pkg = tx.localdb().pkg("app").unwrap();
        assert_eq!(pkg.reason(), alpm::PackageReason::Explicit);
        pkg.set_reason(alpm::PackageReason::Depend).unwrap();
        assert_eq!(pkg.reason(), alpm::PackageReason::Depend);
        tx.finish();
    }
    assert!(!lock.exists());
    let desc = std::fs::read_to_string(dir.path().join("db/local/app-1.0-1/desc")).unwrap();
    assert!(desc.contains("%REASON%\n1"), "{desc}");
}

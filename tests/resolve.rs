use std::path::Path;
use std::process::Command;
use waka::alpm::handle::AlpmHandle;

const PKGS: &[(&str, &str, &str)] = &[
    ("foo", "", "%GROUPS%\ngrp\n\n"),
    ("bar", "", "%GROUPS%\ngrp\n\n%PROVIDES%\nsh\n\n"),
    ("baz", "", ""),
];

fn desc(name: &str, extra: &str) -> String {
    format!(
        "%FILENAME%\n{name}-1.0-1-x86_64.pkg.tar.zst\n\n%NAME%\n{name}\n\n%VERSION%\n1.0-1\n\n%ARCH%\nx86_64\n\n{extra}"
    )
}

fn make_db(root: &Path, repo: &str, pkgs: &[(&str, &str, &str)]) {
    let src = root.join(format!("src-{repo}"));
    for (name, _, extra) in pkgs {
        let dir = src.join(format!("{name}-1.0-1"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("desc"), desc(name, extra)).unwrap();
    }
    let sync = root.join("db/sync");
    std::fs::create_dir_all(&sync).unwrap();
    let entries: Vec<String> = pkgs.iter().map(|(name, _, _)| format!("{name}-1.0-1")).collect();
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

fn handle() -> (tempfile::TempDir, AlpmHandle) {
    handle_with("")
}

fn handle_with(options: &str) -> (tempfile::TempDir, AlpmHandle) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("db/local")).unwrap();
    std::fs::write(root.join("db/local/ALPM_DB_VERSION"), "9\n").unwrap();
    make_db(root, "one", PKGS);
    make_db(root, "two", &[("foo", "", ""), ("qux", "", "")]);
    let conf = root.join("pacman.conf");
    std::fs::write(
        &conf,
        format!(
            "[options]\nSigLevel = Never\nRootDir = {r}/root\nDBPath = {r}/db\nLogFile = {r}/l.log\nGPGDir = {r}/gpg\n{opts}\n[one]\nServer = file:///none\n\n[two]\nServer = file:///none\n",
            r = root.display(),
            opts = options
        ),
    )
    .unwrap();
    std::fs::create_dir_all(root.join("root")).unwrap();
    let h = AlpmHandle::with_conf(&conf).unwrap();
    (dir, h)
}

#[test]
fn plain_name_resolves_to_first_repo() {
    let (_dir, h) = handle();
    assert_eq!(h.resolve_target("foo"), vec![("one".to_string(), "foo".to_string())]);
}

#[test]
fn repo_qualified_name_resolves_inside_that_repo() {
    let (_dir, h) = handle();
    assert_eq!(h.resolve_target("two/foo"), vec![("two".to_string(), "foo".to_string())]);
    assert!(h.resolve_target("two/baz").is_empty());
}

#[test]
fn group_expands_to_members() {
    let (_dir, h) = handle();
    let names: Vec<String> = h.resolve_target("grp").into_iter().map(|(_, n)| n).collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"foo".to_string()) && names.contains(&"bar".to_string()));
}

#[test]
fn provider_resolves_to_providing_package() {
    let (_dir, h) = handle();
    assert_eq!(h.resolve_target("sh"), vec![("one".to_string(), "bar".to_string())]);
}

#[test]
fn unknown_target_is_empty() {
    let (_dir, h) = handle();
    assert!(h.resolve_target("nope").is_empty());
    assert!(h.resolve_target("one/nope").is_empty());
}

#[test]
fn handle_registers_configured_hook_dirs() {
    let (_dir, h) = handle_with("HookDir = /tmp/waka-hooks-a/\nHookDir = /tmp/waka-hooks-b/\n");
    let dirs: Vec<&str> = h.handle.hookdirs().iter().collect();
    assert!(dirs.iter().any(|d| d.ends_with("/usr/share/libalpm/hooks/")));
    let a = dirs.iter().position(|d| *d == "/tmp/waka-hooks-a/").unwrap();
    let b = dirs.iter().position(|d| *d == "/tmp/waka-hooks-b/").unwrap();
    assert!(a < b);
}

#[test]
fn handle_registers_etc_hook_dir_by_default() {
    let (_dir, h) = handle();
    assert!(h.handle.hookdirs().iter().any(|d| d.ends_with("/etc/pacman.d/hooks/")));
}

#[test]
fn check_space_is_enabled_only_when_set() {
    let (_d1, on) = handle_with("CheckSpace\n");
    let (_d2, off) = handle_with("#CheckSpace\n");
    assert!(on.handle.check_space());
    assert!(!off.handle.check_space());
}

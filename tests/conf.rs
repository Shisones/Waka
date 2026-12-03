use alpm::SigLevel;
use waka::alpm::conf::{apply_siglevel, default_siglevel, option_value, parse_siglevel};

#[test]
fn reads_directives_with_any_spacing() {
    assert_eq!(
        option_value("SigLevel    = Required DatabaseOptional", "SigLevel"),
        Some("Required DatabaseOptional")
    );
    assert_eq!(option_value("SigLevel\t=\tNever", "SigLevel"), Some("Never"));
    assert_eq!(option_value("SigLevel=Optional", "SigLevel"), Some("Optional"));
    assert_eq!(option_value("LocalFileSigLevel = Optional", "SigLevel"), None);
}

#[test]
fn required_keeps_package_and_database_checks() {
    let level = parse_siglevel("Required DatabaseOptional");
    assert!(level.contains(SigLevel::PACKAGE));
    assert!(level.contains(SigLevel::DATABASE));
    assert!(level.contains(SigLevel::DATABASE_OPTIONAL));
    assert_eq!(parse_siglevel("Never"), SigLevel::NONE);
}

#[test]
fn trusted_only_is_not_a_disabled_level() {
    let level = parse_siglevel("TrustedOnly");
    assert!(level.contains(SigLevel::PACKAGE));
    assert!(level.contains(SigLevel::DATABASE));
    assert!(!level.contains(SigLevel::PACKAGE_UNKNOWN_OK));
    assert!(!level.contains(SigLevel::DATABASE_UNKNOWN_OK));
}

#[test]
fn pacman_token_names_are_understood() {
    let trusted = parse_siglevel("TrustAll");
    assert!(trusted.contains(SigLevel::PACKAGE_UNKNOWN_OK));
    assert!(trusted.contains(SigLevel::DATABASE_UNKNOWN_OK));

    let package = parse_siglevel("PackageTrustAll");
    assert!(package.contains(SigLevel::PACKAGE_UNKNOWN_OK));
    assert!(!package.contains(SigLevel::DATABASE_UNKNOWN_OK));

    let database = parse_siglevel("DatabaseTrustAll");
    assert!(database.contains(SigLevel::DATABASE_UNKNOWN_OK));
    assert!(!database.contains(SigLevel::PACKAGE_UNKNOWN_OK));
}

#[test]
fn never_does_not_discard_later_tokens() {
    let level = parse_siglevel("Never DatabaseRequired");
    assert!(!level.contains(SigLevel::PACKAGE));
    assert!(level.contains(SigLevel::DATABASE));
}

#[test]
fn package_never_only_clears_packages() {
    let level = parse_siglevel("PackageNever");
    assert!(!level.contains(SigLevel::PACKAGE));
    assert!(level.contains(SigLevel::DATABASE));
}

#[test]
fn database_never_only_clears_databases() {
    let level = parse_siglevel("DatabaseNever");
    assert!(level.contains(SigLevel::PACKAGE));
    assert!(!level.contains(SigLevel::DATABASE));
}

#[test]
fn repo_level_applies_on_top_of_global() {
    let global = apply_siglevel(default_siglevel(), "Required DatabaseOptional");
    let repo = apply_siglevel(global, "PackageRequired");
    assert!(repo.contains(SigLevel::PACKAGE));
    assert!(repo.contains(SigLevel::DATABASE_OPTIONAL));
    let never = apply_siglevel(global, "Never");
    assert!(!never.contains(SigLevel::PACKAGE));
    assert!(!never.contains(SigLevel::DATABASE));
}

use waka::alpm::conf::PacmanPaths;

#[test]
fn paths_default_when_unset() {
    let paths = PacmanPaths::parse("[options]\nParallelDownloads = 5\n");
    assert_eq!(paths.root, "/");
    assert_eq!(paths.db_path, "/var/lib/pacman/");
    assert_eq!(paths.log_file, "/var/log/pacman.log");
    assert_eq!(paths.gpg_dir, "/etc/pacman.d/gnupg/");
    assert_eq!(paths.cache_dir, "/var/cache/pacman/pkg/");
}

#[test]
fn paths_follow_conf() {
    let paths = PacmanPaths::parse(
        "[options]\nRootDir = /mnt\nDBPath = /db/\nLogFile = /l.log\nGPGDir = /gpg/\n",
    );
    assert_eq!(paths.root, "/mnt");
    assert_eq!(paths.db_path, "/db/");
    assert_eq!(paths.log_file, "/l.log");
    assert_eq!(paths.gpg_dir, "/gpg/");
}

#[test]
fn unset_paths_default_under_root_dir() {
    let paths = PacmanPaths::parse("[options]\nRootDir = /mnt\n");
    assert_eq!(paths.db_path, "/mnt/var/lib/pacman/");
    assert_eq!(paths.cache_dir, "/mnt/var/cache/pacman/pkg/");
}

#[test]
fn path_directives_outside_options_are_ignored() {
    let paths = PacmanPaths::parse("[core]\nDBPath = /nope/\n");
    assert_eq!(paths.db_path, "/var/lib/pacman/");
}

#[test]
fn hookdir_defaults_to_etc_hooks() {
    assert_eq!(PacmanPaths::parse("[options]\n").hook_dirs, vec!["/etc/pacman.d/hooks/"]);
}

#[test]
fn hookdir_follows_conf_in_order() {
    let paths = PacmanPaths::parse("[options]\nHookDir = /a/\nHookDir = /b/\n");
    assert_eq!(paths.hook_dirs, vec!["/a/", "/b/"]);
}

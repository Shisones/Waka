use std::collections::HashSet;
use waka::display::summary::{count_line, remaining_bytes, remaining_install_names};

#[test]
fn cached_archive_has_zero_remaining_download() {
    assert_eq!(remaining_bytes(100, 0, true), 0);
}

#[test]
fn partial_archive_subtracts_cached_bytes() {
    assert_eq!(remaining_bytes(100, 40, false), 60);
    assert_eq!(remaining_bytes(100, 140, false), 0);
}

#[test]
fn uncached_archive_keeps_full_size() {
    assert_eq!(remaining_bytes(100, 0, false), 100);
}

#[test]
fn zero_dependencies_are_not_mentioned() {
    assert_eq!(count_line(1, 0, "package"), " 1 package");
}

#[test]
fn dependencies_are_counted() {
    assert_eq!(
        count_line(2, 1, "upgrade"),
        " 2 upgrades \u{00b7} 1 package as dependencies"
    );
}

#[test]
fn transitive_packages_are_listed() {
    let names = ["a", "b", "c"];
    let explicit = vec!["a".to_string()];
    let mut assigned = HashSet::new();
    assigned.insert("b".to_string());
    assert_eq!(remaining_install_names(&names, &explicit, &assigned), vec!["c"]);
}

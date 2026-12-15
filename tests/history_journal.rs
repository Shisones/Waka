use waka::display::draw::display_width;
use waka::history::{
    find_cached_archive, history_table_lines, load_journal, plan_redo, plan_undo, record_entry,
    HistoryEntry, PkgRecord, TransactionSnapshot, UpgradeRecord,
};

#[test]
fn journal_records_and_increments_ids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("var/lib/waka/history.json");

    let snap1 = TransactionSnapshot {
        installed: vec![PkgRecord {
            name: "ripgrep".to_string(),
            version: "14.1.1-1".to_string(),
            reason: "explicit".to_string(),
        }],
        ..Default::default()
    };
    let id1 = record_entry(&path, vec!["waka".into(), "install".into(), "ripgrep".into()], snap1)
        .unwrap();
    assert_eq!(id1, Some(1));

    let snap2 = TransactionSnapshot {
        removed: vec![PkgRecord {
            name: "ripgrep".to_string(),
            version: "14.1.1-1".to_string(),
            reason: "explicit".to_string(),
        }],
        ..Default::default()
    };
    let id2 = record_entry(&path, vec!["waka".into(), "remove".into(), "ripgrep".into()], snap2)
        .unwrap();
    assert_eq!(id2, Some(2));

    let journal = load_journal(&path).unwrap();
    assert_eq!(journal.entries.len(), 2);
    assert_eq!(journal.entries[0].id, 1);
    assert_eq!(journal.entries[1].id, 2);
}

#[test]
fn find_cached_archive_handles_epochs_and_skips_sigs_and_parts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ffmpeg-2:7.1-1-x86_64.pkg.tar.zst.sig"), "").unwrap();
    std::fs::write(dir.path().join("ffmpeg-2:7.1-1-x86_64.pkg.tar.zst.part"), "").unwrap();
    let real = dir.path().join("ffmpeg-2:7.1-1-x86_64.pkg.tar.zst");
    std::fs::write(&real, "").unwrap();

    let found = find_cached_archive(&[dir.path().to_path_buf()], "ffmpeg", "2:7.1-1");
    assert_eq!(found, Some(real));
}

#[test]
fn plan_undo_and_redo_build_exact_inverse_and_replay() {
    let cache = tempfile::tempdir().unwrap();
    let old_archive = cache.path().join("foo-1.0-1-x86_64.pkg.tar.zst");
    let new_archive = cache.path().join("foo-2.0-1-x86_64.pkg.tar.zst");
    std::fs::write(&old_archive, "").unwrap();
    std::fs::write(&new_archive, "").unwrap();

    let entry = HistoryEntry {
        id: 1,
        date: "2026-12-15 10:00:00 UTC".to_string(),
        command: vec!["waka".into(), "upgrade".into()],
        requested_by: "user".to_string(),
        installed: vec![PkgRecord {
            name: "added".into(),
            version: "1.0-1".into(),
            reason: "explicit".into(),
        }],
        removed: vec![PkgRecord {
            name: "gone".into(),
            version: "1.0-1".into(),
            reason: "depend".into(),
        }],
        upgraded: vec![
            UpgradeRecord {
                name: "foo".into(),
                old_version: "1.0-1".into(),
                new_version: "2.0-1".into(),
            },
            UpgradeRecord {
                name: "uncached".into(),
                old_version: "1.0-1".into(),
                new_version: "2.0-1".into(),
            },
        ],
        downgraded: Vec::new(),
    };

    let dirs = vec![cache.path().to_path_buf()];
    let undo = plan_undo(&entry, &dirs);
    assert_eq!(undo.remove, vec!["added".to_string()]);
    assert_eq!(undo.sync_install, vec![("gone".to_string(), true)]);
    assert_eq!(undo.archives, vec![("foo".to_string(), old_archive, false)]);
    assert_eq!(undo.missing_archives, vec![("uncached".to_string(), "1.0-1".to_string())]);

    let redo = plan_redo(&entry, &dirs);
    assert_eq!(redo.remove, vec!["gone".to_string()]);
    assert_eq!(redo.archives, vec![("foo".to_string(), new_archive, false)]);
    assert!(redo.sync_install.contains(&("added".to_string(), false)));
}

#[test]
fn history_table_fits_every_width() {
    let entries = vec![HistoryEntry {
        id: 1,
        date: "2026-12-15 10:00:00 UTC".to_string(),
        command: vec!["waka".into(), "install".into(), "ripgrep".into(), "fd".into()],
        requested_by: "shisones".to_string(),
        installed: vec![PkgRecord {
            name: "ripgrep".into(),
            version: "14.1.1-1".into(),
            reason: "explicit".into(),
        }],
        removed: Vec::new(),
        upgraded: Vec::new(),
        downgraded: Vec::new(),
    }];
    for w in 20..=200 {
        for line in history_table_lines(&entries, w) {
            assert!(display_width(&line) <= w, "w={w}: {line:?}");
        }
    }
}

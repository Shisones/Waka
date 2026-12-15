use chrono::{TimeZone, Utc};
use std::io::{Read, Write};
use std::net::TcpListener;
use waka::display::draw::display_width;
use waka::mirror::{
    benchmark_mirrors, filter_mirrors, format_mirrorlist, mirror_table_lines, parse_selection,
    write_mirrorlist, MirrorEntry, MirrorFilter, RankedMirror,
};

fn sample_mirror(url: &str, proto: &str, active: bool, cc: &str, pct: f64, score: f64, sync: &str) -> MirrorEntry {
    MirrorEntry {
        url: url.to_string(),
        protocol: proto.to_string(),
        active,
        country: cc.to_string(),
        country_code: cc.to_string(),
        completion_pct: Some(pct),
        score: Some(score),
        last_sync: Some(sync.to_string()),
    }
}

#[test]
fn filter_mirrors_keeps_recent_active_complete_https() {
    let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
    let fresh = "2026-12-15T10:00:00Z";
    let stale = "2026-12-10T10:00:00Z";
    let mirrors = vec![
        sample_mirror("https://b.example/", "https", true, "US", 1.0, 2.5, fresh),
        sample_mirror("https://a.example/", "https", true, "US", 1.0, 0.8, fresh),
        sample_mirror("http://plain.example/", "http", true, "US", 1.0, 0.2, fresh),
        sample_mirror("https://inactive.example/", "https", false, "US", 1.0, 0.1, fresh),
        sample_mirror("https://incomplete.example/", "https", true, "US", 0.5, 0.1, fresh),
        sample_mirror("https://stale.example/", "https", true, "US", 1.0, 0.1, stale),
        sample_mirror("https://de.example/", "https", true, "DE", 1.0, 0.3, fresh),
    ];
    let filter = MirrorFilter {
        countries: vec!["us".to_string()],
        https_only: true,
        max_age_hours: 24,
    };
    let kept = filter_mirrors(mirrors, &filter, now);
    let urls: Vec<&str> = kept.iter().map(|m| m.url.as_str()).collect();
    assert_eq!(urls, vec!["https://a.example/", "https://b.example/"]);
}

#[test]
fn parse_selection_handles_ranges_lists_all_and_abort() {
    assert_eq!(parse_selection("1 3 5", 5, 3).unwrap(), Some(vec![0, 2, 4]));
    assert_eq!(parse_selection("2-4", 5, 3).unwrap(), Some(vec![1, 2, 3]));
    assert_eq!(parse_selection("all", 3, 2).unwrap(), Some(vec![0, 1, 2]));
    assert_eq!(parse_selection("", 5, 3).unwrap(), Some(vec![0, 1, 2]));
    assert_eq!(parse_selection("q", 5, 3).unwrap(), None);
    assert!(parse_selection("0", 5, 3).is_err());
    assert!(parse_selection("6", 5, 3).is_err());
    assert!(parse_selection("4-2", 5, 3).is_err());
}

#[test]
fn format_and_write_mirrorlist_creates_backup() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("mirrorlist");
    std::fs::write(&target, "Server = https://old.example/$repo/os/$arch\n").unwrap();

    let mirrors = vec![RankedMirror {
        url: "https://fast.example/archlinux/".to_string(),
        country: "US".to_string(),
        country_code: "US".to_string(),
        score: 0.7,
        latency_ms: 19,
    }];
    let text = format_mirrorlist(&mirrors);
    assert!(text.contains("Server = https://fast.example/archlinux/$repo/os/$arch"));

    let backup = write_mirrorlist(&target, &text).unwrap();
    assert!(backup.is_some());
    assert!(backup.unwrap().exists());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), text);
}

#[test]
fn mirror_table_fits_every_width() {
    let mirrors = vec![RankedMirror {
        url: "https://mirrors.kernel.org/archlinux/".to_string(),
        country: "United States".to_string(),
        country_code: "US".to_string(),
        score: 0.9,
        latency_ms: 25,
    }];
    for w in 20..=200 {
        for line in mirror_table_lines(&mirrors, w) {
            assert!(display_width(&line) <= w, "w={w}: {line:?}");
        }
    }
}

#[test]
fn benchmark_mirrors_probes_local_http_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n1700000000");
        }
    });

    let candidates = vec![sample_mirror(
        &format!("http://{addr}/"),
        "http",
        true,
        "US",
        1.0,
        0.5,
        "2026-12-15T10:00:00Z",
    )];
    let ranked = benchmark_mirrors(&candidates, 5, |_, _| {});
    server.join().unwrap();
    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].url, format!("http://{addr}/"));
}

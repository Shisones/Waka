use chrono::{TimeZone, Utc};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use waka::display::draw::{display_width, strip_ansi};
use waka::mirror::{
    benchmark_mirrors, filter_mirrors, format_mirrorlist, geo_from_timezone, haversine_km,
    mirror_table_lines, parse_iso6709, parse_selection, parse_zone1970_tab, select_candidates,
    write_mirrorlist, MirrorEntry, MirrorFilter, RankedMirror,
};

fn sample_mirror(
    url: &str,
    proto: &str,
    active: bool,
    cc: &str,
    pct: f64,
    score: f64,
    sync: &str,
) -> MirrorEntry {
    MirrorEntry {
        url: url.to_string(),
        protocol: proto.to_string(),
        active,
        country: if cc.is_empty() {
            "Worldwide".to_string()
        } else {
            cc.to_string()
        },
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
        sample_mirror("https://bad.example/\nServer = evil", "https", true, "US", 1.0, 0.1, fresh),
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
fn parse_iso6709_and_zone1970_detects_local_and_nearby_countries() {
    let (lat, lon) = parse_iso6709("-0610+10648").unwrap();
    assert!((lat - (-6.1667)).abs() < 0.01);
    assert!((lon - 106.8).abs() < 0.01);
    assert!(parse_iso6709("+0117+10351").is_some());
    assert!(parse_iso6709("+523000+0132200").is_some());
    assert!(parse_iso6709("invalid").is_none());

    let tab = "\
# comment
ID\t-0610+10648\tAsia/Jakarta\tJava, Sumatra
SG,MY\t+0117+10351\tAsia/Singapore\tpeninsular Malaysia
AU\t-3352+15113\tAustralia/Sydney\tNew South Wales
DE\t+5230+01322\tEurope/Berlin\tmost of Germany
US\t+404251-0740023\tAmerica/New_York\tEastern
";
    let zones = parse_zone1970_tab(tab);
    assert_eq!(zones.len(), 5);
    let geo = geo_from_timezone("Asia/Jakarta", &zones).unwrap();
    assert_eq!(geo.country_code, "ID");
    assert!(geo.nearby_countries[0] == "MY" || geo.nearby_countries[0] == "SG");
    assert!(geo.nearby_countries[1] == "MY" || geo.nearby_countries[1] == "SG");
    assert_eq!(geo.nearby_countries[2], "AU");
    assert_eq!(geo.nearby_countries[3], "DE");
    assert_eq!(geo.nearby_countries[4], "US");

    assert!(haversine_km(-6.17, 106.8, 1.28, 103.85) < 1000.0);
    assert!(haversine_km(-6.17, 106.8, 52.5, 13.37) > 10000.0);
}

#[test]
fn select_candidates_prioritizes_local_worldwide_and_nearby_over_distant_low_score() {
    let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
    let fresh = "2026-12-15T10:00:00Z";
    let tab = "\
ID\t-0610+10648\tAsia/Jakarta
SG\t+0117+10351\tAsia/Singapore
DE\t+5230+01322\tEurope/Berlin
US\t+404251-0740023\tAmerica/New_York
";
    let geo = geo_from_timezone("Asia/Jakarta", &parse_zone1970_tab(tab)).unwrap();

    // Even when DE/US have much lower Arch scores than ID/SG, local mode must
    // include ID, Worldwide, and SG before DE/US.
    let mirrors = vec![
        sample_mirror("https://de1.example/", "https", true, "DE", 1.0, 0.1, fresh),
        sample_mirror("https://de2.example/", "https", true, "DE", 1.0, 0.2, fresh),
        sample_mirror("https://us1.example/", "https", true, "US", 1.0, 0.3, fresh),
        sample_mirror("https://sg1.example/", "https", true, "SG", 1.0, 3.0, fresh),
        sample_mirror("https://id1.example/", "https", true, "ID", 1.0, 4.5, fresh),
        sample_mirror("https://geo.mirror.pkgbuild.com/", "https", true, "", 1.0, 5.0, fresh),
    ];

    let chosen = select_candidates(mirrors.clone(), &MirrorFilter::default(), Some(&geo), false, 3, now);
    let urls: Vec<&str> = chosen.iter().map(|m| m.url.as_str()).collect();
    assert_eq!(
        urls,
        vec![
            "https://id1.example/",
            "https://geo.mirror.pkgbuild.com/",
            "https://sg1.example/",
        ]
    );

    // Global mode mixes across countries round-robin starting with Worldwide.
    let global = select_candidates(mirrors, &MirrorFilter::default(), Some(&geo), true, 4, now);
    assert_eq!(global[0].url, "https://geo.mirror.pkgbuild.com/");
    assert_eq!(global.len(), 4);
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
        country: "Indonesia".to_string(),
        country_code: "ID".to_string(),
        score: 0.7,
        latency_ms: 19,
        bytes_per_sec: 12.5 * 1024.0 * 1024.0,
    }];
    let text = format_mirrorlist(&mirrors);
    assert!(text.contains("Server = https://fast.example/archlinux/$repo/os/$arch"));
    assert!(text.contains("MiB/s"));
    assert!(text.contains("19 ms"));

    let backup = write_mirrorlist(&target, &text).unwrap();
    assert!(backup.is_some());
    assert!(backup.unwrap().exists());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), text);
}

#[test]
fn mirror_table_fits_every_width_and_uses_top_layout() {
    let mirrors = vec![RankedMirror {
        url: "https://mirror.biznetgio.com/archlinux/".to_string(),
        country: "Indonesia".to_string(),
        country_code: "ID".to_string(),
        score: 0.9,
        latency_ms: 18,
        bytes_per_sec: 42.3 * 1024.0 * 1024.0,
    }];
    for w in 20..=200 {
        let lines = mirror_table_lines(&mirrors, w);
        for line in &lines {
            assert!(display_width(line) <= w, "w={w}: {line:?}");
        }
    }
    let wide = mirror_table_lines(&mirrors, 100);
    let header = strip_ansi(&wide[0]);
    assert!(header.contains("Mirror") && header.contains("Country") && header.contains("Speed") && header.contains("Latency"));
    assert!(!header.contains("Score"));
    let row = strip_ansi(&wide[2]);
    assert!(row.contains("ID"));
    assert!(row.contains("42.3 MiB/s"));
    assert!(row.contains("18 ms"));
}

#[test]
fn benchmark_mirrors_runs_two_stage_probe_and_sorts_by_speed() {
    fn spawn_mock_mirror(db_delay_ms: u64, payload_len: usize) -> (String, std::thread::JoinHandle<()>, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else { break };
                let mut buf = [0u8; 1024];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                hits_clone.fetch_add(1, Ordering::Relaxed);
                if req.contains("/lastsync") {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n1700000000");
                } else {
                    if db_delay_ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(db_delay_ms));
                    }
                    let body = vec![b'A'; payload_len];
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(&body);
                }
            }
        });
        (format!("http://{addr}/"), handle, hits)
    }

    let (fast_url, fast_srv, fast_hits) = spawn_mock_mirror(0, 65536);
    let (slow_url, slow_srv, slow_hits) = spawn_mock_mirror(150, 8192);

    let candidates = vec![
        sample_mirror(&slow_url, "http", true, "DE", 1.0, 0.1, "2026-12-15T10:00:00Z"),
        sample_mirror(&fast_url, "http", true, "ID", 1.0, 5.0, "2026-12-15T10:00:00Z"),
    ];
    let ranked = benchmark_mirrors(&candidates, 5, |_, _| {});
    fast_srv.join().unwrap();
    slow_srv.join().unwrap();

    assert_eq!(fast_hits.load(Ordering::Relaxed), 2);
    assert_eq!(slow_hits.load(Ordering::Relaxed), 2);
    assert_eq!(ranked.len(), 2);
    assert_eq!(ranked[0].url, fast_url);
    assert!(ranked[0].bytes_per_sec > ranked[1].bytes_per_sec);
}

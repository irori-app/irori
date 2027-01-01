use super::*;

#[test]
fn sizes() {
    assert_eq!(format_bytes(500), "500 B");
    assert_eq!(format_bytes(1536), "1.5 KiB");
    assert_eq!(parse_size("1.5 KiB"), Some(1536));
    assert_eq!(parse_size("2 GB"), Some(2_000_000_000));
    assert_eq!(parse_size("1,024 MiB"), Some(1024 * 1024 * 1024));
    assert_eq!(parse_size("x"), None);
}

#[test]
fn durations() {
    assert_eq!(format_duration(3725), "1h 2m");
    assert_eq!(format_playtime(125), "2 h 5 min");
    assert_eq!(format_playtime(999 * 60), "999 h");
    assert_eq!(format_playtime(1_000 * 60), "1,000 h");
    assert_eq!(format_playtime(1_234 * 60), "1,234 h");
    assert_eq!(format_playtime(1_234 * 60 + 5), "1,234 h 5 min");
    assert_eq!(format_grouped(0, ","), "0");
    assert_eq!(format_grouped(999, ","), "999");
    assert_eq!(format_grouped(1_234_567, "."), "1.234.567");
    assert_eq!(format_grouped(1_000, ""), "1000");
}

#[test]
fn parses_rfc3339_and_bare_dates_without_allocating() {
    let midnight = parse_rfc3339("2026-03-01T00:00:00Z");
    assert_eq!(parse_date_time("2026-03-01T00:00:00Z"), midnight);
    assert_eq!(parse_date_time("2026-03-01T00:00:00+00:00"), midnight);
    assert_eq!(parse_date_time("2026-03-01"), midnight);
    assert_eq!(parse_date_time("2026-03-01 extra"), midnight);
    assert_eq!(parse_date_time("2026-02-29"), None);
    assert_eq!(parse_date_time("soon"), None);
    assert_eq!(parse_date_time("+202-01-01"), None);
}

#[test]
fn dir_writability_detects_writable_tempdir_and_missing_paths() {
    let dir = tempfile::tempdir().unwrap();
    assert!(is_dir_writable(dir.path()));
    assert!(!is_dir_writable(&dir.path().join("does-not-exist")));
}

#[test]
fn memory_collector_registration_and_release() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static FIRST_CALLS: AtomicUsize = AtomicUsize::new(0);
    static SECOND_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn first_collector() {
        FIRST_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    fn second_collector() {
        SECOND_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    // Calling release before registration is safe and must not panic.
    release_freed_memory();
    assert_eq!(FIRST_CALLS.load(Ordering::SeqCst), 0);

    register_memory_collector(first_collector);
    release_freed_memory();
    release_freed_memory();
    assert_eq!(FIRST_CALLS.load(Ordering::SeqCst), 2);

    // Subsequent registrations are ignored (first registration wins).
    register_memory_collector(second_collector);
    release_freed_memory();
    assert_eq!(FIRST_CALLS.load(Ordering::SeqCst), 3);
    assert_eq!(SECOND_CALLS.load(Ordering::SeqCst), 0);
}

#[test]
fn sort_by_erased_preserves_stability_and_handles_edge_cases() {
    let mut empty: Vec<i32> = Vec::new();
    sort_by(&mut empty, i32::cmp);
    assert!(empty.is_empty());

    let mut single = vec![42];
    sort_by(&mut single, i32::cmp);
    assert_eq!(single, vec![42]);

    // Duplicate keys must preserve original relative order.
    let mut pairs = vec![(2, 'a'), (1, 'b'), (2, 'c'), (1, 'd'), (3, 'e'), (2, 'f')];
    sort_by_key(&mut pairs, |p| p.0);
    assert_eq!(
        pairs,
        vec![(1, 'b'), (1, 'd'), (2, 'a'), (2, 'c'), (2, 'f'), (3, 'e')]
    );

    let mut cached = vec!["beta", "Alpha", "gamma", "alpha"];
    sort_by_cached_key(&mut cached, |s| s.to_ascii_lowercase());
    assert_eq!(cached, vec!["Alpha", "alpha", "beta", "gamma"]);

    let mut rev: Vec<i32> = (0..128).rev().collect();
    sort_unstable_by(&mut rev, i32::cmp);
    assert_eq!(rev, (0..128).collect::<Vec<_>>());

    let mut words = vec!["c", "a", "b", "a"];
    sort_slice(&mut words);
    assert_eq!(words, vec!["a", "a", "b", "c"]);
}

#[test]
fn validates_small_local_svg_and_rejects_oversized_or_non_svg() {
    const MAX: u64 = 512 * 1024;
    let tmp = tempfile::tempdir().unwrap();
    let ok_svg = tmp.path().join("icon.svg");
    std::fs::write(
        &ok_svg,
        "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
    )
    .unwrap();
    assert!(validate_local_svg(&ok_svg, MAX));

    let empty = tmp.path().join("empty.svg");
    std::fs::write(&empty, b"").unwrap();
    assert!(!validate_local_svg(&empty, MAX));

    let not_svg = tmp.path().join("fake.svg");
    std::fs::write(&not_svg, b"not an svg document").unwrap();
    assert!(!validate_local_svg(&not_svg, MAX));

    let huge = tmp.path().join("huge.svg");
    let mut bytes = b"<svg>".to_vec();
    bytes.resize((MAX + 1) as usize, b' ');
    std::fs::write(&huge, &bytes).unwrap();
    assert!(!validate_local_svg(&huge, MAX));

    let png = tmp.path().join("icon.png");
    std::fs::write(&png, b"<svg></svg>").unwrap();
    assert!(!validate_local_svg(&png, MAX));
}

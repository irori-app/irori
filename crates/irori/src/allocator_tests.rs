use super::*;

#[test]
fn formats_mimalloc_stats_json_summary() {
    let sample = r#"{
        "committed": { "current": 10485760, "peak": 20971520 },
        "reserved": { "current": 67108864, "peak": 67108864 },
        "pages": { "current": 42, "peak": 80 },
        "pages_abandoned": { "current": -1, "peak": 3 },
        "purged": 5242880,
        "arena_count": 2
    }"#;
    let summary = format_stats_summary(sample).expect("valid stats JSON should format");
    assert_eq!(
        summary,
        "mimalloc: pages=42 (abandoned=0), purged_total=5.0 MiB, committed=10.0 MiB (peak=20.0 MiB, unchanged by Linux MADV_DONTNEED), reserved=64.0 MiB, arenas=2"
    );
    assert!(format_stats_summary("not json").is_none());
}

#[test]
fn live_stats_json_and_collector_init_work() {
    init();
    irori_core::util::release_freed_memory();
    let json = mimalloc_stats_json().expect("mimalloc stats_json should succeed");
    let summary = format_stats_summary(&json).expect("live stats_json should parse");
    assert!(summary.starts_with("mimalloc: pages="));
    assert!(summary.contains("purged_total="));
    assert!(summary.contains("unchanged by Linux MADV_DONTNEED"));
}

#[test]
fn configured_mimalloc_options_are_applied() {
    const { assert!(MI_OPTION_ALLOW_THP < libmimalloc_sys::_mi_option_last) };
    init();
    // SAFETY: `mi_option_get` reads static mimalloc option descriptors.
    unsafe {
        assert_eq!(libmimalloc_sys::mi_option_get(MI_OPTION_ALLOW_THP), 0);
        assert_eq!(libmimalloc_sys::mi_option_get(MI_OPTION_PURGE_DELAY), 0);
        assert_eq!(libmimalloc_sys::mi_option_get(MI_OPTION_PURGE_DECOMMITS), 1);
        assert_eq!(
            libmimalloc_sys::mi_option_get(MI_OPTION_ARENA_RESERVE),
            ARENA_RESERVE_KIB
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_mimalloc_disables_thp_without_prctl_thp_disable() {
    init();
    // SAFETY: `PR_GET_THP_DISABLE` is a read-only process query.
    let prctl_thp_disabled = unsafe { libc::prctl(libc::PR_GET_THP_DISABLE, 0, 0, 0, 0) };
    assert_eq!(
        prctl_thp_disabled, 0,
        "PR_SET_THP_DISABLE must remain unset so launched games keep THP"
    );

    // Allocate and touch sparse pages to confirm no THP collapse occurs.
    let mut buf = vec![0u8; 16 * 1024 * 1024];
    for i in (0..buf.len()).step_by(64 * 1024) {
        buf[i] = 1;
    }
    std::hint::black_box(&buf);

    let smaps = std::fs::read_to_string("/proc/self/smaps").expect("read /proc/self/smaps");
    let mut in_mimalloc = false;
    let mut saw_mimalloc = false;
    let mut total_thp_kb = 0u64;
    for line in smaps.lines() {
        if line.contains('-') && (line.contains(" rw-p ") || line.contains(" ---p ")) {
            in_mimalloc = line.ends_with("[anon:mimalloc]");
            if in_mimalloc {
                saw_mimalloc = true;
            }
        } else if in_mimalloc && let Some(rest) = line.strip_prefix("AnonHugePages:") {
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            total_thp_kb += kb;
        }
    }
    drop(buf);
    assert!(
        saw_mimalloc,
        "expected at least one [anon:mimalloc] VMA in /proc/self/smaps"
    );
    assert_eq!(
        total_thp_kb, 0,
        "[anon:mimalloc] must not fault Transparent Huge Pages"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn parses_hex_addresses_safely() {
    assert_eq!(parse_hex_usize(b"0"), Some(0));
    assert_eq!(parse_hex_usize(b"7f7558800000"), Some(0x7f75_5880_0000));
    assert_eq!(parse_hex_usize(b"ABCDEF"), Some(0x00ab_cdef));
    assert_eq!(parse_hex_usize(b""), None);
    assert_eq!(parse_hex_usize(b"12g4"), None);
}

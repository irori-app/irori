//! Global allocator configuration for the `irori` desktop binary.
//!
//! Uses `mimalloc` by default to reduce allocation latency and heap
//! fragmentation across GPUI frame updates and catalog parsing. Disable the
//! `mimalloc` Cargo feature (`--no-default-features`) when profiling with
//! `heaptrack` or sanitizers that intercept the system allocator.

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Register the `mimalloc` memory-collection hook with `irori_core`.
///
/// No-op when built with `--no-default-features`.
pub fn init() {
    #[cfg(feature = "mimalloc")]
    irori_core::util::register_memory_collector(|| {
        // SAFETY: `mi_collect(true)` is thread-safe and only reclaims unused
        // mimalloc pages in the calling thread's heap and purges free process
        // arenas back to the OS; it never invalidates live allocations.
        unsafe {
            libmimalloc_sys::mi_collect(true);
        }
    });
}

/// Emit a debug-level summary of `mimalloc` process statistics.
///
/// Returns immediately with zero allocations when `DEBUG` logging is disabled
/// or when built with `--no-default-features`.
pub fn log_stats(context: &str) {
    #[cfg(feature = "mimalloc")]
    {
        if !tracing::enabled!(tracing::Level::DEBUG) {
            return;
        }
        match mimalloc::MiMalloc::stats_json() {
            Ok(raw) => match raw.to_str() {
                Ok(json) => {
                    if let Some(summary) = format_stats_summary(json) {
                        tracing::debug!(context, "{summary}");
                    }
                }
                Err(err) => tracing::debug!(context, %err, "mimalloc stats were not valid UTF-8"),
            },
            Err(err) => tracing::debug!(context, err, "failed to read mimalloc stats"),
        }
    }
    #[cfg(not(feature = "mimalloc"))]
    let _ = context;
}

#[cfg(feature = "mimalloc")]
fn format_stats_summary(json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let non_neg = |v: &serde_json::Value| -> u64 {
        v.as_u64()
            .or_else(|| v.as_i64().map(|n| n.max(0) as u64))
            .unwrap_or(0)
    };
    let current = |key: &str| value.get(key)?.get("current").map(non_neg);
    let peak = |key: &str| value.get(key)?.get("peak").map(non_neg);
    let counter = |key: &str| value.get(key).map(non_neg);

    let committed = current("committed").unwrap_or(0);
    let committed_peak = peak("committed").unwrap_or(0);
    let reserved = current("reserved").unwrap_or(0);
    let pages = current("pages").unwrap_or(0);
    let abandoned = current("pages_abandoned").unwrap_or(0);
    let purged = counter("purged").unwrap_or(0);
    let arenas = counter("arena_count").unwrap_or(0);

    Some(format!(
        "mimalloc: pages={} (abandoned={}), purged_total={}, committed={} (peak={}, unchanged by Linux MADV_DONTNEED), reserved={}, arenas={}",
        pages,
        abandoned,
        irori_core::util::format_bytes(purged),
        irori_core::util::format_bytes(committed),
        irori_core::util::format_bytes(committed_peak),
        irori_core::util::format_bytes(reserved),
        arenas,
    ))
}

#[cfg(all(test, feature = "mimalloc"))]
mod tests {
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
        let raw = mimalloc::MiMalloc::stats_json().expect("mimalloc stats_json should succeed");
        let json = raw.to_str().expect("stats_json should be valid UTF-8");
        let summary = format_stats_summary(json).expect("live stats_json should parse");
        assert!(summary.starts_with("mimalloc: pages="));
        assert!(summary.contains("purged_total="));
        assert!(summary.contains("unchanged by Linux MADV_DONTNEED"));
    }
}

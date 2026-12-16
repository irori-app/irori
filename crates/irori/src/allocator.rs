//! Global allocator configuration for the `irori` desktop binary.
//!
//! Uses `mimalloc` by default to reduce allocation latency and heap
//! fragmentation across GPUI frame updates and catalog parsing. Disable the
//! `mimalloc` Cargo feature (`--no-default-features`) when profiling with
//! `heaptrack` or sanitizers that intercept the system allocator.
//!
//! On Linux distributions with Transparent Huge Pages set to `always`,
//! `mimalloc` v3's 1 GiB arena and 1000 ms purge delay inflate sparse
//! per-thread heaps into 2 MiB THPs. A pre-`main` `.init_array` constructor
//! disables `mimalloc` THP requests, sets zero purge delay, bounds overflow
//! arenas to 64 MiB, and pre-registers an uncommitted `MADV_NOHUGEPAGE` arena
//! so `[anon:mimalloc]` never faults THPs without calling `PR_SET_THP_DISABLE`
//! (which Linux would inherit into launched games).

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// `mimalloc` v3 `mi_option_t` indices from `libmimalloc-sys` 0.1.49
/// (`c_src/mimalloc/v3/include/mimalloc.h`). `libmimalloc-sys` exposes
/// `mi_option_get`/`mi_option_set` but only defines constants for a subset.
#[cfg(feature = "mimalloc")]
const MI_OPTION_PURGE_DECOMMITS: libmimalloc_sys::mi_option_t = 5;
#[cfg(feature = "mimalloc")]
const MI_OPTION_PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;
#[cfg(feature = "mimalloc")]
const MI_OPTION_ARENA_RESERVE: libmimalloc_sys::mi_option_t = 23;
#[cfg(feature = "mimalloc")]
const MI_OPTION_ALLOW_THP: libmimalloc_sys::mi_option_t = 43;

/// Initial overflow arena reservation in KiB (64 MiB, vs `mimalloc`'s 1 GiB default).
#[cfg(feature = "mimalloc")]
const ARENA_RESERVE_KIB: core::ffi::c_long = 64 * 1024;

/// Size of the uncommitted (`PROT_NONE`) Linux `MADV_NOHUGEPAGE` primary arena
/// registered before `main()` (256 MiB virtual, 0 bytes RSS until slices commit).
#[cfg(all(feature = "mimalloc", target_os = "linux"))]
const LINUX_NOHUGEPAGE_ARENA_BYTES: usize = 256 * 1024 * 1024;

/// Linux `prctl` constants for naming anonymous VMAs (`[anon:mimalloc]`).
#[cfg(all(feature = "mimalloc", target_os = "linux"))]
const PR_SET_VMA: libc::c_int = 0x5356_4d41;
#[cfg(all(feature = "mimalloc", target_os = "linux"))]
const PR_SET_VMA_ANON_NAME: libc::c_ulong = 0;

#[cfg(all(feature = "mimalloc", target_os = "linux"))]
unsafe extern "C" {
    /// Exported by `libmimalloc` (`c_src/mimalloc/v3/include/mimalloc.h:337`)
    /// even when `libmimalloc-sys`'s `arena` Cargo feature is not enabled.
    fn mi_manage_os_memory_ex(
        start: *mut core::ffi::c_void,
        size: usize,
        is_committed: bool,
        is_pinned: bool,
        is_zero: bool,
        numa_node: core::ffi::c_int,
        exclusive: bool,
        arena_id: *mut *mut core::ffi::c_void,
    ) -> bool;
}

/// Returns `true` when `name` is set in the process environment, using a
/// zero-allocation lookup safe inside `.init_array` constructors.
#[cfg(all(feature = "mimalloc", unix))]
fn env_is_set(name: &core::ffi::CStr) -> bool {
    // SAFETY: `name` is a valid NUL-terminated static C string and `getenv`
    // is read-only during single-threaded `.init_array` / early `main()` init.
    unsafe { !libc::getenv(name.as_ptr()).is_null() }
}

#[cfg(all(feature = "mimalloc", not(unix)))]
fn env_is_set(name: &str) -> bool {
    std::env::var_os(name).is_some()
}

/// Configure `mimalloc` options idempotently unless explicitly overridden by
/// `MIMALLOC_*` environment variables.
#[cfg(feature = "mimalloc")]
fn configure_mimalloc_options() {
    #[cfg(unix)]
    let (env_allow_thp, env_purge_delay, env_purge_decommits, env_arena_reserve) = (
        env_is_set(c"MIMALLOC_ALLOW_THP"),
        env_is_set(c"MIMALLOC_PURGE_DELAY"),
        env_is_set(c"MIMALLOC_PURGE_DECOMMITS"),
        env_is_set(c"MIMALLOC_ARENA_RESERVE"),
    );
    #[cfg(not(unix))]
    let (env_allow_thp, env_purge_delay, env_purge_decommits, env_arena_reserve) = (
        env_is_set("MIMALLOC_ALLOW_THP"),
        env_is_set("MIMALLOC_PURGE_DELAY"),
        env_is_set("MIMALLOC_PURGE_DECOMMITS"),
        env_is_set("MIMALLOC_ARENA_RESERVE"),
    );

    // SAFETY: All option indices are verified against `libmimalloc-sys` 0.1.49
    // (`v3/include/mimalloc.h`) and bounded below `_mi_option_last` (47).
    // `mi_option_set` updates static option descriptors without allocating.
    unsafe {
        if !env_allow_thp {
            libmimalloc_sys::mi_option_set(MI_OPTION_ALLOW_THP, 0);
        }
        if !env_purge_delay {
            libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DELAY, 0);
        }
        if !env_purge_decommits {
            libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DECOMMITS, 1);
        }
        if !env_arena_reserve {
            libmimalloc_sys::mi_option_set(MI_OPTION_ARENA_RESERVE, ARENA_RESERVE_KIB);
        }
    }
}

/// Pre-register an uncommitted (`PROT_NONE`) anonymous VMA advised with
/// `MADV_NOHUGEPAGE` as `mimalloc`'s primary arena on Linux.
///
/// On kernels with `/sys/kernel/mm/transparent_hugepage/enabled = [always]`,
/// clearing `mi_option_allow_thp` after `mi_process_attach` avoids calling
/// `prctl(PR_SET_THP_DISABLE)` (which would inherit to launched games), so
/// `MADV_NOHUGEPAGE` on the VMA itself is what guarantees `AnonHugePages: 0`
/// from the very first committed slice.
#[cfg(all(feature = "mimalloc", target_os = "linux"))]
fn reserve_nohugepage_arena() {
    // SAFETY: `mi_option_get` reads a static option descriptor without allocating.
    let allow_thp = unsafe { libmimalloc_sys::mi_option_get(MI_OPTION_ALLOW_THP) };
    if allow_thp != 0 {
        return;
    }

    // SAFETY: `mmap` with `PROT_NONE | MAP_PRIVATE | MAP_ANONYMOUS` reserves
    // virtual address space with zero physical pages; `madvise(MADV_NOHUGEPAGE)`
    // marks the VMA before any slice is committed; `prctl(PR_SET_VMA, ...)`
    // optionally labels it `[anon:mimalloc]` (harmless EINVAL on older kernels);
    // `mi_manage_os_memory_ex` hands ownership to `mimalloc` (`is_committed=false`,
    // `is_pinned=false`, `is_zero=true`) so slices commit on demand with
    // `VM_NOHUGEPAGE` inherited and purge via `MADV_DONTNEED`. On failure we
    // immediately `munmap` the reservation.
    unsafe {
        let ptr = libc::mmap(
            core::ptr::null_mut(),
            LINUX_NOHUGEPAGE_ARENA_BYTES,
            libc::PROT_NONE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        if ptr == libc::MAP_FAILED {
            return;
        }
        let _ = libc::madvise(ptr, LINUX_NOHUGEPAGE_ARENA_BYTES, libc::MADV_NOHUGEPAGE);
        let _ = libc::prctl(
            PR_SET_VMA,
            PR_SET_VMA_ANON_NAME,
            ptr as libc::c_ulong,
            LINUX_NOHUGEPAGE_ARENA_BYTES as libc::c_ulong,
            c"mimalloc".as_ptr() as libc::c_ulong,
        );
        let managed = mi_manage_os_memory_ex(
            ptr,
            LINUX_NOHUGEPAGE_ARENA_BYTES,
            false,
            false,
            true,
            -1,
            false,
            core::ptr::null_mut(),
        );
        if !managed {
            let _ = libc::munmap(ptr, LINUX_NOHUGEPAGE_ARENA_BYTES);
        }
    }
}

/// Apply `MADV_NOHUGEPAGE` to every existing `[anon:mimalloc]` VMA listed in
/// `/proc/self/maps` without performing any heap allocations.
///
/// Covers `mimalloc`'s internal pagemap mapping created during `mi_process_attach`
/// as well as any overflow arena reserved beyond `LINUX_NOHUGEPAGE_ARENA_BYTES`.
#[cfg(all(feature = "mimalloc", target_os = "linux"))]
fn advise_nohugepage_mimalloc_vmas() {
    // SAFETY: `mi_option_get` reads a static option descriptor without allocating.
    if unsafe { libmimalloc_sys::mi_option_get(MI_OPTION_ALLOW_THP) } != 0 {
        return;
    }

    // SAFETY: Raw `open`/`read`/`close` of `/proc/self/maps` into a stack buffer
    // performs zero heap allocations, making it safe in `.init_array` and
    // during `mi_collect`.
    let fd = unsafe {
        libc::open(
            c"/proc/self/maps".as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return;
    }

    let mut buf = [0u8; 8192];
    let mut line = [0u8; 512];
    let mut line_len = 0usize;
    let mut line_overflow = false;

    loop {
        // SAFETY: `fd` is a valid open descriptor and `buf` is valid writable memory.
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
        let Some(chunk) = buf.get(..n as usize) else {
            break;
        };
        for &b in chunk {
            if b == b'\n' {
                if !line_overflow && let Some(slice) = line.get(..line_len) {
                    advise_maps_line_if_mimalloc(slice);
                }
                line_len = 0;
                line_overflow = false;
            } else if let Some(slot) = line.get_mut(line_len) {
                *slot = b;
                line_len += 1;
            } else {
                line_overflow = true;
            }
        }
    }
    if !line_overflow
        && line_len > 0
        && let Some(slice) = line.get(..line_len)
    {
        advise_maps_line_if_mimalloc(slice);
    }

    // SAFETY: `fd` is a valid descriptor opened above.
    unsafe {
        libc::close(fd);
    }
}

#[cfg(all(feature = "mimalloc", target_os = "linux"))]
fn parse_hex_usize(bytes: &[u8]) -> Option<usize> {
    if bytes.is_empty() {
        return None;
    }
    let mut val = 0usize;
    for &b in bytes {
        let digit = match b {
            b'0'..=b'9' => (b - b'0') as usize,
            b'a'..=b'f' => (b - b'a' + 10) as usize,
            b'A'..=b'F' => (b - b'A' + 10) as usize,
            _ => return None,
        };
        val = val.checked_mul(16)?.checked_add(digit)?;
    }
    Some(val)
}

#[cfg(all(feature = "mimalloc", target_os = "linux"))]
fn advise_maps_line_if_mimalloc(line: &[u8]) {
    const TAG: &[u8] = b"[anon:mimalloc]";
    if !line.ends_with(TAG) {
        return;
    }
    let Some(dash) = line.iter().position(|&b| b == b'-') else {
        return;
    };
    let Some(rest) = line.get(dash + 1..) else {
        return;
    };
    let Some(space) = rest.iter().position(|&b| b == b' ') else {
        return;
    };
    let (Some(start_bytes), Some(end_bytes)) = (line.get(..dash), rest.get(..space)) else {
        return;
    };
    let (Some(start), Some(end)) = (parse_hex_usize(start_bytes), parse_hex_usize(end_bytes))
    else {
        return;
    };
    if end <= start {
        return;
    }
    let len = end - start;
    // SAFETY: `(start, len)` is an active anonymous VMA belonging to this process
    // as reported by `/proc/self/maps`; `MADV_NOHUGEPAGE` only updates VMA flags
    // and never alters page contents or mappings.
    unsafe {
        let _ = libc::madvise(start as *mut core::ffi::c_void, len, libc::MADV_NOHUGEPAGE);
    }
}

/// Runs in `.init_array` before `main()` performs any Rust heap allocations.
///
/// Calls `mi_process_init()` *before* setting `MI_OPTION_ALLOW_THP = 0`:
/// `mimalloc` v3's `_mi_prim_mem_init` otherwise invokes `prctl(PR_SET_THP_DISABLE, 1)`,
/// which Linux inherits across `fork`/`exec` into launched games. Instead we
/// disable THP strictly on `mimalloc`'s own VMAs via `MADV_NOHUGEPAGE`.
#[cfg(all(feature = "mimalloc", target_os = "linux"))]
extern "C" fn pre_main_configure_mimalloc() {
    // SAFETY: `mi_process_init` is idempotent (`mi_atomic_do_once`) and safe to
    // call during `.init_array` initialization before any arena is reserved.
    unsafe {
        libmimalloc_sys::mi_process_init();
    }
    configure_mimalloc_options();
    reserve_nohugepage_arena();
    advise_nohugepage_mimalloc_vmas();
}

#[cfg(all(feature = "mimalloc", target_os = "linux"))]
#[used]
#[unsafe(link_section = ".init_array")]
static PRE_MAIN_ALLOCATOR_CONFIG: extern "C" fn() = pre_main_configure_mimalloc;

/// Configure `mimalloc` options idempotently and register the memory-collection
/// hook with `irori_core`.
///
/// No-op when built with `--no-default-features`.
pub fn init() {
    #[cfg(feature = "mimalloc")]
    {
        configure_mimalloc_options();
        #[cfg(target_os = "linux")]
        advise_nohugepage_mimalloc_vmas();
        irori_core::util::register_memory_collector(|| {
            // SAFETY: `mi_collect(true)` is thread-safe and only reclaims unused
            // mimalloc pages in the calling thread's heap and purges free process
            // arenas back to the OS; it never invalidates live allocations.
            unsafe {
                libmimalloc_sys::mi_collect(true);
            }
        });
    }
}

/// Re-apply `MADV_NOHUGEPAGE` to any newly reserved `mimalloc` VMAs on Linux.
///
/// Called once per memory sweep on the main thread rather than inside the
/// per-worker `mi_collect` callback so `/proc/self/maps` is scanned once instead
/// of concurrently across every swept worker thread.
pub fn advise_nohugepage() {
    #[cfg(all(feature = "mimalloc", target_os = "linux"))]
    advise_nohugepage_mimalloc_vmas();
}

/// Read mimalloc's process statistics JSON directly from `libmimalloc-sys`,
/// casting to `std::ffi::c_char` because `libmimalloc-sys` binds `c_char` as
/// `u8` on ARM64 while `std::ffi::c_char` is `i8` on `aarch64-pc-windows-msvc`.
#[cfg(feature = "mimalloc")]
fn mimalloc_stats_json() -> Result<String, &'static str> {
    // SAFETY: `mi_stats_get_json(0, null)` allocates a NUL-terminated JSON string
    // with mimalloc (or returns null on failure) that must be freed with `mi_free`.
    unsafe {
        let ptr = libmimalloc_sys::mi_stats_get_json(0, std::ptr::null_mut());
        if ptr.is_null() {
            return Err("failed to call mi_stats_get_json");
        }
        let result = std::ffi::CStr::from_ptr(ptr.cast::<std::ffi::c_char>())
            .to_str()
            .map(str::to_owned)
            .map_err(|_| "mimalloc stats were not valid UTF-8");
        libmimalloc_sys::mi_free(ptr.cast());
        result
    }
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
        match mimalloc_stats_json() {
            Ok(json) => {
                if let Some(summary) = format_stats_summary(&json) {
                    tracing::debug!(context, "{summary}");
                }
            }
            Err(err) => tracing::debug!(context, err, "failed to read mimalloc stats"),
        }
    }
    #[cfg(not(feature = "mimalloc"))]
    let _ = context;
}

#[cfg(feature = "mimalloc")]
fn format_stats_summary(json: &str) -> Option<String> {
    let value: serde_json::Value = irori_core::json_store::from_str(json).ok()?;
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
}

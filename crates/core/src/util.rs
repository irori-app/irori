//! Formatting and parsing helpers shared by stores and UI.

use std::cmp::Ordering;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

static MEMORY_COLLECTOR: OnceLock<fn()> = OnceLock::new();

/// `1536` → `"1.5 KiB"`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if v >= 100.0 {
        format!("{v:.0} {}", UNITS[unit])
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

/// Parse sizes such as `"12.3 GiB"`, `"512 MB"`, `"1,024.5 MiB"`.
pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().replace(',', "");
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let num: f64 = num.trim().parse().ok()?;
    let mult: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" | "bytes" => 1.0,
        "kb" => 1e3,
        "kib" | "k" => 1024.0,
        "mb" => 1e6,
        "mib" | "m" => 1024.0 * 1024.0,
        "gb" => 1e9,
        "gib" | "g" => 1024.0 * 1024.0 * 1024.0,
        "tb" => 1e12,
        "tib" | "t" => 1024f64.powi(4),
        _ => return None,
    };
    Some((num * mult) as u64)
}

/// `3725` → `"1h 2m"`, `95` → `"1m 35s"`.
pub fn format_duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    match (h, m) {
        (0, 0) => format!("{s}s"),
        (0, _) => format!("{m}m {s}s"),
        _ => format!("{h}h {m}m"),
    }
}

/// Format an unsigned integer with its digits grouped in threes by `separator`.
pub fn format_grouped(n: u64, separator: &str) -> String {
    let digits = n.to_string();
    if digits.len() <= 3 || separator.is_empty() {
        return digits;
    }
    let mut out = String::with_capacity(digits.len() + (digits.len() - 1) / 3 * separator.len());
    for (i, b) in digits.bytes().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(separator);
        }
        out.push(b as char);
    }
    out
}

/// Format an unsigned integer with ASCII comma thousands separators (`1234` -> `"1,234"`).
pub fn format_thousands(n: u64) -> String {
    format_grouped(n, ",")
}

/// Minutes of playtime as `"12 h 5 min"` or `"1,234 h"`.
pub fn format_playtime(minutes: u64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{} h", format_thousands(h)),
        (h, m) => format!("{} h {m} min", format_thousands(h)),
    }
}

/// Whether `path` is a file the user may execute (any file off Unix).
pub fn is_executable(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// Whether `path` has a `.svg` extension (ASCII case-insensitive).
pub fn is_svg_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

/// Validate off the UI thread that a local `.svg` file exists, stays within
/// `max_bytes`, and contains an `<svg` element header within its leading 4 KiB.
pub fn validate_local_svg(path: &std::path::Path, max_bytes: u64) -> bool {
    use std::io::Read as _;

    const SVG_SNIFF_BYTES: u64 = 4096;
    if !is_svg_path(path) {
        return false;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 || meta.len() > max_bytes {
        return false;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = Vec::with_capacity(SVG_SNIFF_BYTES.min(meta.len()) as usize);
    if file.take(SVG_SNIFF_BYTES).read_to_end(&mut buf).is_err() {
        return false;
    }
    buf.windows(4).any(|w| w.eq_ignore_ascii_case(b"<svg"))
}

/// Whether `path` is a readable directory the current user can write to.
///
/// On Unix, uses `access(W_OK)` so root-owned `0755` mounts (such as `/srv` or
/// `/swap`) are excluded without creating probe files. On other platforms,
/// verifies the directory can be opened; read-only mount flags are checked
/// separately by callers.
pub fn is_dir_writable(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        nix::unistd::access(path, nix::unistd::AccessFlags::W_OK).is_ok()
            && std::fs::read_dir(path).is_ok()
    }
    #[cfg(not(unix))]
    {
        std::fs::read_dir(path).is_ok()
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Current time as RFC 3339 (UTC).
pub fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// Unix seconds as RFC 3339 (UTC).
pub fn rfc3339_from_unix(secs: i64) -> Option<String> {
    time::OffsetDateTime::from_unix_timestamp(secs)
        .ok()?
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}

/// Register the global allocator's memory-collection hook (for example,
/// `mimalloc`'s `mi_collect`). Only the first registration takes effect.
pub fn register_memory_collector(collector: fn()) {
    let _ = MEMORY_COLLECTOR.set(collector);
}

/// Hand freed heap pages back to the OS.
///
/// Invokes any collector registered via [`register_memory_collector`] (such as
/// `mimalloc`'s `mi_collect(true)`) and, on Linux/glibc, also calls
/// `malloc_trim(0)` for C library arenas (e.g. Mesa/Vulkan) and
/// `--no-default-features` builds. Callers doing background work should run
/// this on a blocking worker thread rather than the UI thread.
pub fn release_freed_memory() {
    if let Some(collect) = MEMORY_COLLECTOR.get() {
        collect();
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim(0)` only releases free pages back to the OS and is thread-safe.
    #[expect(unsafe_code, reason = "Unix libc FFI call")]
    unsafe {
        nix::libc::malloc_trim(0);
    }
}

/// Parse RFC 3339 to unix seconds.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|t| t.unix_timestamp())
}

/// Parse an RFC 3339 timestamp or a bare `YYYY-MM-DD` date (midnight UTC) to
/// unix seconds without heap allocations.
pub fn parse_date_time(s: &str) -> Option<i64> {
    if s.len() > 10
        && let Some(ts) = parse_rfc3339(s)
    {
        return Some(ts);
    }
    parse_bare_date_utc(s)
}

fn parse_bare_date_utc(s: &str) -> Option<i64> {
    let bytes = s.as_bytes().get(..10)?;
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year = i32::try_from(parse_ascii_digits(&bytes[0..4])?).ok()?;
    let month = u8::try_from(parse_ascii_digits(&bytes[5..7])?).ok()?;
    let day = u8::try_from(parse_ascii_digits(&bytes[8..10])?).ok()?;
    let month = time::Month::try_from(month).ok()?;
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    Some(date.midnight().assume_utc().unix_timestamp())
}

fn parse_ascii_digits(bytes: &[u8]) -> Option<u32> {
    let mut value = 0u32;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(b - b'0');
    }
    Some(value)
}

#[inline(never)]
fn sort_indices_stable(len: usize, cmp: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    order.sort_by(|&a, &b| cmp(a, b));
    order
}

#[inline(never)]
fn sort_indices_unstable(len: usize, cmp: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    order.sort_unstable_by(|&a, &b| cmp(a, b));
    order
}

fn apply_permutation<T>(slice: &mut [T], order: &mut [usize]) {
    for i in 0..order.len() {
        if order.get(i).copied() == Some(i) {
            continue;
        }
        let mut cur = i;
        while let Some(&next) = order.get(cur) {
            if let Some(slot) = order.get_mut(cur) {
                *slot = cur;
            }
            if next == i || next >= slice.len() {
                break;
            }
            slice.swap(cur, next);
            cur = next;
        }
    }
}

/// Stable sort using a type-erased comparator and a single `usize`
/// monomorphization of `core::slice::sort`, avoiding per-`(T, F)` code bloat.
#[inline(never)]
pub fn sort_by_erased<T>(slice: &mut [T], cmp: &mut dyn FnMut(&T, &T) -> Ordering) {
    if slice.len() <= 1 {
        return;
    }
    let mut order = sort_indices_stable(
        slice.len(),
        &mut |a, b| match (slice.get(a), slice.get(b)) {
            (Some(lhs), Some(rhs)) => cmp(lhs, rhs),
            _ => Ordering::Equal,
        },
    );
    apply_permutation(slice, &mut order);
}

/// Unstable sort using a type-erased comparator and a single `usize`
/// monomorphization of `core::slice::sort`, avoiding per-`(T, F)` code bloat.
#[inline(never)]
pub fn sort_unstable_by_erased<T>(slice: &mut [T], cmp: &mut dyn FnMut(&T, &T) -> Ordering) {
    if slice.len() <= 1 {
        return;
    }
    let mut order = sort_indices_unstable(slice.len(), &mut |a, b| match (
        slice.get(a),
        slice.get(b),
    ) {
        (Some(lhs), Some(rhs)) => cmp(lhs, rhs),
        _ => Ordering::Equal,
    });
    apply_permutation(slice, &mut order);
}

/// Stable sort wrapper around [`sort_by_erased`].
pub fn sort_by<T, F>(slice: &mut [T], mut cmp: F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    sort_by_erased(slice, &mut cmp);
}

/// Stable sort by extracted key via [`sort_by_erased`].
pub fn sort_by_key<T, K, F>(slice: &mut [T], mut key: F)
where
    K: Ord,
    F: FnMut(&T) -> K,
{
    sort_by_erased(slice, &mut |a, b| key(a).cmp(&key(b)));
}

/// Stable sort by cached key using a single `usize` sort instantiation.
pub fn sort_by_cached_key<T, K, F>(slice: &mut [T], mut key: F)
where
    K: Ord,
    F: FnMut(&T) -> K,
{
    if slice.len() <= 1 {
        return;
    }
    let keys: Vec<K> = slice.iter().map(&mut key).collect();
    let mut order =
        sort_indices_stable(slice.len(), &mut |a, b| match (keys.get(a), keys.get(b)) {
            (Some(lhs), Some(rhs)) => lhs.cmp(rhs),
            _ => Ordering::Equal,
        });
    apply_permutation(slice, &mut order);
}

/// Unstable sort wrapper around [`sort_unstable_by_erased`].
pub fn sort_unstable_by<T, F>(slice: &mut [T], mut cmp: F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    sort_unstable_by_erased(slice, &mut cmp);
}

/// Stable natural-order sort wrapper around [`sort_by_erased`].
pub fn sort_slice<T: Ord>(slice: &mut [T]) {
    sort_by_erased(slice, &mut T::cmp);
}

#[cfg(test)]
#[path = "util_tests.rs"]
mod tests;

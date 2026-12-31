//! Cross-platform `file://` URL and local filesystem path resolution for
//! artwork and media references.
//!
//! Handles both RFC 8089 `file://` URLs emitted by `url::Url::from_file_path`
//! (such as `file:///C:/Users/me/my%20cover.jpg` on Windows and
//! `file:///home/me/my%20cover.jpg` on Unix) and legacy unencoded
//! `format!("file://{}", path.display())` strings while rejecting remote UNC
//! hosts (`file://server/share/...`).

use std::path::{Path, PathBuf};

fn has_file_scheme(raw: &str) -> bool {
    raw.get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
}

fn has_data_scheme(raw: &str) -> bool {
    raw.get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let Some(hi) = bytes.get(i + 1).copied().and_then(hex_nibble)
            && let Some(lo) = bytes.get(i + 2).copied().and_then(hex_nibble)
        {
            let decoded = (hi << 4) | lo;
            if decoded == 0 {
                return None;
            }
            out.push(decoded);
            i += 3;
        } else {
            if b == 0 {
                return None;
            }
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn windows_drive_path(raw: &str) -> Option<PathBuf> {
    if raw.contains('\0') {
        return None;
    }
    let candidate = raw.strip_prefix('/').unwrap_or(raw);
    let bytes = candidate.as_bytes();
    let drive = bytes.first().copied()?;
    let sep = bytes.get(1).copied()?;
    if !drive.is_ascii_alphabetic() || !matches!(sep, b':' | b'|') {
        return None;
    }
    if let Some(&after) = bytes.get(2)
        && !matches!(after, b'/' | b'\\')
    {
        return None;
    }
    let tail = candidate.get(2..).unwrap_or_default().replace('/', "\\");
    let mut normalized = String::with_capacity(2 + tail.len());
    normalized.push(drive as char);
    normalized.push(':');
    normalized.push_str(&tail);
    Some(PathBuf::from(normalized))
}

pub(crate) fn parse_file_url_for_os(raw: &str, windows: bool) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.contains('\0') || !has_file_scheme(trimmed) {
        return None;
    }
    let rest = trimmed.get(7..)?;
    if rest.starts_with("//") || rest.starts_with("\\\\") {
        return None;
    }
    if let Ok(parsed) = reqwest::Url::parse(trimmed)
        && parsed.scheme() == "file"
    {
        if parsed
            .host_str()
            .is_some_and(|h| !h.is_empty() && !h.eq_ignore_ascii_case("localhost"))
        {
            return None;
        }
        if parsed.query().is_none() && parsed.fragment().is_none() {
            if parsed.path().starts_with("//") {
                return None;
            }
            if windows {
                let decoded = percent_decode_utf8(parsed.path())?;
                return windows_drive_path(&decoded);
            }
            #[cfg(unix)]
            if let Ok(path) = parsed.to_file_path() {
                use std::os::unix::ffi::OsStrExt as _;
                if path.as_os_str().as_bytes().contains(&0) {
                    return None;
                }
                return Some(path);
            }
            let decoded = percent_decode_utf8(parsed.path())?;
            return decoded.starts_with('/').then(|| PathBuf::from(decoded));
        }
    }

    // Legacy fallback for unencoded `format!("file://{}", path.display())` strings
    // whose OS path contains `#`, `?`, or characters that `Url::parse` splits or rejects.
    let rest = if rest
        .get(..9)
        .is_some_and(|p| p.eq_ignore_ascii_case("localhost"))
        && rest.as_bytes().get(9) == Some(&b'/')
    {
        rest.get(9..)?
    } else {
        rest
    };
    if rest.starts_with("//") || rest.starts_with("\\\\") {
        return None;
    }
    if windows {
        windows_drive_path(rest)
    } else {
        rest.starts_with('/').then(|| PathBuf::from(rest))
    }
}

/// Parse a local `file://` URL into an OS [`PathBuf`], rejecting remote hosts.
pub fn parse_file_url(raw: &str) -> Option<PathBuf> {
    parse_file_url_for_os(raw, cfg!(windows))
}

/// Resolve a `file://` URL or absolute OS path to a local [`PathBuf`].
pub fn local_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if has_file_scheme(trimmed) {
        return parse_file_url(trimmed);
    }
    if trimmed.contains("://") || has_data_scheme(trimmed) {
        return None;
    }
    let path = Path::new(trimmed);
    path.is_absolute().then(|| path.to_path_buf())
}

/// Resolve a `file://` URL or filesystem path (expanding `~/`) to a local [`PathBuf`].
pub fn local_path_expanding_home(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if has_file_scheme(trimmed) {
        return parse_file_url(trimmed);
    }
    if trimmed.contains("://") || has_data_scheme(trimmed) {
        return None;
    }
    Some(irori_core::paths::expand_home(trimmed))
}

#[cfg(test)]
#[path = "file_url_tests.rs"]
mod tests;

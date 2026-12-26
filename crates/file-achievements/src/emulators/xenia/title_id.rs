//! Xbox 360 Title ID extraction (XEX2, STFS/GOD containers, filename/folder
//! tags) and Xenia config/content directory resolution.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use crate::emulators::find_child_ci;

const MAX_CONFIG_BYTES: u64 = 256 * 1024;
pub(super) const XEX2_MAGIC: &[u8; 4] = b"XEX2";
pub(super) const XEX2_HEADER_LEN: usize = 24;
pub(super) const XEX2_EXECUTION_INFO_KEY: u32 = 0x0004_0006;
const XEX2_MAX_OPT_HEADERS: usize = 512;
pub(super) const STFS_HEADER_MIN_LEN: usize = 0x364;
pub(super) const STFS_TITLE_ID_OFFSET: usize = 0x360;

/// Known Xbox 360 STFS content-type folder IDs that must never be mistaken for
/// a game Title ID when scanning path components.
const NON_TITLE_HEX_IDS: &[&str] = &[
    "00000000", "00000001", "00000002", "00004000", "00007000", "00010000", "00020000", "00030000",
    "00040000", "00080000", "00090000", "000B0000", "000D0000", "FFFE07D1",
];

const XENIA_CONFIG_FILES: &[&str] = &[
    "xenia-canary.config.toml",
    "xenia-edge.config.toml",
    "xenia.config.toml",
];

/// Resolve Xenia `content` directories rooted at `root` (such as an Irori
/// managed engine home, an adopted portable folder, or a user-chosen portable
/// binary folder).
///
/// Honors `content_root` and `storage_root` from `xenia*.config.toml` inside
/// `root`. When `require_portable_or_content` is true, `root/content` is only
/// added if `content/` exists or `portable.txt` sits beside the executable.
pub fn content_dirs_for_root(root: &Path, require_portable_or_content: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for cfg_name in XENIA_CONFIG_FILES {
        if let Some(cfg_path) = find_child_ci(root, cfg_name)
            && let Some(dir) = content_dir_from_config(&cfg_path)
            && !out.contains(&dir)
        {
            out.push(dir);
        }
    }

    if let Some(existing) = find_child_dir_ci(root, "content") {
        if !out.contains(&existing) {
            out.push(existing);
        }
    } else if !require_portable_or_content || find_child_ci(root, "portable.txt").is_some() {
        let candidate = root.join("content");
        if !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    out
}

/// Parse `[Storage] content_root` (or fallback `storage_root/content`) from a
/// Xenia TOML config file.
pub fn content_dir_from_config(config_path: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(config_path).ok()?;
    if meta.len() > MAX_CONFIG_BYTES {
        return None;
    }
    let file = File::open(config_path).ok()?;
    let mut text = String::new();
    file.take(MAX_CONFIG_BYTES).read_to_string(&mut text).ok()?;

    let mut in_storage = false;
    let mut content_root: Option<String> = None;
    let mut storage_root: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            if let Some(end) = line.find(']')
                && let Some(section) = line.get(1..end)
            {
                in_storage = section.trim().eq_ignore_ascii_case("storage");
            }
            continue;
        }
        if !in_storage {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.eq_ignore_ascii_case("content_root") {
            content_root = parse_toml_string(val);
        } else if key.eq_ignore_ascii_case("storage_root") {
            storage_root = parse_toml_string(val);
        }
    }

    let base = config_path.parent().unwrap_or_else(|| Path::new(""));
    if let Some(raw) = content_root.filter(|s| !s.is_empty()) {
        return Some(resolve_config_path(base, &raw));
    }
    if let Some(raw) = storage_root.filter(|s| !s.is_empty()) {
        return Some(resolve_config_path(base, &raw).join("content"));
    }
    None
}

fn resolve_config_path(base: &Path, raw: &str) -> PathBuf {
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

fn parse_toml_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    let quote = chars.next()?;
    match quote {
        '\'' => {
            let mut out = String::new();
            for ch in chars {
                if ch == '\'' {
                    return Some(out.trim().to_string());
                }
                out.push(ch);
            }
            None
        }
        '"' => {
            let mut out = String::new();
            let mut escaped = false;
            for ch in chars {
                if escaped {
                    match ch {
                        '\\' => out.push('\\'),
                        '"' => out.push('"'),
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        other => out.push(other),
                    }
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    return Some(out.trim().to_string());
                } else {
                    out.push(ch);
                }
            }
            None
        }
        _ => None,
    }
}

/// Extract an Xbox 360 8-hex-digit Title ID from a game's `default.xex` /
/// `*.xex` (XEX2 header `0x00040006`), STFS/GOD container header (`CON ` /
/// `LIVE` / `PIRS`), or explicit filename/folder tag.
pub fn extract_game_title_id(game_path: &Path) -> Option<String> {
    if game_path.is_dir() {
        if let Some(xex) = find_child_ci(game_path, "default.xex")
            && let Some(tid) = read_xex2_title_id(&xex)
        {
            return Some(tid);
        }
    } else if game_path.is_file()
        && let Some(tid) = read_binary_title_id(game_path)
    {
        return Some(tid);
    }
    extract_title_id_from_path(game_path)
}

fn read_binary_title_id(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).ok()?;
    match &magic {
        b"XEX2" => read_xex2_title_id(path),
        b"CON " | b"LIVE" | b"PIRS" => read_stfs_title_id(path),
        _ => None,
    }
}

/// Parse the Execution Info optional header (`0x00040006`) of a XEX2 binary.
fn read_xex2_title_id(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; XEX2_HEADER_LEN];
    file.read_exact(&mut header).ok()?;
    if header.get(..4) != Some(XEX2_MAGIC.as_slice()) {
        return None;
    }
    let opt_count = super::be32(&header, 20).ok()? as usize;
    if opt_count == 0 || opt_count > XEX2_MAX_OPT_HEADERS {
        return None;
    }
    let table_len = opt_count.checked_mul(8)?;
    let mut table = vec![0u8; table_len];
    file.read_exact(&mut table).ok()?;

    for i in 0..opt_count {
        let at = i * 8;
        let key = super::be32(&table, at).ok()?;
        let val = super::be32(&table, at + 4).ok()?;
        if key != XEX2_EXECUTION_INFO_KEY {
            continue;
        }
        // Execution Info payload is at file offset `val`; Title ID is at +0x0C.
        let tid_offset = u64::from(val).checked_add(0x0C)?;
        file.seek(SeekFrom::Start(tid_offset)).ok()?;
        let mut tid_bytes = [0u8; 4];
        file.read_exact(&mut tid_bytes).ok()?;
        let tid = u32::from_be_bytes(tid_bytes);
        return format_valid_title_id(tid);
    }
    None
}

/// Read the 4-byte Title ID at offset `0x360` in an STFS (`CON `/`LIVE`/`PIRS`)
/// container.
fn read_stfs_title_id(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut buf = [0u8; STFS_HEADER_MIN_LEN];
    file.read_exact(&mut buf).ok()?;
    match buf.get(..4) {
        Some(b"CON " | b"LIVE" | b"PIRS") => {}
        _ => return None,
    }
    let tid = super::be32(&buf, STFS_TITLE_ID_OFFSET).ok()?;
    format_valid_title_id(tid)
}

fn format_valid_title_id(tid: u32) -> Option<String> {
    if tid == 0 {
        return None;
    }
    let hex = format!("{tid:08X}");
    (!NON_TITLE_HEX_IDS.contains(&hex.as_str())).then_some(hex)
}

/// Extract an explicit 8-hex-digit Title ID from the file name (`[4D5307E6]` /
/// `(4D5307E6)`) or a nearby parent folder named `<TITLE_ID>` (such as a GOD
/// `<TITLE_ID>/00007000/<package>` tree).
fn extract_title_id_from_path(path: &Path) -> Option<String> {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && let Some(tid) = extract_delimited_hex_id(name)
    {
        return Some(tid);
    }
    for anc in path.ancestors().skip(1).take(3) {
        let Some(name) = anc.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(tid) = parse_exact_hex_title_id(name) {
            return Some(tid);
        }
        if let Some(tid) = extract_delimited_hex_id(name) {
            return Some(tid);
        }
    }
    None
}

fn extract_delimited_hex_id(text: &str) -> Option<String> {
    for (open, close) in [('[', ']'), ('(', ')')] {
        let mut rest = text;
        while let Some((_, after)) = rest.split_once(open) {
            let Some((inside, tail)) = after.split_once(close) else {
                break;
            };
            if let Some(tid) = parse_exact_hex_title_id(inside.trim()) {
                return Some(tid);
            }
            rest = tail;
        }
    }
    None
}

fn parse_exact_hex_title_id(raw: &str) -> Option<String> {
    if raw.len() != 8 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if !raw.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let upper = raw.to_ascii_uppercase();
    (!NON_TITLE_HEX_IDS.contains(&upper.as_str())).then_some(upper)
}

pub(super) fn find_child_dir_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.is_dir() {
        return Some(exact);
    }
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let ok_name = entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name);
        (ok_name && entry.path().is_dir()).then(|| entry.path())
    })
}

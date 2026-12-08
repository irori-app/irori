//! Bounded reader for Steam's local `appcache/appinfo.vdf` (v27, v28, v29)
//! extracting `common.oslist` platform metadata without network requests.

use std::borrow::Cow;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use irori_core::InstallPlatform;

const MAGIC_V27: u32 = 0x0756_4427;
const MAGIC_V28: u32 = 0x0756_4428;
const MAGIC_V29: u32 = 0x0756_4429;

/// Maximum `appinfo.vdf` size read into memory (128 MiB).
const MAX_FILE_BYTES: usize = 128 * 1024 * 1024;

/// Maximum nested binary VDF object depth.
const MAX_VDF_DEPTH: usize = 16;

/// Maximum string-table entries permitted in a v29 header.
const MAX_STRING_TABLE_ENTRIES: usize = 2_000_000;

/// Maximum length of a single inline VDF string or key.
const MAX_STRING_BYTES: usize = 64 * 1024;

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let slice = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn skip(&mut self, len: usize) -> Option<()> {
        self.read_bytes(len).map(|_| ())
    }

    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn read_u32(&mut self) -> Option<u32> {
        let bytes: [u8; 4] = self.read_bytes(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes))
    }

    fn read_i64(&mut self) -> Option<i64> {
        let bytes: [u8; 8] = self.read_bytes(8)?.try_into().ok()?;
        Some(i64::from_le_bytes(bytes))
    }

    fn read_cstr_bytes(&mut self) -> Option<&'a [u8]> {
        let tail = self.data.get(self.pos..)?;
        let search_len = tail.len().min(MAX_STRING_BYTES);
        let nul_rel = tail.get(..search_len)?.iter().position(|&b| b == 0)?;
        let str_bytes = tail.get(..nul_rel)?;
        self.pos = self.pos.checked_add(nul_rel + 1)?;
        Some(str_bytes)
    }

    fn read_lossy_cstr(&mut self) -> Option<Cow<'a, str>> {
        self.read_cstr_bytes().map(String::from_utf8_lossy)
    }

    fn skip_wide_cstr(&mut self) -> Option<()> {
        let mut units = 0usize;
        let max_units = MAX_STRING_BYTES / 2;
        while units < max_units {
            let pair = self.read_bytes(2)?;
            units += 1;
            if pair == [0, 0] {
                return Some(());
            }
        }
        None
    }
}

/// Read `common.oslist` for `app_id` from `steam_dir/appcache/appinfo.vdf`.
/// Returns `None` if the file is missing, oversized, corrupt, or lacks `oslist`.
pub(crate) fn read_app_platforms(steam_dir: &Path, app_id: u32) -> Option<Vec<InstallPlatform>> {
    let path = super::paths::resolve_existing_segments(steam_dir, &["appcache", "appinfo.vdf"])
        .unwrap_or_else(|| steam_dir.join("appcache").join("appinfo.vdf"));
    let file = std::fs::File::open(&path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > MAX_FILE_BYTES as u64 {
        tracing::debug!(
            "skipping oversized appinfo.vdf ({} bytes) at {}",
            len,
            path.display()
        );
        return None;
    }
    let mut buf = Vec::with_capacity(usize::try_from(len).ok()?.min(1024 * 1024));
    file.take((MAX_FILE_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > MAX_FILE_BYTES {
        return None;
    }
    let oslist = parse_appinfo_oslist(&buf, app_id)?;
    let platforms = parse_oslist(&oslist);
    (!platforms.is_empty()).then_some(platforms)
}

/// Check each Steam directory in order and return the first conclusive
/// `common.oslist` platform list for `app_id`.
pub(crate) fn read_platforms_from_steam_dirs(
    steam_dirs: &[PathBuf],
    app_id: u32,
) -> Option<Vec<InstallPlatform>> {
    steam_dirs
        .iter()
        .find_map(|dir| read_app_platforms(dir, app_id))
}

/// Parse `common.oslist` comma-separated tokens into [`InstallPlatform`] values.
pub(crate) fn parse_oslist(oslist: &str) -> Vec<InstallPlatform> {
    let mut out = Vec::new();
    for part in oslist.split(',') {
        let p = match part.trim().to_ascii_lowercase().as_str() {
            "windows" => InstallPlatform::Windows,
            "macos" | "mac" => InstallPlatform::Mac,
            "linux" => InstallPlatform::Linux,
            _ => continue,
        };
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Parse `common.oslist` for `target_app_id` from raw `appinfo.vdf` bytes
/// (supports v27, v28, and v29 with trailing string table).
pub(crate) fn parse_appinfo_oslist(data: &[u8], target_app_id: u32) -> Option<String> {
    let mut cur = Cursor::new(data);
    let magic = cur.read_u32()?;
    let (version, meta_bytes_after_size) = match magic {
        MAGIC_V27 => (27u32, 40usize),
        MAGIC_V28 => (28u32, 60usize),
        MAGIC_V29 => (29u32, 60usize),
        _ => return None,
    };
    let _universe = cur.read_u32()?;
    let string_table_offset = if version == 29 {
        let raw = cur.read_i64()?;
        let off = usize::try_from(raw).ok()?;
        if off < cur.pos || off > data.len() {
            return None;
        }
        Some(off)
    } else {
        None
    };

    loop {
        let app_id = cur.read_u32()?;
        if app_id == 0 {
            return None;
        }
        let size = usize::try_from(cur.read_u32()?).ok()?;
        let entry_bytes = cur.read_bytes(size)?;
        if app_id != target_app_id {
            continue;
        }
        let mut entry = Cursor::new(entry_bytes);
        entry.skip(meta_bytes_after_size)?;
        let string_table = match string_table_offset {
            Some(off) => Some(parse_string_table(data.get(off..)?)?),
            None => None,
        };
        return find_oslist(&mut entry, string_table.as_deref(), 0, false)
            .ok()
            .flatten();
    }
}

fn parse_string_table(data: &[u8]) -> Option<Vec<Cow<'_, str>>> {
    let mut cur = Cursor::new(data);
    let count = usize::try_from(cur.read_u32()?).ok()?;
    if count > MAX_STRING_TABLE_ENTRIES {
        return None;
    }
    let mut table = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        table.push(cur.read_lossy_cstr()?);
    }
    Some(table)
}

fn find_oslist(
    cur: &mut Cursor<'_>,
    string_table: Option<&[Cow<'_, str>]>,
    depth: usize,
    in_common: bool,
) -> Result<Option<String>, ()> {
    if depth >= MAX_VDF_DEPTH {
        return Err(());
    }
    loop {
        let type_byte = cur.read_u8().ok_or(())?;
        if type_byte == 0x08 {
            return Ok(None);
        }
        let key = match string_table {
            Some(table) => {
                let idx = usize::try_from(cur.read_u32().ok_or(())?).map_err(|_| ())?;
                Cow::Borrowed(table.get(idx).ok_or(())?.as_ref())
            }
            None => cur.read_lossy_cstr().ok_or(())?,
        };
        match type_byte {
            0x00 => {
                let next_in_common = key.eq_ignore_ascii_case("common");
                if let Some(found) = find_oslist(cur, string_table, depth + 1, next_in_common)? {
                    return Ok(Some(found));
                }
            }
            0x01 => {
                let raw = cur.read_cstr_bytes().ok_or(())?;
                if in_common && key.eq_ignore_ascii_case("oslist") {
                    let val = std::str::from_utf8(raw).map_err(|_| ())?;
                    return Ok(Some(val.to_string()));
                }
            }
            0x02 | 0x03 | 0x04 | 0x06 => cur.skip(4).ok_or(())?,
            0x07 | 0x0A => cur.skip(8).ok_or(())?,
            0x05 => cur.skip_wide_cstr().ok_or(())?,
            _ => return Err(()),
        }
    }
}

//! On-demand decoding of bundled themes, fonts and icon sets.
const BUNDLE_MAGIC: &[u8; 4] = b"IRB1";

const BUNDLED_THEMES_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/assets/themes.zst"));
const BUNDLED_FONTS_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/assets/fonts.zst"));

/// Decompress a `crates/ui/build.rs` `IRB1` Zstandard bundle into all entries.
pub(crate) fn unpack_zstd_bundle(compressed: &[u8]) -> Option<Vec<Vec<u8>>> {
    let raw = zstd::stream::decode_all(compressed).ok()?;
    let rest = raw.strip_prefix(BUNDLE_MAGIC)?;
    let count_bytes: [u8; 4] = rest.get(..4)?.try_into().ok()?;
    let count = u32::from_le_bytes(count_bytes) as usize;
    let mut out = Vec::with_capacity(count);
    let mut off = 4usize;
    for _ in 0..count {
        let len_bytes: [u8; 4] = rest.get(off..off.checked_add(4)?)?.try_into().ok()?;
        off = off.checked_add(4)?;
        let len = u32::from_le_bytes(len_bytes) as usize;
        let end = off.checked_add(len)?;
        out.push(rest.get(off..end)?.to_vec());
        off = end;
    }
    Some(out)
}

/// Decompress a `crates/ui/build.rs` `IRB1` Zstandard bundle and copy only
/// entry `target_idx`, dropping the transient buffer before returning.
pub(crate) fn unpack_zstd_bundle_at(compressed: &[u8], target_idx: usize) -> Option<Vec<u8>> {
    let raw = zstd::stream::decode_all(compressed).ok()?;
    let rest = raw.strip_prefix(BUNDLE_MAGIC)?;
    let count_bytes: [u8; 4] = rest.get(..4)?.try_into().ok()?;
    let count = u32::from_le_bytes(count_bytes) as usize;
    if target_idx >= count {
        return None;
    }
    let mut off = 4usize;
    for idx in 0..=target_idx {
        let len_bytes: [u8; 4] = rest.get(off..off.checked_add(4)?)?.try_into().ok()?;
        off = off.checked_add(4)?;
        let len = u32::from_le_bytes(len_bytes) as usize;
        let end = off.checked_add(len)?;
        if idx == target_idx {
            return Some(rest.get(off..end)?.to_vec());
        }
        off = end;
    }
    None
}

pub(super) fn bundled_themes() -> Vec<String> {
    let Some(entries) = unpack_zstd_bundle(BUNDLED_THEMES_ZST) else {
        tracing::warn!("could not decompress bundled themes");
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|bytes| match String::from_utf8(bytes) {
            Ok(text) => Some(text),
            Err(e) => {
                tracing::warn!("bundled theme is not UTF-8: {e}");
                None
            }
        })
        .collect()
}

/// Decompress Irori's bundled font files on demand (for startup registration
/// and off-window rendering such as shareable cards).
pub fn bundled_fonts() -> Vec<Vec<u8>> {
    match unpack_zstd_bundle(BUNDLED_FONTS_ZST) {
        Some(fonts) => fonts,
        None => {
            tracing::warn!("could not decompress bundled fonts");
            Vec::new()
        }
    }
}

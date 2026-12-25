// SPDX-License-Identifier: GPL-3.0-or-later
//! Synthetic builders for offline tests across `irori-tact` and downstream crates.

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::index::{ArchiveIndex, build_index};
use crate::key::Key;
use crate::{Error, Result};

/// Builds a BPSV table from `(name, type_spec)` column pairs, rows, and optional `seqn`.
pub fn bpsv_table(columns: &[(&str, &str)], rows: &[&[&str]], seqn: Option<u64>) -> String {
    let mut out = String::new();
    for (idx, (name, spec)) in columns.iter().enumerate() {
        if idx > 0 {
            out.push('|');
        }
        out.push_str(name);
        out.push('!');
        out.push_str(spec);
    }
    out.push('\n');
    if let Some(seq) = seqn {
        out.push_str(&format!("## seqn = {seq}\n"));
    }
    for row in rows {
        out.push_str(&row.join("|"));
        out.push('\n');
    }
    out
}

/// Builds a `BuildConfig` text buffer from `(key, value)` pairs.
pub fn build_config(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out = String::from("# Build Configuration\n\n");
    for (key, value) in entries {
        out.push_str(key);
        out.push_str(" = ");
        out.push_str(value);
        out.push('\n');
    }
    out.into_bytes()
}

/// Builds a `CdnConfig` text buffer from `(key, value)` pairs.
pub fn cdn_config(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out = String::from("# CDN Configuration\n\n");
    for (key, value) in entries {
        out.push_str(key);
        out.push_str(" = ");
        out.push_str(value);
        out.push('\n');
    }
    out.into_bytes()
}

/// Compresses `bytes` using zlib for a BLTE `Z` chunk.
pub fn blte_zlib(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(bytes)
        .and_then(|()| encoder.finish())
        .map_err(|error| Error::format("BLTE fixture", format!("zlib encode failed: {error}")))
}

/// Wraps `payload` with a leading BLTE chunk mode byte (`b'N'`, `b'Z'`, `b'F'`, `b'E'`).
pub fn blte_chunk(mode: u8, payload: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(payload.len() + 1);
    chunk.push(mode);
    chunk.extend_from_slice(payload);
    chunk
}

/// Builds a `0x0F` BLTE container from `(stored_chunk, declared_decoded_size)` pairs.
pub fn blte_container(chunks: &[(Vec<u8>, u32)]) -> Vec<u8> {
    let header_size = 12 + 24 * chunks.len() as u32;
    let mut out = b"BLTE".to_vec();
    out.extend_from_slice(&header_size.to_be_bytes());
    out.push(0x0F);
    let count_bytes = (chunks.len() as u32).to_be_bytes();
    out.extend_from_slice(&count_bytes[1..4]);
    for (chunk, decoded) in chunks {
        out.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
        out.extend_from_slice(&decoded.to_be_bytes());
        out.extend_from_slice(&Key::md5(chunk).0);
    }
    for (chunk, _) in chunks {
        out.extend_from_slice(chunk);
    }
    out
}

/// Encodes `plain` into a multi-chunk BLTE container alternating raw (`N`) and zlib (`Z`).
pub fn blte_encode(plain: &[u8]) -> Vec<u8> {
    if plain.is_empty() {
        return blte_container(&[(blte_chunk(b'N', b""), 0)]);
    }
    let third = plain.len().div_ceil(3).max(1);
    let chunks: Vec<(Vec<u8>, u32)> = plain
        .chunks(third)
        .enumerate()
        .map(|(index, part)| {
            let stored = if index % 2 == 0 {
                blte_chunk(b'N', part)
            } else {
                match blte_zlib(part) {
                    Ok(compressed) => blte_chunk(b'Z', &compressed),
                    Err(_) => blte_chunk(b'N', part),
                }
            };
            (stored, part.len() as u32)
        })
        .collect();
    blte_container(&chunks)
}

/// Builds an `EncodingTable` (`EN` v1) with 1 KiB pages from `(ckey, decoded_size, ekeys)`.
pub fn encoding_table(entries: &[(Key, u64, Vec<Key>)]) -> Vec<u8> {
    const PAGE: usize = 1024;
    let mut sorted = entries.to_vec();
    sorted.sort_by_key(|(key, _, _)| *key);

    let mut pages: Vec<(Key, Vec<u8>)> = Vec::new();
    for (ckey, size, ekeys) in &sorted {
        let mut entry = vec![ekeys.len() as u8];
        let size_bytes = size.to_be_bytes();
        entry.extend_from_slice(&size_bytes[3..8]);
        entry.extend_from_slice(&ckey.0);
        for ekey in ekeys {
            entry.extend_from_slice(&ekey.0);
        }
        match pages.last_mut() {
            Some((_, page)) if page.len() + entry.len() <= PAGE => page.extend(entry),
            _ => pages.push((*ckey, entry)),
        }
    }

    let espec = b"z\0n\0";
    let mut out = b"EN".to_vec();
    out.extend_from_slice(&[1, 16, 16]);
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(pages.len() as u32).to_be_bytes());
    out.extend_from_slice(&1u32.to_be_bytes());
    out.push(0);
    out.extend_from_slice(&(espec.len() as u32).to_be_bytes());
    out.extend_from_slice(espec);
    for (_, page) in &mut pages {
        page.resize(PAGE, 0);
    }
    for (first, page) in &pages {
        out.extend_from_slice(&first.0);
        out.extend_from_slice(&Key::md5(page).0);
    }
    for (_, page) in &pages {
        out.extend_from_slice(page);
    }
    out.extend_from_slice(&[0u8; 32]);
    out.extend_from_slice(&[0u8; PAGE]);
    out
}

/// Builds an `InstallManifest` (`IN` v1) from `(name, kind, indices)` tags and `(path, ckey, size)` entries.
pub fn install_manifest(tags: &[(&str, u16, &[usize])], entries: &[(&str, Key, u32)]) -> Vec<u8> {
    let mask_len = entries.len().div_ceil(8);
    let mut out = b"IN\x01\x10".to_vec();
    out.extend_from_slice(&(tags.len() as u16).to_be_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (name, kind, members) in tags {
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(&kind.to_be_bytes());
        let mut bits = vec![0u8; mask_len];
        for &index in *members {
            if let Some(byte) = bits.get_mut(index / 8) {
                *byte |= 0x80 >> (index % 8);
            }
        }
        out.extend(bits);
    }
    for (path, key, size) in entries {
        out.extend_from_slice(path.as_bytes());
        out.push(0);
        out.extend_from_slice(&key.0);
        out.extend_from_slice(&size.to_be_bytes());
    }
    out
}

/// Builds a `DownloadManifest` (`DL` v1..=v3) from `(ekey, size, priority)` entries and tags.
pub fn download_manifest(
    version: u8,
    entries: &[(Key, u64, i8)],
    tags: &[(&str, u16, &[usize])],
) -> Vec<u8> {
    let mut out = vec![b'D', b'L', version, 16, u8::from(version == 1)];
    out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    out.extend_from_slice(&(tags.len() as u16).to_be_bytes());
    if version >= 2 {
        out.push(1);
    }
    if version >= 3 {
        out.extend_from_slice(&[0xff, 0, 0, 0]);
    }
    for (key, size, priority) in entries {
        out.extend_from_slice(&key.0);
        let size_bytes = size.to_be_bytes();
        out.extend_from_slice(&size_bytes[3..8]);
        out.push(*priority as u8);
        out.extend_from_slice(if version == 1 { &[1, 2, 3, 4] } else { &[0] });
    }
    let mask_len = entries.len().div_ceil(8);
    for (name, kind, members) in tags {
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(&kind.to_be_bytes());
        let mut bits = vec![0u8; mask_len];
        for &index in *members {
            if let Some(byte) = bits.get_mut(index / 8) {
                *byte |= 0x80 >> (index % 8);
            }
        }
        out.extend(bits);
    }
    out
}

/// Builds an [`ArchiveIndex`] for a single CDN archive from `(ekey, size, offset)` tuples.
pub fn archive_index(objects: &[(Key, u32, u32)]) -> ArchiveIndex {
    let mut sorted = objects.to_vec();
    sorted.sort_unstable();
    build_index(
        sorted
            .into_iter()
            .map(|(key, size, offset)| (key, size, offset.to_be_bytes())),
    )
}

/// Builds a loose-file [`ArchiveIndex`] (zero-width offset) from `(ekey, size)` tuples.
pub fn loose_index(objects: &[(Key, u32)]) -> ArchiveIndex {
    let mut sorted = objects.to_vec();
    sorted.sort_unstable();
    build_index(sorted.into_iter().map(|(key, size)| (key, size, [])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bpsv::Table;
    use crate::config::{BuildConfig, CdnConfig};

    #[test]
    fn builds_valid_bpsv_and_configs() {
        let bpsv = bpsv_table(
            &[("Region", "STRING:0"), ("BuildId", "DEC:4")],
            &[&["us", "42"]],
            Some(99),
        );
        let table = Table::parse(&bpsv).unwrap();
        assert_eq!(table.seqn(), Some(99));
        assert_eq!(table.rows().next().unwrap().get("Region"), Some("us"));

        let key = Key::md5(b"root").to_hex();
        let build = BuildConfig::parse(&build_config(&[("root", &key)])).unwrap();
        assert_eq!(build.root().unwrap().to_hex(), key);

        let cdn = CdnConfig::parse(&cdn_config(&[("archives", &key)])).unwrap();
        assert_eq!(cdn.archives().unwrap().len(), 1);
    }
}

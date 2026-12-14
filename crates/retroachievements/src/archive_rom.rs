//! Streaming `.zip` and `.7z` inner ROM hashing for RetroAchievements
//! cartridge methods without extracting archive entries to disk.
//!
//! Every entry read is strictly bounded by [`MAX_CART`] (64 MiB) on both the
//! declared uncompressed size and the actual decompressed byte count so
//! zip-bombs or oversized archives fail cleanly without exhausting memory.

use std::fs::File;
use std::io::{BufReader, Cursor, Read};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use md5::{Digest as _, Md5};

use crate::disc::extension;
use crate::hash::{MAX_CART, Method, hash_dsi_reader, hash_nds_reader};

/// Cap on entries inspected in a single archive to keep scans bounded.
const MAX_ARCHIVE_ENTRIES: usize = 4096;
/// Streaming read buffer size (multiple of 4 for N64 word swapping).
const CHUNK_SIZE: usize = 64 * 1024;

/// Whether `ext` (already lower-cased) is a supported cartridge archive container.
pub(crate) fn is_archive_ext(ext: &str) -> bool {
    matches!(ext, "zip" | "7z")
}

/// Whether `method` hashes a cartridge ROM that may live inside a `.zip` or `.7z`.
pub(crate) fn supports_archive(method: Method) -> bool {
    matches!(
        method,
        Method::Whole
            | Method::Nes
            | Method::Snes
            | Method::N64
            | Method::Lynx
            | Method::Atari7800
            | Method::PcEngine
            | Method::NintendoDs
            | Method::Dsi
    )
}

/// Hash the cartridge ROM inside a `.zip` or `.7z` archive without extracting
/// anything to disk.
pub(crate) fn hash_archive(method: Method, path: &Path) -> Result<Vec<u8>> {
    if !supports_archive(method) {
        bail!("archive ROM hashing is only supported for cartridge systems");
    }
    match extension(path).as_str() {
        "zip" => hash_zip(method, path),
        "7z" => hash_7z(method, path),
        other => bail!("unsupported archive extension .{other}"),
    }
}

#[derive(Debug, Clone)]
struct Candidate {
    index: usize,
    name: String,
    size: u64,
}

fn is_ignored_entry(name: &str) -> bool {
    if name.is_empty() || name.ends_with('/') || name.ends_with('\\') {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("__macosx/") || lower.contains("/__macosx/") {
        return true;
    }
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    if base.is_empty() || base.starts_with('.') {
        return true;
    }
    matches!(
        entry_ext(base).as_deref(),
        Some(
            "txt"
                | "nfo"
                | "md"
                | "diz"
                | "xml"
                | "json"
                | "jpg"
                | "jpeg"
                | "png"
                | "webp"
                | "gif"
                | "pdf"
                | "url"
                | "htm"
                | "html"
                | "sav"
                | "srm"
                | "cht"
                | "ips"
                | "bps"
                | "ups"
                | "cue"
                | "m3u"
        )
    )
}

fn entry_ext(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
}

fn preferred_extensions(method: Method) -> &'static [&'static str] {
    match method {
        Method::Nes => &["nes", "fds", "unf", "unif"],
        Method::Snes => &["sfc", "smc", "fig", "swc", "bs"],
        Method::N64 => &["z64", "v64", "n64"],
        Method::Lynx => &["lnx", "lyx"],
        Method::Atari7800 => &["a78"],
        Method::PcEngine => &["pce", "sgx"],
        Method::NintendoDs => &["nds", "dsi"],
        Method::Dsi => &["dsi", "nds"],
        Method::Whole => &[
            "gb", "gbc", "gba", "md", "gen", "smd", "bin", "sms", "gg", "32x", "sg", "ngp", "ngc",
            "ws", "wsc", "vb", "vboy", "a26", "a52", "j64", "jag", "rom", "mx1", "mx2", "col",
            "int", "vec", "min", "o2", "dsk", "tap", "tzx", "z80", "sna", "prg", "crt", "d64",
            "t64",
        ],
        _ => &[],
    }
}

fn select_entry(method: Method, candidates: &[Candidate]) -> Result<&Candidate> {
    let preferred = preferred_extensions(method);
    let mut best: Option<(bool, &Candidate)> = None;
    for cand in candidates {
        if is_ignored_entry(&cand.name) {
            continue;
        }
        let matches_ext = entry_ext(&cand.name)
            .as_deref()
            .is_some_and(|e| preferred.contains(&e));
        let replace = match best {
            None => true,
            Some((best_match, best_cand)) => match (matches_ext, best_match) {
                (true, false) => true,
                (false, true) => false,
                _ => cand.size > best_cand.size,
            },
        };
        if replace {
            best = Some((matches_ext, cand));
        }
    }
    let (_, chosen) = best.context("the archive contains no ROM file")?;
    if chosen.size > MAX_CART {
        bail!(
            "{} inside archive is too large for a cartridge",
            chosen.name
        );
    }
    Ok(chosen)
}

fn hash_zip(method: Method, path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).with_context(|| format!("could not open {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file))
        .with_context(|| format!("could not read zip archive {}", path.display()))?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        bail!("{} has too many archive entries", path.display());
    }
    let mut candidates = Vec::new();
    for i in 0..zip.len() {
        let entry = zip
            .by_index(i)
            .with_context(|| format!("reading zip entry {i}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .with_context(|| format!("reading zip entry {i} name"))?
            .into_owned();
        candidates.push(Candidate {
            index: i,
            name,
            size: entry.size(),
        });
    }
    let chosen = select_entry(method, &candidates)?;
    let chosen_idx = chosen.index;
    let mut entry = zip
        .by_index(chosen_idx)
        .with_context(|| format!("opening zip entry {}", chosen.name))?;
    hash_stream(method, &mut entry)
}

fn hash_7z(method: Method, path: &Path) -> Result<Vec<u8>> {
    let mut reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
        .map_err(|e| anyhow::anyhow!("could not read 7z archive {}: {e}", path.display()))?;
    let files = &reader.archive().files;
    if files.len() > MAX_ARCHIVE_ENTRIES {
        bail!("{} has too many archive entries", path.display());
    }
    let mut candidates = Vec::new();
    for (idx, entry) in files.iter().enumerate() {
        if entry.is_directory() {
            continue;
        }
        candidates.push(Candidate {
            index: idx,
            name: entry.name().to_string(),
            size: entry.size(),
        });
    }
    let chosen = select_entry(method, &candidates)?;
    let target_name = chosen.name.clone();
    let target_size = chosen.size;

    let mut hashed: Option<Result<Vec<u8>>> = None;
    let mut skipped_bytes = 0u64;
    let iter_res = reader.for_each_entries(|entry, data| {
        if entry.is_directory() {
            return Ok(true);
        }
        if entry.name() == target_name && entry.size() == target_size {
            hashed = Some(hash_stream(method, data));
            return Ok(false);
        }
        // Solid 7z blocks require advancing past earlier entries in the block.
        let budget = MAX_CART.saturating_sub(skipped_bytes);
        let drained = std::io::copy(
            &mut data.take(budget.saturating_add(1)),
            &mut std::io::sink(),
        )?;
        skipped_bytes = skipped_bytes.saturating_add(drained);
        if skipped_bytes > MAX_CART {
            hashed = Some(Err(anyhow::anyhow!(
                "7z archive exceeds maximum cartridge scan size ({MAX_CART} bytes)"
            )));
            return Ok(false);
        }
        Ok(true)
    });
    if let Some(res) = hashed {
        return res;
    }
    iter_res.map_err(|e| anyhow::anyhow!("reading 7z entry failed: {e}"))?;
    bail!("could not locate selected ROM entry in {}", path.display())
}

fn hash_stream(method: Method, reader: &mut dyn Read) -> Result<Vec<u8>> {
    match method {
        Method::Whole => stream_skip_fixed(reader, 0),
        Method::Nes => stream_with_prefix_check(reader, 16, |head| {
            head.get(..4) == Some(b"NES\x1a".as_slice())
                || head.get(..4) == Some(b"FDS\x1a".as_slice())
        }),
        Method::Lynx => stream_with_prefix_check(reader, 64, |head| {
            head.get(..5) == Some(b"LYNX\0".as_slice())
        }),
        Method::Atari7800 => stream_with_prefix_check(reader, 128, |head| {
            head.get(1..10) == Some(b"ATARI7800".as_slice())
        }),
        Method::Snes => stream_copier_header(reader, 8192, 512),
        Method::PcEngine => stream_copier_header(reader, 1024, 512),
        Method::N64 => stream_n64(reader),
        Method::NintendoDs => {
            let data = read_bounded(reader, MAX_CART)?;
            hash_nds_reader(&mut Cursor::new(data))
        }
        Method::Dsi => {
            let data = read_bounded(reader, MAX_CART)?;
            hash_dsi_reader(&mut Cursor::new(data))
        }
        _ => bail!("archive ROM hashing is not supported for {method:?}"),
    }
}

fn read_bounded(reader: &mut dyn Read, max: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max {
            bail!("archive ROM exceeds maximum cartridge size ({MAX_CART} bytes)");
        }
        if let Some(chunk) = buf.get(..n) {
            out.extend_from_slice(chunk);
        }
    }
    Ok(out)
}

fn stream_skip_fixed(reader: &mut dyn Read, skip: u64) -> Result<Vec<u8>> {
    let mut h = Md5::new();
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut total = 0u64;
    let mut skipped = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_CART {
            bail!("archive ROM exceeds maximum cartridge size ({MAX_CART} bytes)");
        }
        let Some(slice) = buf.get(..n) else {
            break;
        };
        if skipped < skip {
            let need = (skip - skipped) as usize;
            if n <= need {
                skipped += n as u64;
                continue;
            }
            skipped = skip;
            if let Some(rest) = slice.get(need..) {
                h.update(rest);
            }
        } else {
            h.update(slice);
        }
    }
    Ok(h.finalize().to_vec())
}

fn stream_with_prefix_check(
    reader: &mut dyn Read,
    header_len: usize,
    has_header: impl FnOnce(&[u8]) -> bool,
) -> Result<Vec<u8>> {
    let mut head = vec![0u8; header_len];
    let mut filled = 0usize;
    while filled < header_len {
        let Some(dst) = head.get_mut(filled..) else {
            break;
        };
        let n = reader.read(dst)?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    head.truncate(filled);
    let mut h = Md5::new();
    if !(filled == header_len && has_header(&head)) {
        h.update(&head);
    }
    let mut total = filled as u64;
    let mut buf = vec![0u8; CHUNK_SIZE];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_CART {
            bail!("archive ROM exceeds maximum cartridge size ({MAX_CART} bytes)");
        }
        if let Some(chunk) = buf.get(..n) {
            h.update(chunk);
        }
    }
    Ok(h.finalize().to_vec())
}

/// Stream a ROM whose optional copier header is detected from `total_size % modulus == header_len`.
/// Hashing both with and without the leading `header_len` bytes avoids buffering the full ROM.
fn stream_copier_header(reader: &mut dyn Read, modulus: u64, header_len: usize) -> Result<Vec<u8>> {
    let mut with_head = Md5::new();
    let mut without_head = Md5::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; CHUNK_SIZE];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let prev = total;
        total = total.saturating_add(n as u64);
        if total > MAX_CART {
            bail!("archive ROM exceeds maximum cartridge size ({MAX_CART} bytes)");
        }
        let Some(chunk) = buf.get(..n) else {
            break;
        };
        with_head.update(chunk);
        let skip_u64 = header_len as u64;
        if total > skip_u64 {
            let start = skip_u64.saturating_sub(prev) as usize;
            if let Some(rest) = chunk.get(start..) {
                without_head.update(rest);
            }
        }
    }
    let digest = if total % modulus == header_len as u64 {
        without_head.finalize()
    } else {
        with_head.finalize()
    };
    Ok(digest.to_vec())
}

fn stream_n64(reader: &mut dyn Read) -> Result<Vec<u8>> {
    #[derive(Clone, Copy)]
    enum Order {
        Unknown,
        BigEndian,
        ByteSwapped16,
        LittleEndian32,
    }
    let mut order = Order::Unknown;
    let mut h = Md5::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut carry = [0u8; 4];
    let mut carry_len = 0usize;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_CART {
            bail!("archive ROM exceeds maximum cartridge size ({MAX_CART} bytes)");
        }
        let Some(chunk) = buf.get(..n) else {
            break;
        };
        let mut combined = Vec::with_capacity(carry_len + n);
        if let Some(prev) = carry.get(..carry_len) {
            combined.extend_from_slice(prev);
        }
        combined.extend_from_slice(chunk);

        if matches!(order, Order::Unknown)
            && let Some(&first) = combined.first()
        {
            order = match first {
                0x37 => Order::ByteSwapped16,
                0x40 => Order::LittleEndian32,
                _ => Order::BigEndian,
            };
        }

        let aligned = (combined.len() / 4) * 4;
        carry_len = combined.len() - aligned;
        if let (Some(tail), Some(dst)) = (combined.get(aligned..), carry.get_mut(..carry_len)) {
            dst.copy_from_slice(tail);
        }
        combined.truncate(aligned);
        match order {
            Order::ByteSwapped16 => combined
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .for_each(|w| w.swap(0, 1)),
            Order::LittleEndian32 => combined
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|w| w.reverse()),
            Order::Unknown | Order::BigEndian => {}
        }
        h.update(&combined);
    }

    if carry_len > 0
        && let Some(tail) = carry.get_mut(..carry_len)
    {
        if matches!(order, Order::ByteSwapped16) && carry_len >= 2 {
            tail.swap(0, 1);
        }
        h.update(&*tail);
    }

    Ok(h.finalize().to_vec())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use crate::hash::{Method, hash_file};

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        crc.sum()
    }

    fn write_7z_u64(out: &mut Vec<u8>, v: u64) {
        if v < 0x80 {
            out.push(v as u8);
        } else if v < 0x4000 {
            out.push(0x80 | ((v >> 8) as u8));
            out.push((v & 0xFF) as u8);
        } else {
            out.push(0xFF);
            out.extend_from_slice(&v.to_le_bytes());
        }
    }

    /// Minimal valid 7z archive builder using the uncompressed Copy coder (`0x00`).
    fn make_7z(path: &Path, files: &[(&str, &[u8])]) {
        let mut pack_data = Vec::new();
        for (_, data) in files {
            pack_data.extend_from_slice(data);
        }
        let total_size = pack_data.len() as u64;

        let mut hdr = Vec::new();
        hdr.push(0x01); // kHeader
        hdr.push(0x04); // kMainStreamsInfo

        // kPackInfo
        hdr.push(0x06);
        write_7z_u64(&mut hdr, 0); // pack_pos
        write_7z_u64(&mut hdr, 1); // num_pack_streams
        hdr.push(0x09); // kSize
        write_7z_u64(&mut hdr, total_size);
        hdr.push(0x00); // kEnd

        // kUnpackInfo
        hdr.push(0x07);
        hdr.push(0x0B); // kFolder
        write_7z_u64(&mut hdr, 1); // num_folders
        hdr.push(0x00); // external = 0
        write_7z_u64(&mut hdr, 1); // num_coders
        hdr.push(0x01); // codec id size = 1, simple coder
        hdr.push(0x00); // Copy codec id = [0x00]
        hdr.push(0x0C); // kCodersUnpackSize
        write_7z_u64(&mut hdr, total_size);
        hdr.push(0x00); // kEnd

        // kSubStreamsInfo
        hdr.push(0x08);
        hdr.push(0x0D); // kNumUnpackStream
        write_7z_u64(&mut hdr, files.len() as u64);
        if files.len() > 1 {
            hdr.push(0x09); // kSize (all but last stream)
            for (_, data) in &files[..files.len() - 1] {
                write_7z_u64(&mut hdr, data.len() as u64);
            }
        }
        hdr.push(0x0A); // kCRC
        hdr.push(0x01); // all defined
        for (_, data) in files {
            hdr.extend_from_slice(&crc32(data).to_le_bytes());
        }
        hdr.push(0x00); // kEnd (SubStreamsInfo)
        hdr.push(0x00); // kEnd (MainStreamsInfo)

        // kFilesInfo
        hdr.push(0x05);
        write_7z_u64(&mut hdr, files.len() as u64);
        hdr.push(0x11); // kName
        let mut names = vec![0x00u8]; // external = 0
        for (name, _) in files {
            for unit in name.encode_utf16() {
                names.extend_from_slice(&unit.to_le_bytes());
            }
            names.extend_from_slice(&0u16.to_le_bytes());
        }
        write_7z_u64(&mut hdr, names.len() as u64);
        hdr.extend_from_slice(&names);
        hdr.push(0x00); // kEnd (FilesInfo)
        hdr.push(0x00); // kEnd (Header)

        let mut start_hdr = Vec::with_capacity(20);
        start_hdr.extend_from_slice(&total_size.to_le_bytes());
        start_hdr.extend_from_slice(&(hdr.len() as u64).to_le_bytes());
        start_hdr.extend_from_slice(&crc32(&hdr).to_le_bytes());

        let mut archive = Vec::with_capacity(32 + pack_data.len() + hdr.len());
        archive.extend_from_slice(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C, 0x00, 0x04]);
        archive.extend_from_slice(&crc32(&start_hdr).to_le_bytes());
        archive.extend_from_slice(&start_hdr);
        archive.extend_from_slice(&pack_data);
        archive.extend_from_slice(&hdr);
        std::fs::write(path, archive).unwrap();
    }

    use super::*;

    #[test]
    fn hashes_zip_and_7z_cartridge_roms_matching_uncompressed() {
        let dir = tempfile::tempdir().unwrap();

        // NES with iNES header + readme file ignored inside zip.
        let mut nes = b"NES\x1a".to_vec();
        nes.resize(16, 0);
        nes.extend(vec![0xABu8; 4096]);
        let nes_raw = dir.path().join("mario.nes");
        std::fs::write(&nes_raw, &nes).unwrap();
        let nes_zip = dir.path().join("mario.zip");
        make_zip(
            &nes_zip,
            &[
                ("README.txt", b"large readme text ignored"),
                ("__MACOSX/._mario.nes", b"junk"),
                ("mario.nes", &nes),
            ],
        );
        let nes_7z = dir.path().join("mario.7z");
        make_7z(
            &nes_7z,
            &[("info.nfo", b"ignored metadata"), ("mario.nes", &nes)],
        );
        let want_nes = hash_file(Method::Nes, &nes_raw).unwrap();
        assert_eq!(hash_file(Method::Nes, &nes_zip).unwrap(), want_nes);
        assert_eq!(hash_file(Method::Nes, &nes_7z).unwrap(), want_nes);

        // SNES with 512-byte copier header.
        let mut snes = vec![0x11u8; 512];
        snes.extend(vec![0x22u8; 8192]);
        let snes_raw = dir.path().join("zelda.smc");
        std::fs::write(&snes_raw, &snes).unwrap();
        let snes_zip = dir.path().join("zelda.zip");
        make_zip(&snes_zip, &[("zelda.smc", &snes)]);
        assert_eq!(
            hash_file(Method::Snes, &snes_zip).unwrap(),
            hash_file(Method::Snes, &snes_raw).unwrap()
        );

        // N64 byte-swapped .v64 inside .zip and .n64 inside .7z match big-endian .z64.
        let z64: Vec<u8> = [0x80, 0x37, 0x12, 0x40, 1, 2, 3, 4].repeat(512);
        let v64: Vec<u8> = z64.chunks(2).flat_map(|w| [w[1], w[0]]).collect();
        let n64: Vec<u8> = z64
            .chunks(4)
            .flat_map(|w| [w[3], w[2], w[1], w[0]])
            .collect();
        let z64_raw = dir.path().join("oot.z64");
        std::fs::write(&z64_raw, &z64).unwrap();
        let want_n64 = hash_file(Method::N64, &z64_raw).unwrap();
        let v64_zip = dir.path().join("oot.zip");
        make_zip(&v64_zip, &[("oot.v64", &v64)]);
        let n64_7z = dir.path().join("oot.7z");
        make_7z(&n64_7z, &[("oot.n64", &n64)]);
        assert_eq!(hash_file(Method::N64, &v64_zip).unwrap(), want_n64);
        assert_eq!(hash_file(Method::N64, &n64_7z).unwrap(), want_n64);
    }

    #[test]
    fn hashes_nds_inside_zip_and_rejects_empty_archives() {
        let dir = tempfile::tempdir().unwrap();
        let mut rom = vec![0u8; 0x4000];
        let put = |rom: &mut Vec<u8>, at: usize, v: u32| {
            rom[at..at + 4].copy_from_slice(&v.to_le_bytes())
        };
        put(&mut rom, 0x20, 0x1000);
        put(&mut rom, 0x2c, 0x100);
        put(&mut rom, 0x30, 0x2000);
        put(&mut rom, 0x3c, 0x80);
        put(&mut rom, 0x68, 0x3000);
        rom[0x1000..0x1100].fill(9);
        rom[0x2000..0x2080].fill(8);
        rom[0x3000..0x3A00].fill(5);
        let nds_raw = dir.path().join("game.nds");
        std::fs::write(&nds_raw, &rom).unwrap();
        let nds_zip = dir.path().join("game.zip");
        make_zip(&nds_zip, &[("game.nds", &rom)]);
        assert_eq!(
            hash_file(Method::NintendoDs, &nds_zip).unwrap(),
            hash_file(Method::NintendoDs, &nds_raw).unwrap()
        );

        let empty_zip = dir.path().join("readme_only.zip");
        make_zip(&empty_zip, &[("README.txt", b"no rom here")]);
        assert!(hash_file(Method::Whole, &empty_zip).is_err());
    }
}

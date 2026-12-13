//! Pure-Rust rcheevos-compatible Nintendo 3DS NCCH hasher (`Method::Nintendo3ds`,
//! console `id = 62`).
//!
//! Supports decrypted `.3ds`/`.cci` (NCSD container), `.cxi`/`.app` (standalone
//! NCCH partition), and `.cia` (CTR Importable Archive). Encrypted retail dumps
//! fail cleanly with a descriptive error rather than silently producing a wrong
//! hash.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use md5::{Digest as _, Md5};

const MEDIA_UNIT_BASE: u64 = 0x200;
const NCCH_HEADER_LEN: usize = 0x200;
const EXEFS_HEADER_LEN: usize = 0x200;
const MAX_EXHEADER_BYTES: u64 = 0x800;
const MAX_3DS_CODE_BYTES: u64 = 64 * 1024 * 1024;
const CIA_HEADER_SIZE: u32 = 0x2020;

/// Compute the RetroAchievements MD5 digest for a decrypted Nintendo 3DS image.
pub(crate) fn hash_3ds(path: &Path) -> Result<Vec<u8>> {
    let mut file =
        File::open(path).with_context(|| format!("could not open {}", path.display()))?;
    let file_len = file
        .metadata()
        .with_context(|| format!("could not inspect {}", path.display()))?
        .len();
    let ncch_offset = locate_primary_ncch(&mut file, file_len)?;
    hash_ncch(&mut file, file_len, ncch_offset)
}

fn locate_primary_ncch(file: &mut File, file_len: u64) -> Result<u64> {
    if file_len < NCCH_HEADER_LEN as u64 {
        bail!("file is too short to be a Nintendo 3DS image");
    }
    let mut hdr = [0u8; NCCH_HEADER_LEN];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut hdr)?;

    if hdr.get(0x100..0x104) == Some(b"NCSD".as_slice()) {
        let part0_units = le32(&hdr, 0x120)?;
        let part0_size = le32(&hdr, 0x124)?;
        if part0_size == 0 {
            bail!("NCSD container has no executable partition 0");
        }
        let offset = u64::from(part0_units)
            .checked_mul(MEDIA_UNIT_BASE)
            .context("NCSD partition 0 offset overflow")?;
        if offset.saturating_add(NCCH_HEADER_LEN as u64) > file_len {
            bail!("NCSD partition 0 lies past end of file");
        }
        return Ok(offset);
    }

    if hdr.get(0x100..0x104) == Some(b"NCCH".as_slice()) {
        return Ok(0);
    }

    // Check for CIA container (header size 0x2020 at offset 0).
    let header_size = le32(&hdr, 0)?;
    if header_size == CIA_HEADER_SIZE {
        let cert_size = le32(&hdr, 0x08)?;
        let ticket_size = le32(&hdr, 0x0C)?;
        let tmd_size = le32(&hdr, 0x10)?;
        let content_offset = align64(u64::from(header_size))
            .saturating_add(align64(u64::from(cert_size)))
            .saturating_add(align64(u64::from(ticket_size)))
            .saturating_add(align64(u64::from(tmd_size)));
        if content_offset.saturating_add(NCCH_HEADER_LEN as u64) <= file_len {
            let mut probe = [0u8; 4];
            file.seek(SeekFrom::Start(content_offset.saturating_add(0x100)))?;
            file.read_exact(&mut probe)?;
            if &probe == b"NCCH" {
                return Ok(content_offset);
            }
        }
        bail!("CIA archive contains no readable decrypted NCCH partition");
    }

    bail!("unrecognized Nintendo 3DS container (expected NCSD, NCCH, or CIA)")
}

fn hash_ncch(file: &mut File, file_len: u64, ncch_offset: u64) -> Result<Vec<u8>> {
    if ncch_offset.saturating_add(NCCH_HEADER_LEN as u64) > file_len {
        bail!("NCCH header truncated");
    }
    let mut ncch = [0u8; NCCH_HEADER_LEN];
    file.seek(SeekFrom::Start(ncch_offset))?;
    file.read_exact(&mut ncch)?;
    if ncch.get(0x100..0x104) != Some(b"NCCH".as_slice()) {
        bail!("invalid NCCH magic");
    }

    // Flags[7] bit 2 (0x04) marks NoCrypto (decrypted).
    let flags7 = ncch[0x18F];
    if (flags7 & 0x04) == 0 {
        bail!("encrypted Nintendo 3DS ROMs cannot be hashed without console keys");
    }
    let unit_shift = ncch[0x18E];
    if unit_shift > 16 {
        bail!("NCCH media unit shift {unit_shift} out of range");
    }
    let media_unit = MEDIA_UNIT_BASE << unit_shift;

    let exheader_size = u64::from(le32(&ncch, 0x180)?);
    if exheader_size == 0 || exheader_size > MAX_EXHEADER_BYTES {
        bail!("invalid NCCH exheader size {exheader_size}");
    }
    let exheader_offset = ncch_offset.saturating_add(NCCH_HEADER_LEN as u64);
    if exheader_offset.saturating_add(exheader_size) > file_len {
        bail!("NCCH exheader truncated");
    }
    let mut exheader = vec![0u8; exheader_size as usize];
    file.seek(SeekFrom::Start(exheader_offset))?;
    file.read_exact(&mut exheader)?;

    let exefs_units = u64::from(le32(&ncch, 0x1A0)?);
    let exefs_size_units = u64::from(le32(&ncch, 0x1A4)?);
    if exefs_units == 0 || exefs_size_units == 0 {
        bail!("NCCH partition has no ExeFS");
    }
    let exefs_offset = ncch_offset
        .checked_add(
            exefs_units
                .checked_mul(media_unit)
                .context("ExeFS offset overflow")?,
        )
        .context("ExeFS absolute offset overflow")?;
    let exefs_bytes = exefs_size_units
        .checked_mul(media_unit)
        .context("ExeFS size overflow")?;
    if exefs_bytes < EXEFS_HEADER_LEN as u64 || exefs_offset.saturating_add(exefs_bytes) > file_len
    {
        bail!("NCCH ExeFS lies outside file bounds");
    }

    let mut exefs_hdr = [0u8; EXEFS_HEADER_LEN];
    file.seek(SeekFrom::Start(exefs_offset))?;
    file.read_exact(&mut exefs_hdr)?;

    let (code_rel, code_len) =
        find_exefs_entry(&exefs_hdr, ".code").context("NCCH ExeFS contains no .code executable")?;
    if code_len == 0 || code_len > MAX_3DS_CODE_BYTES {
        bail!("NCCH ExeFS .code size {code_len} out of bounds");
    }
    let code_abs = exefs_offset
        .saturating_add(EXEFS_HEADER_LEN as u64)
        .saturating_add(code_rel);
    if code_abs.saturating_add(code_len) > exefs_offset.saturating_add(exefs_bytes) {
        bail!("NCCH ExeFS .code lies outside ExeFS bounds");
    }

    let mut h = Md5::new();
    // Signed NCCH header body (excluding the 256-byte RSA signature).
    if let Some(body) = ncch.get(0x100..0x200) {
        h.update(body);
    }
    h.update(&exheader);

    file.seek(SeekFrom::Start(code_abs))?;
    let mut remaining = code_len;
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        let Some(dst) = buf.get_mut(..want) else {
            break;
        };
        file.read_exact(dst).context("reading 3DS .code section")?;
        h.update(&*dst);
        remaining -= want as u64;
    }

    Ok(h.finalize().to_vec())
}

fn find_exefs_entry(exefs_hdr: &[u8; EXEFS_HEADER_LEN], target: &str) -> Option<(u64, u64)> {
    for i in 0..10 {
        let base = i * 16;
        let name_bytes = exefs_hdr.get(base..base + 8)?;
        let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(8);
        let name = std::str::from_utf8(name_bytes.get(..end)?).ok()?;
        if name == target {
            let offset = u64::from(le32(exefs_hdr, base + 8).ok()?);
            let size = u64::from(le32(exefs_hdr, base + 12).ok()?);
            return Some((offset, size));
        }
    }
    None
}

fn align64(v: u64) -> u64 {
    (v.saturating_add(63)) & !63
}

fn le32(buf: &[u8], at: usize) -> Result<u32> {
    let slice = buf
        .get(at..at + 4)
        .with_context(|| format!("short 3DS header at offset {at}"))?;
    let bytes: [u8; 4] = slice.try_into().context("4-byte u32 slice")?;
    Ok(u32::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::{Method, hash_file};

    fn build_ncch(encrypted: bool) -> (Vec<u8>, String) {
        let mut ncch = vec![0u8; 0x1000];
        ncch[0x100..0x104].copy_from_slice(b"NCCH");
        ncch[0x108..0x110].copy_from_slice(&0x0004_0000_0003_0800u64.to_le_bytes());
        // Exheader size = 0x400
        ncch[0x180..0x184].copy_from_slice(&0x400u32.to_le_bytes());
        // Flags[6] = 0 (512-byte media unit), Flags[7] = 0x04 (NoCrypto)
        ncch[0x18E] = 0;
        ncch[0x18F] = if encrypted { 0x00 } else { 0x04 };
        // ExeFS at unit 4 (offset 0x800), size 4 units (0x800 bytes)
        ncch[0x1A0..0x1A4].copy_from_slice(&4u32.to_le_bytes());
        ncch[0x1A4..0x1A8].copy_from_slice(&4u32.to_le_bytes());

        // Exheader at 0x200..0x600
        ncch[0x200..0x600].fill(0x5A);

        // ExeFS header at 0x800..0xA00 with ".code" entry at rel offset 0, size 0x300
        ncch[0x800..0x805].copy_from_slice(b".code");
        ncch[0x808..0x80C].copy_from_slice(&0u32.to_le_bytes());
        ncch[0x80C..0x810].copy_from_slice(&0x300u32.to_le_bytes());
        // .code data at 0xA00..0xD00
        ncch[0xA00..0xD00].fill(0xC3);

        let mut expected = Md5::new();
        expected.update(&ncch[0x100..0x200]);
        expected.update(&ncch[0x200..0x600]);
        expected.update(&ncch[0xA00..0xD00]);
        let hex: String = expected
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        (ncch, hex)
    }

    #[test]
    fn hashes_cxi_ncsd_and_cia_identically() {
        let dir = tempfile::tempdir().unwrap();
        let (ncch, want) = build_ncch(false);

        // Standalone .cxi
        let cxi_path = dir.path().join("game.cxi");
        std::fs::write(&cxi_path, &ncch).unwrap();
        assert_eq!(hash_file(Method::Nintendo3ds, &cxi_path).unwrap(), want);

        // NCSD .3ds container with partition 0 at unit 0x20 (0x4000)
        let mut ncsd = vec![0u8; 0x4000];
        ncsd[0x100..0x104].copy_from_slice(b"NCSD");
        ncsd[0x120..0x124].copy_from_slice(&0x20u32.to_le_bytes());
        ncsd[0x124..0x128].copy_from_slice(&8u32.to_le_bytes());
        ncsd.extend_from_slice(&ncch);
        let ncsd_path = dir.path().join("game.3ds");
        std::fs::write(&ncsd_path, &ncsd).unwrap();
        assert_eq!(hash_file(Method::Nintendo3ds, &ncsd_path).unwrap(), want);

        // CIA container
        let mut cia = vec![0u8; align64(u64::from(CIA_HEADER_SIZE)) as usize];
        cia[0..4].copy_from_slice(&CIA_HEADER_SIZE.to_le_bytes());
        cia[0x08..0x0C].copy_from_slice(&64u32.to_le_bytes()); // cert
        cia[0x0C..0x10].copy_from_slice(&64u32.to_le_bytes()); // ticket
        cia[0x10..0x14].copy_from_slice(&64u32.to_le_bytes()); // tmd
        cia.extend_from_slice(&[0u8; 64 * 3]);
        cia.extend_from_slice(&ncch);
        let cia_path = dir.path().join("game.cia");
        std::fs::write(&cia_path, &cia).unwrap();
        assert_eq!(hash_file(Method::Nintendo3ds, &cia_path).unwrap(), want);
    }

    #[test]
    fn rejects_encrypted_3ds_images() {
        let dir = tempfile::tempdir().unwrap();
        let (enc, _) = build_ncch(true);
        let path = dir.path().join("encrypted.cxi");
        std::fs::write(&path, &enc).unwrap();
        assert!(hash_file(Method::Nintendo3ds, &path).is_err());
    }
}

//! Pure hex pattern parsing, aspect-ratio / resolution byte encoding, streaming
//! file scanning, and atomic byte patching.

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Refuse scanning or patching files larger than 512 MiB so huge `.pak` or
/// archive files are never accidentally rewritten.
pub const MAX_SCAN_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// Maximum number of match previews returned to the UI; `total_matches` still
/// reports the exact total count across the file.
pub const MAX_PREVIEW_MATCHES: usize = 64;

/// Number of surrounding context bytes captured before and after each match.
const CONTEXT_BYTES: usize = 8;

/// Chunk size for streaming scans (4 MiB).
const SCAN_CHUNK_BYTES: usize = 4 * 1024 * 1024;

/// Parsed hex byte pattern supporting `??` wildcards (`None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexPattern {
    pub bytes: Vec<Option<u8>>,
}

impl HexPattern {
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn has_concrete_byte(&self) -> bool {
        self.bytes.iter().any(Option::is_some)
    }

    pub fn format_canonical(&self) -> String {
        let mut out = String::with_capacity(self.bytes.len().saturating_mul(3));
        for (i, b) in self.bytes.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            match b {
                Some(v) => {
                    use std::fmt::Write as _;
                    let _ = write!(&mut out, "{v:02X}");
                }
                None => out.push_str("??"),
            }
        }
        out
    }

    fn matches_slice(&self, window: &[u8]) -> bool {
        if window.len() != self.bytes.len() {
            return false;
        }
        self.bytes
            .iter()
            .zip(window.iter())
            .all(|(pat, byte)| pat.is_none_or(|expected| expected == *byte))
    }
}

/// Format concrete bytes as uppercase space-separated hex (`39 8E E3 3F`).
pub fn format_hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(3));
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}

/// Parse common PCGamingWiki / Reddit / hex-editor byte formats:
/// - `39 8E E3 3F`
/// - `398EE33F`
/// - `0x39, 0x8E, 0xE3, 0x3F`
/// - `\x39\x8E\xE3\x3F`
/// - Wildcards `??` or `?` per byte (`74 ?? 8B 45`)
pub fn parse_hex_pattern(input: &str) -> Result<HexPattern> {
    let mut bytes = Vec::new();
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Hex pattern is empty");
    }

    // Tokenize on whitespace, commas, semicolons, and colons while also
    // handling `\xAA\xBB` or contiguous `AABBCC` sequences.
    for raw_token in trimmed.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':')) {
        if raw_token.is_empty() {
            continue;
        }
        let cleaned = raw_token.replace("\\x", "").replace("\\X", "");
        let token = cleaned
            .strip_prefix("0x")
            .or_else(|| cleaned.strip_prefix("0X"))
            .unwrap_or(&cleaned);
        if token.is_empty() {
            bail!("Invalid hex token '{raw_token}'");
        }
        if token == "?" || token == "??" {
            bytes.push(None);
            continue;
        }
        if !token.len().is_multiple_of(2) {
            bail!(
                "Hex token '{raw_token}' has an odd number of digits (each byte needs 2 hex digits)"
            );
        }
        let raw_bytes = token.as_bytes();
        let mut idx = 0;
        while idx + 1 < raw_bytes.len() {
            let hi = raw_bytes[idx];
            let lo = raw_bytes[idx + 1];
            if hi == b'?' && lo == b'?' {
                bytes.push(None);
            } else {
                let Some(hi_n) = hex_nibble(hi) else {
                    bail!("Invalid hex character '{}' in '{raw_token}'", hi as char);
                };
                let Some(lo_n) = hex_nibble(lo) else {
                    bail!("Invalid hex character '{}' in '{raw_token}'", lo as char);
                };
                bytes.push(Some((hi_n << 4) | lo_n));
            }
            idx += 2;
        }
    }

    if bytes.is_empty() {
        bail!("Hex pattern is empty");
    }
    Ok(HexPattern { bytes })
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parse a hexadecimal file offset (with or without `0x` prefix).
pub fn parse_offset(input: &str) -> Result<u64> {
    let cleaned = input.trim().replace(['_', ' '], "");
    let hex_str = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
        .unwrap_or(&cleaned);
    if hex_str.is_empty() {
        bail!("Offset is empty");
    }
    u64::from_str_radix(hex_str, 16)
        .with_context(|| format!("Invalid hexadecimal offset '{input}'"))
}

/// Base aspect ratio or fixed resolution encoding commonly found in game
/// executables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AspectBase {
    /// Standard 16:9 IEEE-754 `f32` (`39 8E E3 3F`).
    Ratio16x9Float,
    /// Alternate rounded 16:9 IEEE-754 `f32` (`38 8E E3 3F`).
    Ratio16x9AltFloat,
    /// Standard 4:3 IEEE-754 `f32` (`AB AA AA 3F`).
    Ratio4x3Float,
    /// Standard 16:9 IEEE-754 `f64` (`1C C7 71 1C C7 71 FC 3F`).
    Ratio16x9Double,
    /// Packed little-endian `u32` `1920x1080` (`80 07 00 00 38 04 00 00`).
    Fixed1080pU32,
    /// Packed little-endian `u32` `1280x720` (`00 05 00 00 D0 02 00 00`).
    Fixed720pU32,
}

impl AspectBase {
    pub const ALL: &'static [AspectBase] = &[
        AspectBase::Ratio16x9Float,
        AspectBase::Ratio16x9AltFloat,
        AspectBase::Ratio4x3Float,
        AspectBase::Ratio16x9Double,
        AspectBase::Fixed1080pU32,
        AspectBase::Fixed720pU32,
    ];

    /// Bytes to search for in the game executable.
    pub fn find_bytes(self) -> Vec<u8> {
        match self {
            AspectBase::Ratio16x9Float => (16.0_f32 / 9.0_f32).to_le_bytes().to_vec(),
            AspectBase::Ratio16x9AltFloat => vec![0x38, 0x8E, 0xE3, 0x3F],
            AspectBase::Ratio4x3Float => (4.0_f32 / 3.0_f32).to_le_bytes().to_vec(),
            AspectBase::Ratio16x9Double => (16.0_f64 / 9.0_f64).to_le_bytes().to_vec(),
            AspectBase::Fixed1080pU32 => {
                let mut v = 1920_u32.to_le_bytes().to_vec();
                v.extend_from_slice(&1080_u32.to_le_bytes());
                v
            }
            AspectBase::Fixed720pU32 => {
                let mut v = 1280_u32.to_le_bytes().to_vec();
                v.extend_from_slice(&720_u32.to_le_bytes());
                v
            }
        }
    }

    /// Replacement bytes for a target resolution `width x height`.
    pub fn replace_bytes(self, width: u32, height: u32) -> Result<Vec<u8>> {
        if width < 320 || height < 200 {
            bail!("Target resolution must be at least 320×200");
        }
        let out = match self {
            AspectBase::Ratio16x9Float
            | AspectBase::Ratio16x9AltFloat
            | AspectBase::Ratio4x3Float => ((width as f64 / height as f64) as f32)
                .to_le_bytes()
                .to_vec(),
            AspectBase::Ratio16x9Double => (width as f64 / height as f64).to_le_bytes().to_vec(),
            AspectBase::Fixed1080pU32 | AspectBase::Fixed720pU32 => {
                let mut v = width.to_le_bytes().to_vec();
                v.extend_from_slice(&height.to_le_bytes());
                v
            }
        };
        Ok(out)
    }

    pub fn find_hex(self) -> String {
        format_hex_bytes(&self.find_bytes())
    }

    pub fn replace_hex(self, width: u32, height: u32) -> Result<String> {
        Ok(format_hex_bytes(&self.replace_bytes(width, height)?))
    }
}

/// One matched byte region inside a binary with surrounding context for preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HexMatch {
    pub offset: u64,
    pub before: Vec<u8>,
    pub matched: Vec<u8>,
    pub after: Vec<u8>,
}

impl HexMatch {
    /// Printable ASCII preview of `before + matched + after`, replacing
    /// non-printable bytes with `.`.
    pub fn ascii_preview(&self) -> String {
        self.before
            .iter()
            .chain(self.matched.iter())
            .chain(self.after.iter())
            .map(|&b| {
                if (0x20..=0x7E).contains(&b) {
                    b as char
                } else {
                    '.'
                }
            })
            .collect()
    }
}

/// Result of scanning a binary for a `HexPattern`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HexScanResult {
    pub file_size: u64,
    pub total_matches: usize,
    pub matches: Vec<HexMatch>,
}

fn check_file_size(path: &Path) -> Result<u64> {
    let meta =
        fs::metadata(path).with_context(|| format!("Cannot access file '{}'", path.display()))?;
    if !meta.is_file() {
        bail!("'{}' is not a regular file", path.display());
    }
    let size = meta.len();
    if size > MAX_SCAN_FILE_BYTES {
        bail!(
            "File is {} MiB, exceeding the {} MiB hex-patcher safety limit",
            size / (1024 * 1024),
            MAX_SCAN_FILE_BYTES / (1024 * 1024)
        );
    }
    Ok(size)
}

/// Stream-scan `path` for all occurrences of `find`, returning exact match count
/// and up to `MAX_PREVIEW_MATCHES` detailed context entries.
pub fn scan_file(path: &Path, find: &HexPattern) -> Result<HexScanResult> {
    if find.is_empty() || !find.has_concrete_byte() {
        bail!("Find pattern must contain at least one non-wildcard byte");
    }
    let file_size = check_file_size(path)?;
    let pat_len = find.len();
    if file_size < pat_len as u64 {
        return Ok(HexScanResult {
            file_size,
            total_matches: 0,
            matches: Vec::new(),
        });
    }

    // First concrete byte gives a fast pre-filter on every chunk.
    let first_concrete = find
        .bytes
        .iter()
        .enumerate()
        .find_map(|(i, b)| b.map(|v| (i, v)));

    let file = File::open(path)
        .with_context(|| format!("Cannot open '{}' for reading", path.display()))?;
    let mut reader = BufReader::with_capacity(SCAN_CHUNK_BYTES, file);

    let overlap = pat_len.saturating_sub(1);
    let mut buf = Vec::with_capacity(SCAN_CHUNK_BYTES + overlap);
    let mut chunk = vec![0u8; SCAN_CHUNK_BYTES];
    let mut buf_start_offset: u64 = 0;
    let mut total_matches = 0usize;
    let mut preview_offsets: Vec<u64> = Vec::new();

    loop {
        let read_n = reader
            .read(&mut chunk)
            .with_context(|| format!("Failed reading '{}'", path.display()))?;
        if read_n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..read_n]);
        if buf.len() >= pat_len {
            let scan_end = buf.len() - pat_len;
            let mut pos = 0usize;
            while pos <= scan_end {
                if let Some((ci, cv)) = first_concrete
                    && buf.get(pos + ci).copied() != Some(cv)
                {
                    pos += 1;
                    continue;
                }
                if let Some(slice) = buf.get(pos..pos + pat_len)
                    && find.matches_slice(slice)
                {
                    let abs_offset = buf_start_offset + pos as u64;
                    total_matches += 1;
                    if preview_offsets.len() < MAX_PREVIEW_MATCHES {
                        preview_offsets.push(abs_offset);
                    }
                    // Advance by pat_len to avoid overlapping self-matches.
                    pos += pat_len;
                    continue;
                }
                pos += 1;
            }
            let keep_from = buf.len().saturating_sub(overlap);
            buf.drain(..keep_from);
            buf_start_offset += keep_from as u64;
        }
    }

    let mut matches = Vec::with_capacity(preview_offsets.len());
    for offset in preview_offsets {
        matches.push(preview_offset(path, offset, pat_len)?);
    }

    Ok(HexScanResult {
        file_size,
        total_matches,
        matches,
    })
}

/// Read the bytes at `offset` (length `len`) plus up to 8 bytes before and after.
pub fn preview_offset(path: &Path, offset: u64, len: usize) -> Result<HexMatch> {
    if len == 0 {
        bail!("Replacement length must be at least 1 byte");
    }
    let file_size = check_file_size(path)?;
    let end = offset
        .checked_add(len as u64)
        .ok_or_else(|| anyhow::anyhow!("Offset overflow"))?;
    if end > file_size {
        bail!("Offset 0x{offset:X} (+{len} bytes) is past the end of the file ({file_size} bytes)");
    }

    let before_start = offset.saturating_sub(CONTEXT_BYTES as u64);
    let before_len = (offset - before_start) as usize;
    let after_end = end.saturating_add(CONTEXT_BYTES as u64).min(file_size);
    let after_len = (after_end - end) as usize;
    let total_len = before_len + len + after_len;

    let mut file = File::open(path)
        .with_context(|| format!("Cannot open '{}' for preview", path.display()))?;
    file.seek(SeekFrom::Start(before_start))?;
    let mut buf = vec![0u8; total_len];
    file.read_exact(&mut buf)?;

    let before = buf.get(..before_len).unwrap_or_default().to_vec();
    let matched = buf
        .get(before_len..before_len + len)
        .unwrap_or_default()
        .to_vec();
    let after = buf.get(before_len + len..).unwrap_or_default().to_vec();

    Ok(HexMatch {
        offset,
        before,
        matched,
        after,
    })
}

/// Compute lowercase hex SHA-256 of a file using streaming I/O.
pub fn sha256_file(path: &Path) -> Result<String> {
    let file = File::open(path)
        .with_context(|| format!("Cannot open '{}' to compute SHA-256", path.display()))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Atomically copy `target` to a sibling temp file, apply all `(offset, replace)`
/// byte replacements (preserving original bytes where `replace[i]` is `None`),
/// preserve permissions, fsync, and rename into place. Returns the new SHA-256.
pub fn apply_to_file_atomic(target: &Path, edits: &[(u64, &[Option<u8>])]) -> Result<String> {
    let file_size = check_file_size(target)?;
    if edits.is_empty() {
        bail!("No offsets selected to patch");
    }

    let mut sorted: Vec<(u64, &[Option<u8>])> = edits.to_vec();
    irori_core::util::sort_by_key(&mut sorted, |(off, _)| *off);
    for window in sorted.windows(2) {
        let (off_a, bytes_a) = window[0];
        let (off_b, _) = window[1];
        if off_a.saturating_add(bytes_a.len() as u64) > off_b {
            bail!("Overlapping patch offsets at 0x{off_a:X} and 0x{off_b:X}");
        }
    }
    for (off, bytes) in &sorted {
        let end = off
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| anyhow::anyhow!("Patch offset overflow"))?;
        if end > file_size {
            bail!("Patch at 0x{off:X} extends beyond end of file");
        }
    }

    let parent = target
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Target file has no parent directory"))?;
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("binary");
    let tmp_path = parent.join(format!(
        ".{file_name}.irori-hex-{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));

    let src_perms = fs::metadata(target)?.permissions();
    let mut reader = BufReader::with_capacity(
        256 * 1024,
        File::open(target).with_context(|| format!("Cannot read '{}'", target.display()))?,
    );
    let tmp_file = File::create(&tmp_path)
        .with_context(|| format!("Cannot create temporary file '{}'", tmp_path.display()))?;
    let write_res = (|| -> Result<String> {
        let mut writer = BufWriter::with_capacity(256 * 1024, tmp_file);
        let mut hasher = Sha256::new();
        let mut cursor: u64 = 0;
        let mut edit_ix = 0usize;
        let mut chunk = vec![0u8; 256 * 1024];

        loop {
            let read_n = reader.read(&mut chunk)?;
            if read_n == 0 {
                break;
            }
            let chunk_start = cursor;
            let chunk_end = cursor + read_n as u64;
            let data = &mut chunk[..read_n];

            // Apply any edits that overlap `[chunk_start, chunk_end)`.
            while edit_ix < sorted.len() {
                let (e_off, e_bytes) = sorted[edit_ix];
                let e_end = e_off + e_bytes.len() as u64;
                if e_end <= chunk_start {
                    edit_ix += 1;
                    continue;
                }
                if e_off >= chunk_end {
                    break;
                }
                let ov_start = e_off.max(chunk_start);
                let ov_end = e_end.min(chunk_end);
                for pos in ov_start..ov_end {
                    let pat_i = (pos - e_off) as usize;
                    let buf_i = (pos - chunk_start) as usize;
                    if let Some(Some(new_byte)) = e_bytes.get(pat_i)
                        && let Some(slot) = data.get_mut(buf_i)
                    {
                        *slot = *new_byte;
                    }
                }
                if e_end <= chunk_end {
                    edit_ix += 1;
                } else {
                    break;
                }
            }

            hasher.update(&*data);
            writer.write_all(data)?;
            cursor = chunk_end;
        }
        writer.flush()?;
        writer.get_ref().sync_all()?;
        Ok(hex::encode(hasher.finalize()))
    })();

    let digest = match write_res {
        Ok(d) => d,
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }
    };

    if let Err(e) = fs::set_permissions(&tmp_path, src_perms) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    if let Err(e) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e).with_context(|| {
            format!("Could not replace '{}' with patched file", target.display())
        });
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_common_hex_formats_and_wildcards() {
        let a = parse_hex_pattern("39 8E E3 3F").unwrap();
        let b = parse_hex_pattern("398ee33f").unwrap();
        let c = parse_hex_pattern("0x39, 0x8E, 0xE3, 0x3F").unwrap();
        let d = parse_hex_pattern(r"\x39\x8E\xE3\x3F").unwrap();
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_eq!(a, d);
        assert_eq!(a.format_canonical(), "39 8E E3 3F");

        let wild = parse_hex_pattern("74 ?? 8B 45").unwrap();
        assert_eq!(wild.bytes, vec![Some(0x74), None, Some(0x8B), Some(0x45)]);
        assert_eq!(wild.format_canonical(), "74 ?? 8B 45");

        assert!(parse_hex_pattern("").is_err());
        assert!(parse_hex_pattern("39 8").is_err());
        assert!(parse_hex_pattern("ZZ").is_err());
    }

    #[test]
    fn encodes_aspect_ratio_and_resolution_presets() {
        assert_eq!(AspectBase::Ratio16x9Float.find_hex(), "39 8E E3 3F");
        assert_eq!(AspectBase::Ratio16x9AltFloat.find_hex(), "38 8E E3 3F");
        assert_eq!(AspectBase::Ratio4x3Float.find_hex(), "AB AA AA 3F");
        assert_eq!(
            AspectBase::Ratio16x9Double.find_hex(),
            "1C C7 71 1C C7 71 FC 3F"
        );
        // 3440x1440 float32 is 8E E3 18 40
        assert_eq!(
            AspectBase::Ratio16x9Float.replace_hex(3440, 1440).unwrap(),
            "8E E3 18 40"
        );
        // 2560x1080 float32 is 26 B4 17 40
        assert_eq!(
            AspectBase::Ratio16x9Float.replace_hex(2560, 1080).unwrap(),
            "26 B4 17 40"
        );
        // Packed u32 1920x1080 -> 3440x1440
        assert_eq!(
            AspectBase::Fixed1080pU32.find_hex(),
            "80 07 00 00 38 04 00 00"
        );
        assert_eq!(
            AspectBase::Fixed1080pU32.replace_hex(3440, 1440).unwrap(),
            "70 0D 00 00 A0 05 00 00"
        );
    }

    #[test]
    fn scan_and_atomic_wildcard_patch_preserve_unmatched_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("game.exe");
        let mut payload = vec![0x90u8; 64];
        // Two matches with different middle byte: 74 11 8B 45 and 74 22 8B 45
        payload[12..16].copy_from_slice(&[0x74, 0x11, 0x8B, 0x45]);
        payload[40..44].copy_from_slice(&[0x74, 0x22, 0x8B, 0x45]);
        fs::write(&bin, &payload).unwrap();

        let find = parse_hex_pattern("74 ?? 8B 45").unwrap();
        let rep = parse_hex_pattern("EB ?? 8B 45").unwrap();
        let scan = scan_file(&bin, &find).unwrap();
        assert_eq!(scan.total_matches, 2);
        assert_eq!(scan.matches[0].offset, 12);
        assert_eq!(scan.matches[1].offset, 40);

        // Patch only the second match, preserving 0x22 via wildcard `??`.
        let new_hash = apply_to_file_atomic(&bin, &[(40, &rep.bytes)]).unwrap();
        assert_eq!(new_hash, sha256_file(&bin).unwrap());
        let after = fs::read(&bin).unwrap();
        assert_eq!(&after[12..16], &[0x74, 0x11, 0x8B, 0x45]);
        assert_eq!(&after[40..44], &[0xEB, 0x22, 0x8B, 0x45]);
    }
}

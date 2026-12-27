//! CHD v5 hunk decompression codecs (`zlib`, `lzma`, `zstd`, `cdzl`, `cdlz`, `cdzs`).

use std::io::{Cursor, Read as _};

use anyhow::{Context as _, Result, bail};
use flate2::read::DeflateDecoder;

use super::{CD_FRAME_SIZE, CD_RAW_SECTOR};

pub(super) fn decompress_hunk(codec: [u8; 4], src: &[u8], hunk_bytes: usize) -> Result<Vec<u8>> {
    match &codec {
        b"zlib" => decompress_raw_deflate(src, hunk_bytes),
        b"lzma" => decompress_raw_lzma(src, hunk_bytes),
        b"zstd" => decompress_zstd(src, hunk_bytes),
        b"cdzl" => decompress_cd_hunk(src, hunk_bytes, decompress_raw_deflate),
        b"cdlz" => decompress_cd_hunk(src, hunk_bytes, decompress_raw_lzma),
        b"cdzs" => decompress_cd_hunk(src, hunk_bytes, decompress_zstd),
        other => bail!(
            "unsupported CHD hunk codec '{}'",
            String::from_utf8_lossy(other)
        ),
    }
}

fn decompress_raw_deflate(src: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut decoder = DeflateDecoder::new(src);
    let mut out = Vec::with_capacity(expected);
    decoder
        .by_ref()
        .take(expected as u64 + 1)
        .read_to_end(&mut out)?;
    if out.len() != expected {
        bail!("CHD deflate size mismatch ({} != {expected})", out.len());
    }
    Ok(out)
}

fn decompress_zstd(src: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut decoder = zstd::stream::read::Decoder::new(src)?;
    let mut out = Vec::with_capacity(expected);
    decoder
        .by_ref()
        .take(expected as u64 + 1)
        .read_to_end(&mut out)?;
    if out.len() != expected {
        bail!("CHD zstd size mismatch ({} != {expected})", out.len());
    }
    Ok(out)
}

/// Mirror MAME's `lzma_compute_aligned_dictionary_size` (level 6, reduceSize = raw_bytes).
fn lzma_dict_size(raw_bytes: u32) -> u32 {
    let level = 6u32;
    let default_dict = 1u32 << (level + 20);
    let dict = if default_dict > raw_bytes {
        default_dict.min(raw_bytes.max(1u32 << 12))
    } else {
        default_dict
    };
    if dict >= (1u32 << 21) {
        let mask = (1u32 << 20) - 1;
        let aligned = (dict.saturating_add(mask)) & !mask;
        aligned.max(dict)
    } else {
        let mut i = 22u32;
        loop {
            let aligned = (2 + (i & 1)) << (i >> 1);
            if aligned >= dict {
                return aligned;
            }
            i += 1;
        }
    }
}

fn decode_lzma_stream(header: [u8; 13], src: &[u8], expected: usize) -> std::io::Result<Vec<u8>> {
    let reader = Cursor::new(header).chain(Cursor::new(src));
    let stream = xz2::stream::Stream::new_lzma_decoder(u64::MAX).map_err(|e| {
        std::io::Error::other(format!("failed to initialize CHD LZMA decoder: {e}"))
    })?;
    let mut decoder = xz2::read::XzDecoder::new_stream(reader, stream);
    let mut out = Vec::with_capacity(expected);
    decoder
        .by_ref()
        .take(expected as u64 + 1)
        .read_to_end(&mut out)?;
    Ok(out)
}

pub(super) fn decompress_raw_lzma(src: &[u8], expected: usize) -> Result<Vec<u8>> {
    let raw_u32 = u32::try_from(expected).context("LZMA output size overflow")?;
    let dict_size = lzma_dict_size(raw_u32);
    let mut header = [0u8; 13];
    // CHD uses lc=3, lp=0, pb=2 -> 3 + 9 * (0 + 5 * 2) = 93 (0x5d).
    header[0] = 93;
    header[1..5].copy_from_slice(&dict_size.to_le_bytes());
    header[5..13].copy_from_slice(&(expected as u64).to_le_bytes());

    // Real MAME CHD v5 hunks omit the LZMA end-of-payload marker (known size);
    // retry with unknown size if a stream carries an explicit EOPM.
    let out = match decode_lzma_stream(header, src, expected) {
        Ok(out) => out,
        Err(first_err) => {
            header[5..13].copy_from_slice(&u64::MAX.to_le_bytes());
            decode_lzma_stream(header, src, expected)
                .map_err(|_| anyhow::anyhow!("CHD LZMA decompression failed: {first_err}"))?
        }
    };
    if out.len() != expected {
        bail!("CHD LZMA size mismatch ({} != {expected})", out.len());
    }
    Ok(out)
}

fn decompress_cd_hunk(
    src: &[u8],
    hunk_bytes: usize,
    base_decompress: fn(&[u8], usize) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    if !hunk_bytes.is_multiple_of(CD_FRAME_SIZE) {
        bail!("CHD CD hunk size {hunk_bytes} is not a multiple of {CD_FRAME_SIZE}");
    }
    let frames = hunk_bytes / CD_FRAME_SIZE;
    let complen_bytes = if hunk_bytes < 65536 { 2 } else { 3 };
    let ecc_bytes = frames.div_ceil(8);
    let header_bytes = ecc_bytes + complen_bytes;
    if src.len() < header_bytes {
        bail!("CHD CD hunk header truncated");
    }
    let mut base_comp_len = (usize::from(*src.get(ecc_bytes).context("CHD CD length byte 0")?)
        << 8)
        | usize::from(*src.get(ecc_bytes + 1).context("CHD CD length byte 1")?);
    if complen_bytes > 2 {
        base_comp_len = (base_comp_len << 8)
            | usize::from(*src.get(ecc_bytes + 2).context("CHD CD length byte 2")?);
    }
    let base_end = header_bytes
        .checked_add(base_comp_len)
        .context("CHD CD base length overflow")?;
    let base_src = src
        .get(header_bytes..base_end)
        .context("CHD CD hunk base stream truncated")?;

    let sector_bytes = base_decompress(base_src, frames * CD_RAW_SECTOR)?;
    let mut out = vec![0u8; hunk_bytes];
    for frame in 0..frames {
        let src_at = frame * CD_RAW_SECTOR;
        let dst_at = frame * CD_FRAME_SIZE;
        let src_slice = sector_bytes
            .get(src_at..src_at + CD_RAW_SECTOR)
            .context("CHD CD sector slice out of range")?;
        let dst_slice = out
            .get_mut(dst_at..dst_at + CD_RAW_SECTOR)
            .context("CHD CD output slice out of range")?;
        dst_slice.copy_from_slice(src_slice);
        if src
            .get(frame / 8)
            .is_some_and(|b| (b & (1u8 << (frame % 8))) != 0)
            && let Some(sync) = dst_slice.get_mut(..12)
        {
            sync.copy_from_slice(&[
                0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00,
            ]);
        }
    }
    Ok(out)
}

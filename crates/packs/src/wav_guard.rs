//! Strict RIFF/WAVE PCM validator for declarative pack navigation cues and
//! startup intro sounds.
//!
//! Enforces:
//! - Valid RIFF/WAVE header with uncompressed PCM (`format == 1`)
//! - 8-, 16-, or 24-bit sample depth
//! - 8 kHz ..= 48 kHz sample rate
//! - 1 (mono) or 2 (stereo) channels
//! - Navigation cues: `<= 512 KiB` and `<= 3.0 s`
//! - Intro sounds: `<= 2 MiB` and `<= 5.0 s`

use anyhow::{Result, bail};

/// Maximum navigation cue WAV file size (512 KiB).
pub const MAX_CUE_WAV_BYTES: usize = 512 * 1024;
/// Maximum navigation cue duration (3 seconds).
pub const MAX_CUE_DURATION_SECS: f64 = 3.0;
/// Maximum startup intro WAV file size (2 MiB).
pub const MAX_INTRO_WAV_BYTES: usize = 2 * 1024 * 1024;
/// Maximum startup intro duration (5 seconds).
pub const MAX_INTRO_DURATION_SECS: f64 = 5.0;
/// Minimum supported PCM sample rate (8 kHz).
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum supported PCM sample rate (48 kHz).
pub const MAX_SAMPLE_RATE: u32 = 48_000;
/// Maximum number of RIFF chunks inspected before rejecting a malformed header.
const MAX_RIFF_CHUNKS: usize = 64;
/// Uncompressed PCM format tag in WAV `fmt ` chunks.
const WAVE_FORMAT_PCM: u16 = 1;

/// Which budget applies to a pack WAV file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WavKind {
    /// UI navigation sound cue (`sounds/<cue>.wav`).
    Cue,
    /// Startup intro jingle (`sounds/intro.wav`).
    Intro,
}

impl WavKind {
    pub fn max_bytes(self) -> usize {
        match self {
            WavKind::Cue => MAX_CUE_WAV_BYTES,
            WavKind::Intro => MAX_INTRO_WAV_BYTES,
        }
    }

    pub fn max_duration_secs(self) -> f64 {
        match self {
            WavKind::Cue => MAX_CUE_DURATION_SECS,
            WavKind::Intro => MAX_INTRO_DURATION_SECS,
        }
    }
}

/// Validated metadata extracted from a PCM WAV buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WavMetadata {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub data_bytes: u32,
    pub duration_secs: f64,
}

/// Validate a RIFF/WAVE PCM byte slice against strict format, size, and duration limits.
pub fn validate_wav_bytes(bytes: &[u8], kind: WavKind) -> Result<WavMetadata> {
    let max_bytes = kind.max_bytes();
    if bytes.len() < 44 {
        bail!("WAV file is too short ({} bytes, minimum 44)", bytes.len());
    }
    if bytes.len() > max_bytes {
        bail!(
            "WAV file is {} bytes, exceeding limit of {max_bytes} bytes for {kind:?}",
            bytes.len()
        );
    }
    if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        bail!("invalid WAV header: expected RIFF/WAVE magic");
    }

    let riff_size = read_u32_le(bytes, 4)?;
    let expected_min_file = u64::from(riff_size).saturating_add(8);
    if expected_min_file > bytes.len() as u64 {
        bail!("truncated WAV RIFF payload (header declares {expected_min_file} bytes)");
    }

    let mut offset = 12usize;
    let mut chunks_seen = 0usize;
    let mut fmt_info: Option<FmtInfo> = None;
    let mut data_size: Option<u32> = None;

    while offset < bytes.len() {
        chunks_seen += 1;
        if chunks_seen > MAX_RIFF_CHUNKS {
            bail!("WAV file contains too many RIFF chunks (limit {MAX_RIFF_CHUNKS})");
        }
        let Some(chunk_id) = bytes.get(offset..offset.saturating_add(4)) else {
            bail!("truncated WAV chunk header at byte {offset}");
        };
        let chunk_len = read_u32_le(bytes, offset.saturating_add(4))?;
        let payload_start = offset.saturating_add(8);
        let Some(payload_end) = payload_start.checked_add(chunk_len as usize) else {
            bail!("WAV chunk length overflow at byte {offset}");
        };
        if payload_end > bytes.len() {
            bail!("WAV chunk extends past end of file");
        }

        if chunk_id == b"fmt " {
            if fmt_info.is_some() {
                bail!("WAV file contains duplicate `fmt ` chunks");
            }
            let payload = bytes.get(payload_start..payload_end).unwrap_or(&[]);
            fmt_info = Some(parse_fmt_chunk(payload)?);
        } else if chunk_id == b"data" {
            if data_size.is_some() {
                bail!("WAV file contains duplicate `data` chunks");
            }
            data_size = Some(chunk_len);
        }

        // RIFF chunks are 2-byte aligned when chunk_len is odd.
        let pad = usize::from(chunk_len % 2 != 0);
        let Some(next) = payload_end.checked_add(pad) else {
            bail!("WAV chunk offset overflow");
        };
        offset = next;
    }

    let Some(fmt) = fmt_info else {
        bail!("WAV file is missing required `fmt ` chunk");
    };
    let Some(data_bytes) = data_size else {
        bail!("WAV file is missing required `data` chunk");
    };
    if data_bytes == 0 {
        bail!("WAV `data` chunk is empty");
    }
    if data_bytes % u32::from(fmt.block_align) != 0 {
        bail!(
            "WAV `data` size ({data_bytes}) is not aligned to frame size ({})",
            fmt.block_align
        );
    }

    let duration_secs = f64::from(data_bytes) / f64::from(fmt.byte_rate);
    let max_secs = kind.max_duration_secs();
    if duration_secs > max_secs {
        bail!("WAV duration {duration_secs:.2}s exceeds maximum {max_secs:.1}s for {kind:?}");
    }

    Ok(WavMetadata {
        channels: fmt.channels,
        sample_rate: fmt.sample_rate,
        bits_per_sample: fmt.bits_per_sample,
        data_bytes,
        duration_secs,
    })
}

#[derive(Debug, Clone, Copy)]
struct FmtInfo {
    channels: u16,
    sample_rate: u32,
    byte_rate: u32,
    block_align: u16,
    bits_per_sample: u16,
}

fn parse_fmt_chunk(payload: &[u8]) -> Result<FmtInfo> {
    if payload.len() < 16 {
        bail!("WAV `fmt ` chunk is shorter than 16 bytes");
    }
    let audio_format = read_u16_le(payload, 0)?;
    if audio_format != WAVE_FORMAT_PCM {
        bail!(
            "unsupported WAV audio format {audio_format} (only uncompressed PCM format 1 is allowed)"
        );
    }
    let channels = read_u16_le(payload, 2)?;
    if !matches!(channels, 1 | 2) {
        bail!("unsupported WAV channel count {channels} (expected 1 or 2)");
    }
    let sample_rate = read_u32_le(payload, 4)?;
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        bail!(
            "unsupported WAV sample rate {sample_rate} Hz (expected {MIN_SAMPLE_RATE}..={MAX_SAMPLE_RATE} Hz)"
        );
    }
    let byte_rate = read_u32_le(payload, 8)?;
    let block_align = read_u16_le(payload, 12)?;
    let bits_per_sample = read_u16_le(payload, 14)?;
    if !matches!(bits_per_sample, 8 | 16 | 24) {
        bail!("unsupported WAV bit depth {bits_per_sample} (expected 8, 16, or 24)");
    }
    let expected_block_align = channels.saturating_mul(bits_per_sample / 8);
    if block_align != expected_block_align {
        bail!("WAV block_align {block_align} does not match expected {expected_block_align}");
    }
    let expected_byte_rate = sample_rate.saturating_mul(u32::from(block_align));
    if byte_rate != expected_byte_rate {
        bail!("WAV byte_rate {byte_rate} does not match expected {expected_byte_rate}");
    }
    Ok(FmtInfo {
        channels,
        sample_rate,
        byte_rate,
        block_align,
        bits_per_sample,
    })
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16> {
    let Some(slice) = buf.get(off..off.saturating_add(2)) else {
        bail!("unexpected EOF reading u16 at offset {off}");
    };
    let arr: [u8; 2] = slice.try_into().map_err(|_| anyhow::anyhow!("u16 slice"))?;
    Ok(u16::from_le_bytes(arr))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32> {
    let Some(slice) = buf.get(off..off.saturating_add(4)) else {
        bail!("unexpected EOF reading u32 at offset {off}");
    };
    let arr: [u8; 4] = slice.try_into().map_err(|_| anyhow::anyhow!("u32 slice"))?;
    Ok(u32::from_le_bytes(arr))
}

#[cfg(test)]
pub(crate) mod test_helpers {
    /// Build a valid PCM WAV buffer with the specified parameters and sample frame count.
    pub fn build_pcm_wav(
        format_tag: u16,
        channels: u16,
        sample_rate: u32,
        bits_per_sample: u16,
        frames: usize,
    ) -> Vec<u8> {
        let block_align = channels * (bits_per_sample / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        let data_len = (frames * usize::from(block_align)) as u32;
        let riff_size = 36 + data_len;

        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format_tag.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits_per_sample.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        out.resize(44 + data_len as usize, 0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_helpers::build_pcm_wav;
    use super::*;

    #[test]
    fn accepts_valid_pcm_cue_and_intro_wavs() {
        // 0.5 s mono 16-bit 44.1 kHz cue
        let cue = build_pcm_wav(1, 1, 44_100, 16, 22_050);
        let meta = validate_wav_bytes(&cue, WavKind::Cue).unwrap();
        assert_eq!(meta.channels, 1);
        assert_eq!(meta.sample_rate, 44_100);
        assert_eq!(meta.bits_per_sample, 16);
        assert!((meta.duration_secs - 0.5).abs() < 0.01);

        // 4.5 s stereo 16-bit 48 kHz intro (~864 KiB <= 2 MiB, <= 5 s)
        let intro = build_pcm_wav(1, 2, 48_000, 16, 48_000 * 9 / 2);
        let imeta = validate_wav_bytes(&intro, WavKind::Intro).unwrap();
        assert!((imeta.duration_secs - 4.5).abs() < 0.01);
        // Same 4.5 s WAV fails Cue (> 3 s and > 512 KiB).
        assert!(validate_wav_bytes(&intro, WavKind::Cue).is_err());
    }

    #[test]
    fn rejects_non_pcm_long_cue_bad_sample_rate_and_oversized_intro() {
        // IEEE float (format 3) rejected.
        let float_wav = build_pcm_wav(3, 1, 44_100, 16, 1000);
        assert!(validate_wav_bytes(&float_wav, WavKind::Cue).is_err());

        // > 3 s cue (3.2 s at 16 kHz mono 8-bit -> ~51 KiB, fails duration check).
        let long_cue = build_pcm_wav(1, 1, 16_000, 8, 51_200);
        assert!(validate_wav_bytes(&long_cue, WavKind::Cue).is_err());

        // > 5 s intro (5.5 s at 16 kHz mono 8-bit).
        let long_intro = build_pcm_wav(1, 1, 16_000, 8, 88_000);
        assert!(validate_wav_bytes(&long_intro, WavKind::Intro).is_err());

        // 96 kHz sample rate rejected.
        let high_sr = build_pcm_wav(1, 1, 96_000, 16, 1000);
        assert!(validate_wav_bytes(&high_sr, WavKind::Cue).is_err());

        // 32-bit PCM rejected.
        let bit32 = build_pcm_wav(1, 1, 44_100, 32, 1000);
        assert!(validate_wav_bytes(&bit32, WavKind::Cue).is_err());
    }
}

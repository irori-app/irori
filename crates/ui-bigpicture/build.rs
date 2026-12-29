//! Prepare the startup audio and the miniature game-launch sprites at build time.

use std::path::{Path, PathBuf};
use std::{env, fs};

const INTRO_WAV_MAGIC: &[u8; 4] = b"IRW1";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compress_intro_audio()?;
    build_bonfire()
}

/// Bake the official sprites into runs at the default 1080p size. A game
/// without any artwork should never need a color atlas just for these pixels.
fn build_bonfire() -> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write as _;

    const SIDE: u32 = 60;
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let mut sheet = format!("const SIDE: u8 = {SIDE};\nstatic FRAMES: [&[Run]; 12] = [\n");
    let start = ["logs", "sword", "fire-ignite-0", "fire-ignite-1"].map(String::from);
    for name in start.into_iter().chain((0..8).map(|i| format!("fire-{i}"))) {
        let path = format!("../feature-bigpicture/assets/intro-{name}.png");
        println!("cargo:rerun-if-changed={path}");
        let source = image::open(path)?.into_rgba8();
        let tile =
            image::imageops::resize(&source, SIDE, SIDE, image::imageops::FilterType::Nearest);
        sheet.push_str("&[");
        for (y, row) in tile.rows().enumerate() {
            let mut row = row.enumerate().peekable();
            while let Some((x, pixel)) = row.next() {
                let mut end = x + 1;
                while row.next_if(|(_, next)| *next == pixel).is_some() {
                    end += 1;
                }
                if pixel.0[3] != 0 {
                    let color = u32::from_be_bytes(pixel.0);
                    write!(sheet, "({x},{end},{y},{color}),")?;
                }
            }
        }
        sheet.push_str("],\n");
    }
    sheet.push_str("];\n");
    let dest = out.join("bonfire.rs");
    if fs::read_to_string(&dest).ok().as_ref() != Some(&sheet) {
        fs::write(dest, sheet)?;
    }
    Ok(())
}

fn compress_intro_audio() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let dst_dir = out_dir.join("intro");
    fs::create_dir_all(&dst_dir)?;
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };
    for (src_name, dst_name) in [
        ("assets/intro-voice.wav", "voice.irw.zst"),
        ("assets/intro-chime.wav", "chime.irw.zst"),
    ] {
        println!("cargo:rerun-if-changed={src_name}");
        let raw = fs::read(src_name)?;
        let encoded = encode_delta_planes(&raw)?;
        write_compressed(&dst_dir.join(dst_name), &encoded, level)?;
    }
    Ok(())
}

/// Losslessly delta + zigzag + byte-plane encode a mono 16-bit PCM WAV so zstd
/// achieves ~45-55% smaller `.rodata` than raw PCM bytes.
fn encode_delta_planes(wav: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("intro audio is not a RIFF WAVE file".into());
    }
    let mut sample_rate: Option<u32> = None;
    let mut data_slice: Option<&[u8]> = None;
    let mut off = 12;
    while off + 8 <= wav.len() {
        let id = &wav[off..off + 4];
        let size =
            u32::from_le_bytes([wav[off + 4], wav[off + 5], wav[off + 6], wav[off + 7]]) as usize;
        let start = off + 8;
        let end = start.saturating_add(size).min(wav.len());
        if id == b"fmt " && end - start >= 16 {
            sample_rate = Some(u32::from_le_bytes([
                wav[start + 4],
                wav[start + 5],
                wav[start + 6],
                wav[start + 7],
            ]));
        } else if id == b"data" {
            data_slice = Some(&wav[start..end]);
        }
        off = start.saturating_add(size + (size & 1));
    }
    let rate = sample_rate.ok_or("WAV missing fmt chunk")?;
    let data = data_slice.ok_or("WAV missing data chunk")?;
    let n = data.len() / 2;

    let mut out = Vec::with_capacity(12 + n * 2);
    out.extend_from_slice(INTRO_WAV_MAGIC);
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(n as u32).to_le_bytes());

    let mut hi = Vec::with_capacity(n);
    let mut lo = Vec::with_capacity(n);
    let mut prev: i16 = 0;
    for chunk in data.chunks_exact(2) {
        let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
        let delta = sample.wrapping_sub(prev);
        prev = sample;
        let zz = ((delta << 1) ^ (delta >> 15)) as u16;
        hi.push((zz >> 8) as u8);
        lo.push((zz & 0xff) as u8);
    }
    out.extend_from_slice(&hi);
    out.extend_from_slice(&lo);
    Ok(out)
}

fn write_compressed(
    dst: &Path,
    payload: &[u8],
    level: i32,
) -> Result<(), Box<dyn std::error::Error>> {
    let compressed = zstd::bulk::compress(payload, level)?;
    if fs::read(dst).ok().as_deref() != Some(compressed.as_slice()) {
        fs::write(dst, &compressed)?;
    }
    Ok(())
}

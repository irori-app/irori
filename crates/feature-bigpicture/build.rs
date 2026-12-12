//! Splits `locales/*.json` into one shared Zstandard-compressed sorted key
//! table (`OUT_DIR/locales/keys.zst`) and one Zstandard-compressed value table
//! per locale (`OUT_DIR/locales/<code>.vals.zst`) so shipped binaries do not
//! repeat ~9,200 translation keys 19 times in `.rodata`.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;
use std::{env, fs};

const LOCALES: &[&str] = &[
    "en", "cs", "de", "es", "fr", "it", "nl", "pl", "pt", "pt_BR", "ro", "sv", "tr", "ru", "uk",
    "ja", "ko", "zh_Hans", "zh_Hant",
];

const KEYS_MAGIC: &[u8; 4] = b"IRK1";
const VALS_MAGIC: &[u8; 4] = b"IRV1";
const ABSENT_MARKER: &[u8] = b"\x01\0";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compress_locales()?;
    compress_intro_audio()
}

const INTRO_WAV_MAGIC: &[u8; 4] = b"IRW1";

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

fn compress_locales() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let dst_dir = out_dir.join("locales");
    fs::create_dir_all(&dst_dir)?;
    let src_dir = Path::new("locales");
    println!("cargo:rerun-if-changed=locales");
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };

    let mut catalogs: Vec<(&str, BTreeMap<String, String>)> = Vec::with_capacity(LOCALES.len());
    let mut all_keys: BTreeSet<String> = BTreeSet::new();

    for &code in LOCALES {
        let src = src_dir.join(format!("{code}.json"));
        println!("cargo:rerun-if-changed={}", src.display());
        let text = fs::read_to_string(&src)?;
        let map = parse_flat_json_object(&text).map_err(|e| format!("{}: {e}", src.display()))?;
        for (k, v) in &map {
            if k.contains('\0') {
                return Err(format!("{}: key contains NUL byte: {k:?}", src.display()).into());
            }
            if v.contains('\0') || v == "\x01" {
                return Err(format!(
                    "{}: value for {k} contains reserved control byte",
                    src.display()
                )
                .into());
            }
            all_keys.insert(k.clone());
        }
        catalogs.push((code, map));
    }

    let keys: Vec<String> = all_keys.into_iter().collect();

    let mut keys_payload = Vec::new();
    keys_payload.extend_from_slice(KEYS_MAGIC);
    for (idx, key) in keys.iter().enumerate() {
        if idx > 0 {
            keys_payload.push(0);
        }
        keys_payload.extend_from_slice(key.as_bytes());
    }
    write_compressed(&dst_dir.join("keys.zst"), &keys_payload, level)?;

    for (code, map) in &catalogs {
        let mut vals_payload = Vec::new();
        vals_payload.extend_from_slice(VALS_MAGIC);
        for key in &keys {
            if let Some(val) = map.get(key) {
                vals_payload.extend_from_slice(val.as_bytes());
                vals_payload.push(0);
            } else {
                vals_payload.extend_from_slice(ABSENT_MARKER);
            }
        }
        write_compressed(
            &dst_dir.join(format!("{code}.vals.zst")),
            &vals_payload,
            level,
        )?;
    }

    Ok(())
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

struct JsonParser<'a> {
    chars: Peekable<Chars<'a>>,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            chars: input.chars().peekable(),
        }
    }

    fn skip_ws(&mut self) {
        while matches!(self.chars.peek(), Some(' ' | '\t' | '\r' | '\n')) {
            self.chars.next();
        }
    }

    fn expect(&mut self, expected: char) -> Result<(), String> {
        match self.chars.next() {
            Some(c) if c == expected => Ok(()),
            Some(c) => Err(format!("expected '{expected}', found '{c}'")),
            None => Err(format!("expected '{expected}', found EOF")),
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut val: u16 = 0;
        for _ in 0..4 {
            let c = self
                .chars
                .next()
                .ok_or_else(|| "unexpected EOF in \\u escape".to_string())?;
            let digit = c
                .to_digit(16)
                .ok_or_else(|| format!("invalid hex digit '{c}' in \\u escape"))?;
            val = (val << 4) | (digit as u16);
        }
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut out = String::new();
        while let Some(c) = self.chars.next() {
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let esc = self
                        .chars
                        .next()
                        .ok_or_else(|| "unexpected EOF in escape".to_string())?;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000C}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                self.expect('\\')?;
                                self.expect('u')?;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(format!("invalid low surrogate 0x{low:04X}"));
                                }
                                let cp = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                let ch = char::from_u32(cp)
                                    .ok_or_else(|| format!("invalid code point 0x{cp:X}"))?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(u32::from(code)).ok_or_else(|| {
                                    format!("invalid unicode scalar 0x{code:04X}")
                                })?;
                                out.push(ch);
                            }
                        }
                        other => return Err(format!("unknown escape '\\{other}'")),
                    }
                }
                c if (c as u32) < 0x20 => {
                    return Err(format!("unescaped control character 0x{:02X}", c as u32));
                }
                other => out.push(other),
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_object(&mut self) -> Result<BTreeMap<String, String>, String> {
        self.skip_ws();
        self.expect('{')?;
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.chars.peek() == Some(&'}') {
            self.chars.next();
            self.skip_ws();
            if self.chars.peek().is_some() {
                return Err("trailing tokens after JSON object".to_string());
            }
            return Ok(map);
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            self.expect(':')?;
            self.skip_ws();
            let val = self.parse_string()?;
            map.insert(key, val);
            self.skip_ws();
            match self.chars.next() {
                Some(',') => continue,
                Some('}') => break,
                Some(c) => return Err(format!("expected ',' or '}}', found '{c}'")),
                None => return Err("unexpected EOF in JSON object".to_string()),
            }
        }
        self.skip_ws();
        if self.chars.peek().is_some() {
            return Err("trailing tokens after JSON object".to_string());
        }
        Ok(map)
    }
}

fn parse_flat_json_object(input: &str) -> Result<BTreeMap<String, String>, String> {
    let trimmed = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    JsonParser::new(trimmed).parse_object()
}

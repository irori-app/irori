//! Consolidates all 7 locale-owning crates' `locales/*.json` catalogs into one
//! shared Zstandard-compressed sorted key table (`OUT_DIR/locales/keys.zst`)
//! and 19 per-locale Zstandard-compressed value tables
//! (`OUT_DIR/locales/<code>.vals.zst`) so shipped binaries avoid both repeating
//! translation keys across locales and splitting compression dictionaries
//! across 7 crates.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;
use std::{env, fs};

const LOCALES: &[&str] = &[
    "en", "cs", "de", "es", "fr", "it", "nl", "pl", "pt", "pt_BR", "ro", "sv", "tr", "ru", "uk",
    "ja", "ko", "zh_Hans", "zh_Hant",
];

/// Every crate directory holding `locales/<code>.json`, paired with its
/// mandatory key namespace prefix.
const LOCALE_DIRS: &[(&str, &str)] = &[
    ("locales", "ui."),
    ("../irori/locales", "shell."),
    ("../feature-library/locales", "library."),
    ("../feature-game/locales", "game."),
    ("../feature-settings/locales", "settings."),
    ("../feature-manage/locales", "manage."),
    ("../feature-bigpicture/locales", "bigpicture."),
];

const KEYS_MAGIC: &[u8; 4] = b"IRK1";
const VALS_MAGIC: &[u8; 4] = b"IRV1";
const ABSENT_MARKER: &[u8] = b"\x01\0";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compress_locales()
}

fn compress_locales() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let dst_dir = out_dir.join("locales");
    fs::create_dir_all(&dst_dir)?;
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };

    for &(dir, _) in LOCALE_DIRS {
        println!("cargo:rerun-if-changed={dir}");
    }

    let mut catalogs: Vec<(&str, BTreeMap<String, String>)> = LOCALES
        .iter()
        .map(|&code| (code, BTreeMap::new()))
        .collect();
    let mut all_keys: BTreeSet<String> = BTreeSet::new();

    for &(dir, prefix) in LOCALE_DIRS {
        let src_dir = Path::new(dir);
        for (code, merged) in &mut catalogs {
            let src = src_dir.join(format!("{code}.json"));
            println!("cargo:rerun-if-changed={}", src.display());
            let text = fs::read_to_string(&src)
                .map_err(|e| format!("reading {}: {e}", src.display()))?;
            let map =
                parse_flat_json_object(&text).map_err(|e| format!("{}: {e}", src.display()))?;
            for (k, v) in map {
                if !k.starts_with(prefix) {
                    return Err(format!(
                        "{}: key {k:?} is outside expected namespace {prefix:?}",
                        src.display()
                    )
                    .into());
                }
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
                if merged.insert(k.clone(), v).is_some() {
                    return Err(format!("{}: duplicate key {k:?}", src.display()).into());
                }
            }
        }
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

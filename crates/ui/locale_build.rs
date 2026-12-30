// Shared build-time locale catalog encoder included by crates that embed
// 19-locale `locales/*.json` catalogs.
//
// Consolidates one or more `locales/<code>.json` directories into a single
// Zstandard-compressed sorted key table (`OUT_DIR/locales/keys.zst`, `IRK1`)
// and 19 per-locale value tables (`OUT_DIR/locales/<code>.vals.zst`, `IRV1`)
// using parent-locale prefix delta compression matching
// `crates/ui/src/i18n/catalog.rs`.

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
const SAME_AS_BASE_MARKER: &[u8] = b"\x02\0";

fn parent_locale(code: &str) -> Option<&'static str> {
    match code {
        "en" => None,
        "pt_BR" | "es" => Some("pt"),
        "zh_Hant" => Some("zh_Hans"),
        "uk" => Some("ru"),
        _ => Some("en"),
    }
}

fn compile_locale_dirs<F, FP>(
    dirs: &[(&str, Option<&str>)],
    compress: F,
    compress_with_prefix: FP,
) -> Result<(), Box<dyn std::error::Error>>
where
    F: Fn(&[u8], i32) -> Result<Vec<u8>, Box<dyn std::error::Error>>,
    FP: Fn(&[u8], &[u8], i32) -> Result<Vec<u8>, Box<dyn std::error::Error>>,
{
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let dst_dir = out_dir.join("locales");
    fs::create_dir_all(&dst_dir)?;
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };

    for &(dir, _) in dirs {
        println!("cargo:rerun-if-changed={dir}");
    }

    let mut catalogs: Vec<(&str, BTreeMap<String, String>)> = LOCALES
        .iter()
        .map(|&code| (code, BTreeMap::new()))
        .collect();
    let mut all_keys: BTreeSet<String> = BTreeSet::new();

    for &(dir, prefix) in dirs {
        let src_dir = Path::new(dir);
        for (code, merged) in &mut catalogs {
            let src = src_dir.join(format!("{code}.json"));
            println!("cargo:rerun-if-changed={}", src.display());
            let text =
                fs::read_to_string(&src).map_err(|e| format!("reading {}: {e}", src.display()))?;
            let map =
                parse_flat_json_object(&text).map_err(|e| format!("{}: {e}", src.display()))?;
            for (k, v) in map {
                if let Some(expected_prefix) = prefix
                    && !k.starts_with(expected_prefix)
                {
                    return Err(format!(
                        "{}: key {k:?} is outside expected namespace {expected_prefix:?}",
                        src.display()
                    )
                    .into());
                }
                if k.contains('\0') {
                    return Err(format!("{}: key contains NUL byte: {k:?}", src.display()).into());
                }
                if v.contains('\0') || v == "\x01" || v == "\x02" {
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
    write_if_changed(&dst_dir.join("keys.zst"), &compress(&keys_payload, level)?)?;

    let by_code: BTreeMap<&str, &BTreeMap<String, String>> =
        catalogs.iter().map(|(c, m)| (*c, m)).collect();
    let full_payloads: BTreeMap<&str, Vec<u8>> = ["en", "pt", "ru", "zh_Hans"]
        .into_iter()
        .filter_map(|code| {
            by_code
                .get(code)
                .map(|map| (code, encode_vals(&keys, map, None)))
        })
        .collect();

    for (code, map) in &catalogs {
        let dst = dst_dir.join(format!("{code}.vals.zst"));
        let compressed = if let Some(parent) = parent_locale(code)
            && let Some(parent_map) = by_code.get(parent)
            && let Some(prefix) = full_payloads.get(parent)
        {
            let delta = encode_vals(&keys, map, Some(parent_map));
            compress_with_prefix(&delta, prefix, level)?
        } else if let Some(full) = full_payloads.get(code) {
            compress(full, level)?
        } else {
            let full = encode_vals(&keys, map, None);
            compress(&full, level)?
        };
        write_if_changed(&dst, &compressed)?;
    }

    Ok(())
}

fn encode_vals(
    keys: &[String],
    map: &BTreeMap<String, String>,
    base: Option<&BTreeMap<String, String>>,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(VALS_MAGIC);
    for key in keys {
        if let Some(val) = map.get(key) {
            if base.and_then(|b| b.get(key)) == Some(val) {
                out.extend_from_slice(SAME_AS_BASE_MARKER);
            } else {
                out.extend_from_slice(val.as_bytes());
                out.push(0);
            }
        } else {
            out.extend_from_slice(ABSENT_MARKER);
        }
    }
    out
}

fn write_if_changed(dst: &Path, bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    if fs::read(dst).ok().as_deref() != Some(bytes) {
        fs::write(dst, bytes)?;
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
            if map.insert(key.clone(), val).is_some() {
                return Err(format!("duplicate key {key:?}"));
            }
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

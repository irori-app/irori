//! Consolidates all locale-owning crates' `locales/*.json` catalogs into one
//! shared Zstandard-compressed sorted key table (`OUT_DIR/locales/keys.zst`)
//! and 19 per-locale Zstandard-compressed value tables
//! (`OUT_DIR/locales/<code>.vals.zst`) so shipped binaries avoid both repeating
//! translation keys across locales and splitting compression dictionaries
//! across crates.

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
    ("../feature-extensions/locales", "addons."),
    ("../feature-bigpicture/locales", "bigpicture."),
];

const KEYS_MAGIC: &[u8; 4] = b"IRK1";
const VALS_MAGIC: &[u8; 4] = b"IRV1";
const BUNDLE_MAGIC: &[u8; 4] = b"IRB1";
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

const FONT_FILES: &[&str] = &[
    "../../assets/fonts/Manrope-Regular.ttf",
    "../../assets/fonts/Manrope-Medium.ttf",
    "../../assets/fonts/Manrope-SemiBold.ttf",
    "../../assets/fonts/Manrope-Bold.ttf",
    "../../assets/fonts/Manrope-ExtraBold.ttf",
    "../../assets/fonts/NotoSansMono-Regular.ttf",
    "../../assets/fonts/NotoSansMono-SemiBold.ttf",
];

const THEME_FILES: &[&str] = &[
    "../../assets/themes/irori.json",
    "../../assets/themes/catppuccin.json",
    "../../assets/themes/tokyonight.json",
    "../../assets/themes/gruvbox.json",
    "../../assets/themes/everforest.json",
    "../../assets/themes/solarized.json",
    "../../assets/themes/ayu.json",
];

const BRAND_FILES: &[&str] = &[
    "../../assets/brand/irori-mark.svg",
    "../../assets/brand/irori-wordmark.svg",
    "../../assets/brand/settings-sunset.svg",
    "../../packaging/app.irori.Irori-symbolic.svg",
    "../feature-wine/src/wine/layers.svg",
];

const STORE_LOGO_FILES: &[&str] = &[
    "../../assets/brand/stores/steam.svg",
    "../../assets/brand/stores/epicgames.svg",
    "../../assets/brand/stores/gogdotcom.svg",
    "../../assets/brand/stores/itchdotio.svg",
    "../../assets/brand/stores/gamejolt.svg",
    "../../assets/brand/stores/playstation.svg",
    "../../assets/brand/stores/battledotnet.svg",
    "../../assets/brand/stores/ea.svg",
    "../../assets/brand/stores/ubisoft.svg",
    "../../assets/brand/stores/rockstargames.svg",
    "../../assets/brand/stores/retroarch.svg",
    "../../assets/brand/stores/dolphin.svg",
    "../../assets/brand/stores/lutris.svg",
    "../../assets/brand/stores/heroicgameslauncher.svg",
    "../../assets/brand/stores/bottles.svg",
    "../../assets/brand/stores/faugus.svg",
    "../../assets/brand/stores/playnite.svg",
    "../../assets/brand/stores/romm.svg",
    "../../assets/brand/stores/thunderstore.svg",
    "../../assets/brand/stores/gamebanana.svg",
    "../../assets/brand/stores/nexusmods.svg",
    "../../assets/brand/stores/scummvm.svg",
    "../../assets/brand/stores/nuuvem.svg",
    "../../assets/brand/stores/gamersgate.svg",
    "../../assets/brand/stores/gmg.svg",
    "../../assets/brand/stores/fanatical.svg",
    "../../assets/brand/stores/humblebundle.svg",
    "../../assets/brand/stores/indiegala.svg",
    "../../assets/brand/stores/taptap.svg",
];

const SYSTEM_LOGO_IDS: &[&str] = &[
    "32x",
    "3do",
    "3ds",
    "amiga",
    "amstradcpc",
    "apple2gs",
    "arcade",
    "atari2600",
    "atari5200",
    "atari7800",
    "atari800",
    "atarist",
    "c64",
    "cdi",
    "coleco",
    "doom",
    "dos",
    "dreamcast",
    "dreamm",
    "gamecube",
    "gamegear",
    "gb",
    "gba",
    "gbc",
    "genesis",
    "if",
    "intellivision",
    "jaguar",
    "lynx",
    "msx",
    "n64",
    "naomi",
    "nds",
    "neogeocd",
    "nes",
    "ngp",
    "odyssey2",
    "pce",
    "pcecd",
    "pcfx",
    "pokemini",
    "ps2",
    "ps3",
    "ps4",
    "ps5",
    "psp",
    "psvita",
    "psx",
    "saturn",
    "scummvm",
    "segacd",
    "sg1000",
    "sms",
    "snes",
    "switch",
    "switch2",
    "vectrex",
    "virtualboy",
    "wii",
    "wiiu",
    "win3x",
    "win9x",
    "wonderswan",
    "x68000",
    "xbox",
    "xbox360",
    "zxspectrum",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compress_locales()?;
    compress_assets()
}

fn compress_assets() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let dst_dir = out_dir.join("assets");
    fs::create_dir_all(&dst_dir)?;
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };

    write_bundle(&dst_dir.join("fonts.zst"), FONT_FILES, level)?;
    write_bundle(&dst_dir.join("themes.zst"), THEME_FILES, level)?;
    write_bundle(&dst_dir.join("brand.zst"), BRAND_FILES, level)?;
    write_bundle(&dst_dir.join("store_logos.zst"), STORE_LOGO_FILES, level)?;

    let system_paths: Vec<String> = SYSTEM_LOGO_IDS
        .iter()
        .map(|id| format!("../../assets/brand/systems/{id}.svg"))
        .collect();
    let system_refs: Vec<&str> = system_paths.iter().map(String::as_str).collect();
    write_bundle(&dst_dir.join("system_logos.zst"), &system_refs, level)?;

    Ok(())
}

fn write_bundle(dst: &Path, files: &[&str], level: i32) -> Result<(), Box<dyn std::error::Error>> {
    let mut payload = Vec::new();
    payload.extend_from_slice(BUNDLE_MAGIC);
    let count = u32::try_from(files.len())?;
    payload.extend_from_slice(&count.to_le_bytes());
    for &path in files {
        println!("cargo:rerun-if-changed={path}");
        let bytes = fs::read(path).map_err(|e| format!("reading {path}: {e}"))?;
        let len = u32::try_from(bytes.len())?;
        payload.extend_from_slice(&len.to_le_bytes());
        payload.extend_from_slice(&bytes);
    }
    write_compressed(dst, &payload, level)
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
            let text =
                fs::read_to_string(&src).map_err(|e| format!("reading {}: {e}", src.display()))?;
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
    write_compressed(&dst_dir.join("keys.zst"), &keys_payload, level)?;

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
        if let Some(parent) = parent_locale(code)
            && let Some(parent_map) = by_code.get(parent)
            && let Some(prefix) = full_payloads.get(parent)
        {
            let delta = encode_vals(&keys, map, Some(parent_map));
            write_compressed_with_prefix(&dst, &delta, prefix, level)?;
        } else if let Some(full) = full_payloads.get(code) {
            write_compressed(&dst, full, level)?;
        } else {
            let full = encode_vals(&keys, map, None);
            write_compressed(&dst, &full, level)?;
        }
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

fn write_compressed_with_prefix(
    dst: &Path,
    payload: &[u8],
    prefix: &[u8],
    level: i32,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compressor = zstd::bulk::Compressor::new(level)?;
    let compressed = compressor.compress_with_prefix(payload, prefix)?;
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

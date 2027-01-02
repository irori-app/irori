//! Bundled console and platform vector logos (`assets/brand/systems`, see
//! `NOTICE.md`). Monochrome dark lettering in each SVG uses `currentColor`
//! so marks stay legible across light and dark themes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Hsla, Image, ImageFormat, IntoElement, ObjectFit, Rems, RenderOnce, Rgba, Styled as _,
    StyledImage as _, Window, img, rgb,
};

const SYSTEM_LOGOS_ZST: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/assets/system_logos.zst"));

/// Keep in lockstep with `SYSTEM_LOGO_IDS` in `crates/ui/build.rs`.
const LOGO_IDS: &[&str] = &[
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

fn lookup(id: &str) -> Option<(usize, &'static str)> {
    LOGO_IDS
        .iter()
        .enumerate()
        .find(|(_, entry)| **entry == id)
        .map(|(idx, &entry)| (idx, entry))
}

fn hsla_to_rgb(color: Hsla) -> (u8, u8, u8) {
    let rgba: Rgba = color.into();
    let to_u8 = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    (to_u8(rgba.r), to_u8(rgba.g), to_u8(rgba.b))
}

/// Maximum distinct `(is_dark, rgb)` tint buckets retained simultaneously
/// (active theme ink + dark-glass cover overlay ink).
const MAX_LOGO_TINT_KEYS: usize = 2;

type LogoCache = Vec<(u32, HashMap<&'static str, Arc<Image>>)>;

/// Cache of tinted SVG images for up to [`MAX_LOGO_TINT_KEYS`] active ink keys.
/// Evicts the least-recently-used key when switching themes so memory stays
/// bounded while light themes mixing surface and dark-overlay logos never thrash.
static LOGO_CACHE: Mutex<LogoCache> = Mutex::new(Vec::new());
static ASPECT_CACHE: Mutex<Option<HashMap<&'static str, f32>>> = Mutex::new(None);

fn parse_viewbox_aspect(svg: &str) -> Option<f32> {
    let idx = svg.find("viewBox=")?;
    let rest = svg.get(idx + "viewBox=".len()..)?;
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = rest.get(1..)?;
    let end = inner.find(quote)?;
    let vals = inner.get(..end)?;
    let mut nums = vals
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok());
    let (_x, _y, w, h) = (nums.next()?, nums.next()?, nums.next()?, nums.next()?);
    (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some(w / h)
}

fn parse_hex_byte(s: &str) -> Option<u8> {
    u8::from_str_radix(s, 16).ok()
}

fn lift_dark_hex(hex6: &str, ink_hex: &str) -> Option<String> {
    let r = parse_hex_byte(hex6.get(0..2)?)? as f32 / 255.0;
    let g = parse_hex_byte(hex6.get(2..4)?)? as f32 / 255.0;
    let b = parse_hex_byte(hex6.get(4..6)?)? as f32 / 255.0;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luma >= 0.22 {
        return None;
    }
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let l = (max + min) * 0.5;
    let s = if delta < 1e-5 {
        0.0
    } else {
        delta / (1.0 - (2.0 * l - 1.0).abs())
    };
    if s < 0.18 {
        return Some(ink_hex.to_owned());
    }
    let h = if (max - r).abs() < 1e-5 {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() < 1e-5 {
        (((b - r) / delta) + 2.0) / 6.0
    } else {
        (((r - g) / delta) + 4.0) / 6.0
    };
    let lifted = gpui_kit::Hsla {
        h,
        s: s.clamp(0.65, 0.92),
        l: l.max(0.64),
        a: 1.0,
    };
    let (lr, lg, lb) = hsla_to_rgb(lifted);
    Some(format!("#{lr:02x}{lg:02x}{lb:02x}"))
}

/// Lift very dark hardcoded `fill:#RRGGBB` / `fill="#RRGGBB"` values on dark
/// themes while preserving `stroke:` outlines and SVG editor metadata.
fn lift_dark_svg_fills(svg: &str, ink_hex: &str) -> String {
    let bytes = svg.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut cursor = 0usize;
    let mut i = 0usize;
    while i + 4 <= len {
        let is_fill = bytes
            .get(i..i + 4)
            .is_some_and(|w| w.eq_ignore_ascii_case(b"fill"));
        let boundary_ok = i == 0
            || bytes
                .get(i - 1)
                .is_some_and(|b| !b.is_ascii_alphanumeric() && *b != b'-' && *b != b'_');
        if is_fill && boundary_ok {
            let mut j = i + 4;
            while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                j += 1;
            }
            if matches!(bytes.get(j), Some(b':' | b'=')) {
                j += 1;
                while bytes
                    .get(j)
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == b'"' || *b == b'\'')
                {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'#')
                    && let Some(hex6) = svg.get(j + 1..j + 7)
                    && hex6.bytes().all(|b| b.is_ascii_hexdigit())
                    && !bytes.get(j + 7).is_some_and(u8::is_ascii_hexdigit)
                {
                    if let Some(replacement) = lift_dark_hex(hex6, ink_hex) {
                        if let Some(prefix) = svg.get(cursor..j) {
                            out.push_str(prefix);
                        }
                        out.push_str(&replacement);
                        cursor = j + 7;
                    }
                    i = j + 7;
                    continue;
                }
            }
        }
        i += 1;
    }
    if let Some(tail) = svg.get(cursor..) {
        out.push_str(tail);
    }
    out
}

fn cache_key(ink: Hsla, is_dark: bool) -> (u32, u8, u8, u8) {
    let (r, g, b) = hsla_to_rgb(ink);
    let key = (u32::from(is_dark) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    (key, r, g, b)
}

fn system_image(
    idx: usize,
    id: &'static str,
    ink: Hsla,
    is_dark: bool,
    window: &mut Window,
    cx: &mut App,
) -> Arc<Image> {
    let (key, r, g, b) = cache_key(ink, is_dark);
    let (image, evicted) = {
        let mut guard = LOGO_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut evicted: Vec<HashMap<&'static str, Arc<Image>>> = Vec::new();
        let pos = if let Some(existing) = guard.iter().position(|(k, _)| *k == key) {
            let last = guard.len().saturating_sub(1);
            if existing != last {
                let entry = guard.remove(existing);
                guard.push(entry);
            }
            guard.len().saturating_sub(1)
        } else {
            while guard.len() >= MAX_LOGO_TINT_KEYS {
                evicted.push(guard.remove(0).1);
            }
            guard.push((key, HashMap::with_capacity(LOGO_IDS.len())));
            guard.len().saturating_sub(1)
        };
        let image = if let Some(cached) = guard.get(pos).and_then(|(_, map)| map.get(id)) {
            cached.clone()
        } else {
            let raw = cx
                .asset_source()
                .load(&format!("icons/systems/{id}.svg"))
                .ok()
                .flatten()
                .map(std::borrow::Cow::into_owned)
                .unwrap_or_else(|| {
                    crate::theme::unpack_zstd_bundle_at(SYSTEM_LOGOS_ZST, idx).unwrap_or_default()
                });
            let hex = format!("#{r:02x}{g:02x}{b:02x}");
            let bytes = match String::from_utf8(raw) {
                Ok(mut svg) => {
                    if svg.contains("currentColor") {
                        svg = svg.replace("currentColor", &hex);
                    }
                    if is_dark {
                        svg = lift_dark_svg_fills(&svg, &hex);
                    }
                    svg.into_bytes()
                }
                Err(e) => e.into_bytes(),
            };
            let image = Arc::new(Image::from_bytes(ImageFormat::Svg, bytes));
            if let Some((_, map)) = guard.get_mut(pos) {
                map.insert(id, image.clone());
            }
            image
        };
        (image, evicted)
    };
    for old_map in evicted {
        for (_, old) in old_map {
            crate::art::drop_image_asset(old, Some(window), cx);
        }
    }
    image
}

/// Remove every cached system logo from GPUI's global asset table.
pub fn clear_system_logo_cache(cx: &mut App) {
    let old = {
        let mut guard = LOGO_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::take(&mut *guard)
    };
    for (_, map) in old {
        for (_, img) in map {
            img.remove_asset(cx);
        }
    }
}

/// A console or platform logo rendered from `assets/brand/systems`.
#[derive(IntoElement)]
pub struct SystemLogo {
    idx: usize,
    id: &'static str,
    width: Rems,
    height: Rems,
    /// Render with light foreground ink and dark-fill lifting even in light
    /// themes, for dark-glass overlays on cover art and hero banners.
    pub on_dark_surface: bool,
    /// Optional corner radius applied directly to the rendered SVG image (for
    /// full-bleed square badges such as Switch and Switch 2).
    pub radius: Option<Rems>,
}

impl SystemLogo {
    /// Look up a bundled platform logo by its system id (`assets/engines/systems.json`).
    pub fn of(system_id: &str, width: Rems, height: Rems) -> Option<Self> {
        lookup(system_id).map(|(idx, id)| Self {
            idx,
            id,
            width,
            height,
            on_dark_surface: false,
            radius: None,
        })
    }

    /// All bundled system ids, for tests.
    pub fn all_ids() -> impl Iterator<Item = &'static str> {
        LOGO_IDS.iter().copied()
    }

    /// Intrinsic `width / height` aspect ratio parsed from the bundled SVG's
    /// `viewBox`, cached in memory so callers can size wide wordmarks without
    /// empty horizontal padding.
    pub fn aspect_ratio(system_id: &str) -> Option<f32> {
        let (idx, id) = lookup(system_id)?;
        let mut guard = ASPECT_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let map = guard.get_or_insert_with(|| HashMap::with_capacity(LOGO_IDS.len()));
        if let Some(&ratio) = map.get(id) {
            return Some(ratio);
        }
        let raw = crate::theme::unpack_zstd_bundle_at(SYSTEM_LOGOS_ZST, idx)?;
        let svg = std::str::from_utf8(&raw).ok()?;
        let ratio = parse_viewbox_aspect(svg)?;
        map.insert(id, ratio);
        Some(ratio)
    }

    /// Embedded raw SVG bytes for a bundled system id (`icons/systems/<id>.svg`).
    pub fn raw_svg(system_id: &str) -> Option<Vec<u8>> {
        let (idx, _) = lookup(system_id)?;
        crate::theme::unpack_zstd_bundle_at(SYSTEM_LOGOS_ZST, idx)
    }
}

impl RenderOnce for SystemLogo {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (ink, is_dark) = if self.on_dark_surface {
            (rgb(0xf1f3f5).into(), true)
        } else {
            let theme = cx.theme();
            (theme.foreground, theme.mode.is_dark())
        };
        let image = system_image(self.idx, self.id, ink, is_dark, window, cx);
        img(image)
            .w(self.width)
            .h(self.height)
            .when_some(self.radius, |el, r| el.rounded(r))
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
    }
}

#[cfg(test)]
#[path = "system_logo_tests.rs"]
mod tests;

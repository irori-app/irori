//! Bundled console and platform vector logos (`assets/brand/systems`, see
//! `NOTICE.md`). Monochrome dark lettering in each SVG uses `currentColor`
//! so marks stay legible across light and dark themes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Hsla, Image, ImageFormat, IntoElement, ObjectFit, Rems, RenderOnce, Rgba, Styled as _,
    StyledImage as _, Window, img,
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

type LogoCache = Option<(u32, HashMap<&'static str, Arc<Image>>)>;

/// Cache of tinted SVG images for the active theme foreground colour.
/// Cleared whenever the RGB key changes so memory stays bounded to `LOGO_IDS.len()`.
static LOGO_CACHE: Mutex<LogoCache> = Mutex::new(None);

fn system_image(
    idx: usize,
    id: &'static str,
    ink: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Arc<Image> {
    let (r, g, b) = hsla_to_rgb(ink);
    let key = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    let (image, evicted) = {
        let mut guard = LOGO_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let evicted = match guard.as_ref() {
            Some((cached_key, _)) if *cached_key == key => None,
            _ => guard.take().map(|(_, map)| map),
        };
        let (_, map) = guard.get_or_insert_with(|| (key, HashMap::with_capacity(LOGO_IDS.len())));
        let image = if let Some(cached) = map.get(id) {
            cached.clone()
        } else {
            let raw =
                crate::theme::unpack_zstd_bundle_at(SYSTEM_LOGOS_ZST, idx).unwrap_or_default();
            let bytes = match String::from_utf8(raw) {
                Ok(svg) if svg.contains("currentColor") => {
                    let hex = format!("#{r:02x}{g:02x}{b:02x}");
                    svg.replace("currentColor", &hex).into_bytes()
                }
                Ok(svg) => svg.into_bytes(),
                Err(e) => e.into_bytes(),
            };
            let image = Arc::new(Image::from_bytes(ImageFormat::Svg, bytes));
            map.insert(id, image.clone());
            image
        };
        (image, evicted)
    };
    if let Some(old_map) = evicted {
        for (_, old) in old_map {
            crate::art::drop_image_asset(old, Some(window), cx);
        }
    }
    image
}

/// Remove every cached system logo from GPUI's global asset table.
pub fn clear_system_logo_cache(cx: &mut App) {
    let old = LOGO_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    if let Some((_, map)) = old {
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
}

impl SystemLogo {
    /// Look up a bundled platform logo by its system id (`assets/engines/systems.json`).
    pub fn of(system_id: &str, width: Rems, height: Rems) -> Option<Self> {
        lookup(system_id).map(|(idx, id)| Self {
            idx,
            id,
            width,
            height,
        })
    }

    /// All bundled system ids, for tests.
    pub fn all_ids() -> impl Iterator<Item = &'static str> {
        LOGO_IDS.iter().copied()
    }
}

impl RenderOnce for SystemLogo {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let image = system_image(self.idx, self.id, cx.theme().foreground, window, cx);
        img(image)
            .w(self.width)
            .h(self.height)
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_logo_is_a_pure_vector_svg_with_viewbox_and_dimensions() {
        let svgs = crate::theme::unpack_zstd_bundle(SYSTEM_LOGOS_ZST)
            .expect("system logos bundle decompresses");
        assert_eq!(svgs.len(), LOGO_IDS.len());
        for (&id, raw) in LOGO_IDS.iter().zip(svgs.iter()) {
            let svg = std::str::from_utf8(raw).expect("UTF-8 SVG");
            assert!(svg.contains("<svg "), "{id}");
            assert!(svg.contains("viewBox="), "{id} missing viewBox");
            assert!(svg.contains("width=\""), "{id} missing width");
            assert!(svg.contains("height=\""), "{id} missing height");
            assert!(
                !svg.to_ascii_lowercase().contains("<image"),
                "{id} must not embed raster <image>"
            );
            assert!(
                !svg.to_ascii_lowercase().contains("<text"),
                "{id} must not depend on external fonts via <text>"
            );
        }
    }

    #[test]
    fn unknown_system_returns_none() {
        assert!(
            SystemLogo::of("unknown-console", gpui_kit::rems(8.), gpui_kit::rems(4.)).is_none()
        );
        assert!(SystemLogo::of("ps2", gpui_kit::rems(8.), gpui_kit::rems(4.)).is_some());
    }
}

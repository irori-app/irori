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

struct SystemSvg {
    id: &'static str,
    svg: &'static str,
}

macro_rules! sys_svg {
    ($id:literal, $file:literal) => {
        SystemSvg {
            id: $id,
            svg: include_str!(concat!("../../../../assets/brand/systems/", $file)),
        }
    };
}

const LOGOS: &[SystemSvg] = &[
    sys_svg!("32x", "32x.svg"),
    sys_svg!("3do", "3do.svg"),
    sys_svg!("3ds", "3ds.svg"),
    sys_svg!("amiga", "amiga.svg"),
    sys_svg!("amstradcpc", "amstradcpc.svg"),
    sys_svg!("apple2gs", "apple2gs.svg"),
    sys_svg!("arcade", "arcade.svg"),
    sys_svg!("atari2600", "atari2600.svg"),
    sys_svg!("atari5200", "atari5200.svg"),
    sys_svg!("atari7800", "atari7800.svg"),
    sys_svg!("atari800", "atari800.svg"),
    sys_svg!("atarist", "atarist.svg"),
    sys_svg!("c64", "c64.svg"),
    sys_svg!("cdi", "cdi.svg"),
    sys_svg!("coleco", "coleco.svg"),
    sys_svg!("doom", "doom.svg"),
    sys_svg!("dos", "dos.svg"),
    sys_svg!("dreamcast", "dreamcast.svg"),
    sys_svg!("dreamm", "dreamm.svg"),
    sys_svg!("gamecube", "gamecube.svg"),
    sys_svg!("gamegear", "gamegear.svg"),
    sys_svg!("gb", "gb.svg"),
    sys_svg!("gba", "gba.svg"),
    sys_svg!("gbc", "gbc.svg"),
    sys_svg!("genesis", "genesis.svg"),
    sys_svg!("if", "if.svg"),
    sys_svg!("intellivision", "intellivision.svg"),
    sys_svg!("jaguar", "jaguar.svg"),
    sys_svg!("lynx", "lynx.svg"),
    sys_svg!("msx", "msx.svg"),
    sys_svg!("n64", "n64.svg"),
    sys_svg!("naomi", "naomi.svg"),
    sys_svg!("nds", "nds.svg"),
    sys_svg!("neogeocd", "neogeocd.svg"),
    sys_svg!("nes", "nes.svg"),
    sys_svg!("ngp", "ngp.svg"),
    sys_svg!("odyssey2", "odyssey2.svg"),
    sys_svg!("pce", "pce.svg"),
    sys_svg!("pcecd", "pcecd.svg"),
    sys_svg!("pcfx", "pcfx.svg"),
    sys_svg!("pokemini", "pokemini.svg"),
    sys_svg!("ps2", "ps2.svg"),
    sys_svg!("ps3", "ps3.svg"),
    sys_svg!("ps4", "ps4.svg"),
    sys_svg!("ps5", "ps5.svg"),
    sys_svg!("psp", "psp.svg"),
    sys_svg!("psvita", "psvita.svg"),
    sys_svg!("psx", "psx.svg"),
    sys_svg!("saturn", "saturn.svg"),
    sys_svg!("scummvm", "scummvm.svg"),
    sys_svg!("segacd", "segacd.svg"),
    sys_svg!("sg1000", "sg1000.svg"),
    sys_svg!("sms", "sms.svg"),
    sys_svg!("snes", "snes.svg"),
    sys_svg!("switch", "switch.svg"),
    sys_svg!("switch2", "switch2.svg"),
    sys_svg!("vectrex", "vectrex.svg"),
    sys_svg!("virtualboy", "virtualboy.svg"),
    sys_svg!("wii", "wii.svg"),
    sys_svg!("wiiu", "wiiu.svg"),
    sys_svg!("win3x", "win3x.svg"),
    sys_svg!("win9x", "win9x.svg"),
    sys_svg!("wonderswan", "wonderswan.svg"),
    sys_svg!("x68000", "x68000.svg"),
    sys_svg!("xbox", "xbox.svg"),
    sys_svg!("xbox360", "xbox360.svg"),
    sys_svg!("zxspectrum", "zxspectrum.svg"),
];

fn lookup(id: &str) -> Option<&'static SystemSvg> {
    LOGOS.iter().find(|entry| entry.id == id)
}

fn hsla_to_rgb(color: Hsla) -> (u8, u8, u8) {
    let rgba: Rgba = color.into();
    let to_u8 = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    (to_u8(rgba.r), to_u8(rgba.g), to_u8(rgba.b))
}

type LogoCache = Option<(u32, HashMap<&'static str, Arc<Image>>)>;

/// Cache of tinted SVG images for the active theme foreground colour.
/// Cleared whenever the RGB key changes so memory stays bounded to `LOGOS.len()`.
static LOGO_CACHE: Mutex<LogoCache> = Mutex::new(None);

fn system_image(
    entry: &'static SystemSvg,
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
        let (_, map) = guard.get_or_insert_with(|| (key, HashMap::with_capacity(LOGOS.len())));
        let image = if let Some(cached) = map.get(entry.id) {
            cached.clone()
        } else {
            let hex = format!("#{r:02x}{g:02x}{b:02x}");
            let bytes = if entry.svg.contains("currentColor") {
                entry.svg.replace("currentColor", &hex).into_bytes()
            } else {
                entry.svg.as_bytes().to_vec()
            };
            let image = Arc::new(Image::from_bytes(ImageFormat::Svg, bytes));
            map.insert(entry.id, image.clone());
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
    entry: &'static SystemSvg,
    width: Rems,
    height: Rems,
}

impl SystemLogo {
    /// Look up a bundled platform logo by its system id (`assets/engines/systems.json`).
    pub fn of(system_id: &str, width: Rems, height: Rems) -> Option<Self> {
        lookup(system_id).map(|entry| Self {
            entry,
            width,
            height,
        })
    }

    /// All bundled system ids, for tests.
    pub fn all_ids() -> impl Iterator<Item = &'static str> {
        LOGOS.iter().map(|entry| entry.id)
    }
}

impl RenderOnce for SystemLogo {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let image = system_image(self.entry, cx.theme().foreground, window, cx);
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
        for entry in LOGOS {
            assert!(entry.svg.contains("<svg "), "{}", entry.id);
            assert!(
                entry.svg.contains("viewBox="),
                "{} missing viewBox",
                entry.id
            );
            assert!(entry.svg.contains("width=\""), "{} missing width", entry.id);
            assert!(
                entry.svg.contains("height=\""),
                "{} missing height",
                entry.id
            );
            assert!(
                !entry.svg.to_ascii_lowercase().contains("<image"),
                "{} must not embed raster <image>",
                entry.id
            );
            assert!(
                !entry.svg.to_ascii_lowercase().contains("<text"),
                "{} must not depend on external fonts via <text>",
                entry.id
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

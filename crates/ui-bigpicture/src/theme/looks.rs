//! 1-click neutral Big Picture Looks: curated combinations of layout, cover
//! shape, color scheme, dynamic artwork accent, cover expansion, and UI sound
//! style that apply cleanly without touching user wallpapers or ambient music.

use gpui_kit::{Hsla, SharedString};
use irori_settings_schema::big_picture_prefs::NavSounds;
use irori_ui::i18n::t;

use crate::backdrop_style::BackdropBlur;
use crate::layout::HomeLayout;
use crate::theme::{CoverShape, Rgb};

/// A curated 1-click Appearance preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookPreset {
    pub id: &'static str,
    pub label_key: &'static str,
    pub desc_key: &'static str,
    pub layout: HomeLayout,
    pub cover_shape: CoverShape,
    pub theme_id: &'static str,
    pub auto_accent: bool,
    pub expand_focused_cover: bool,
    pub backdrop: &'static str,
    pub backdrop_blur: BackdropBlur,
    pub backdrop_opacity: Option<u8>,
    pub nav_sounds: NavSounds,
    pub preview_tint: Option<Rgb>,
    pub preview_accent: Option<Rgb>,
}

impl LookPreset {
    pub const ALL: [Self; 8] = [
        Self {
            id: "cinema",
            label_key: "bigpicture.look.cinema",
            desc_key: "bigpicture.look.cinema_desc",
            layout: HomeLayout::Cinema,
            cover_shape: CoverShape::Landscape,
            theme_id: "noir",
            auto_accent: true,
            expand_focused_cover: false,
            backdrop: "art",
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            nav_sounds: NavSounds::Soft,
            preview_tint: Some(Rgb([0x0a, 0x0b, 0x10])),
            preview_accent: Some(Rgb([0xff, 0x7b, 0x3b])),
        },
        Self {
            id: "showcase",
            label_key: "bigpicture.look.showcase",
            desc_key: "bigpicture.look.showcase_desc",
            layout: HomeLayout::Showcase,
            cover_shape: CoverShape::Landscape,
            theme_id: "noir",
            auto_accent: true,
            expand_focused_cover: false,
            backdrop: "art",
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            nav_sounds: NavSounds::Soft,
            preview_tint: Some(Rgb([0x0b, 0x10, 0x1a])),
            preview_accent: Some(Rgb([0x5a, 0xc8, 0xfa])),
        },
        Self {
            id: "dock",
            label_key: "bigpicture.look.dock",
            desc_key: "bigpicture.look.dock_desc",
            layout: HomeLayout::Dock,
            cover_shape: CoverShape::Square,
            theme_id: "glacier",
            auto_accent: true,
            expand_focused_cover: false,
            backdrop: "art",
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            nav_sounds: NavSounds::Soft,
            preview_tint: Some(Rgb([0x0f, 0x17, 0x22])),
            preview_accent: Some(Rgb([0x4c, 0xc9, 0xf0])),
        },
        Self {
            id: "crossbar",
            label_key: "bigpicture.look.crossbar",
            desc_key: "bigpicture.look.crossbar_desc",
            layout: HomeLayout::Crossbar,
            cover_shape: CoverShape::Portrait,
            theme_id: "noir",
            auto_accent: true,
            expand_focused_cover: false,
            backdrop: "art",
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            nav_sounds: NavSounds::Classic,
            preview_tint: Some(Rgb([0x0c, 0x0f, 0x18])),
            preview_accent: Some(Rgb([0x93, 0xc5, 0xfd])),
        },
        Self {
            id: "tiles",
            label_key: "bigpicture.look.tiles",
            desc_key: "bigpicture.look.tiles_desc",
            layout: HomeLayout::Tiles,
            cover_shape: CoverShape::Landscape,
            theme_id: "irori",
            auto_accent: false,
            expand_focused_cover: false,
            backdrop: "art",
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            nav_sounds: NavSounds::Soft,
            preview_tint: None,
            preview_accent: Some(Rgb([0x22, 0xc5, 0x5e])),
        },
        Self {
            id: "console",
            label_key: "bigpicture.look.console",
            desc_key: "bigpicture.look.console_desc",
            layout: HomeLayout::Shelves,
            cover_shape: CoverShape::Portrait,
            theme_id: "irori",
            auto_accent: true,
            expand_focused_cover: true,
            backdrop: "art",
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            nav_sounds: NavSounds::Soft,
            preview_tint: None,
            preview_accent: Some(Rgb([0x63, 0x9b, 0xff])),
        },
        Self {
            id: "retro",
            label_key: "bigpicture.look.retro",
            desc_key: "bigpicture.look.retro_desc",
            layout: HomeLayout::Shelves,
            cover_shape: CoverShape::Auto,
            theme_id: "hearth",
            auto_accent: false,
            expand_focused_cover: false,
            backdrop: "art",
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            nav_sounds: NavSounds::Classic,
            preview_tint: Some(Rgb([0x16, 0x11, 0x0e])),
            preview_accent: Some(Rgb([0xe6, 0x93, 0x45])),
        },
        Self {
            id: "handheld",
            label_key: "bigpicture.look.handheld",
            desc_key: "bigpicture.look.handheld_desc",
            layout: HomeLayout::Compact,
            cover_shape: CoverShape::Portrait,
            theme_id: "glacier",
            auto_accent: false,
            expand_focused_cover: false,
            backdrop: "art",
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            nav_sounds: NavSounds::Soft,
            preview_tint: Some(Rgb([0x0d, 0x15, 0x1d])),
            preview_accent: Some(Rgb([0x5a, 0xc8, 0xfa])),
        },
    ];

    pub fn label(self) -> SharedString {
        t(self.label_key)
    }

    pub fn description(self) -> SharedString {
        t(self.desc_key)
    }

    pub fn wireframe_id(self) -> &'static str {
        match self.id {
            "console" => "shelves_hero",
            "retro" => "shelves_retro",
            _ => self.layout.id(),
        }
    }

    pub fn tint_hsla(self) -> Option<Hsla> {
        self.preview_tint.map(Rgb::hsla)
    }

    pub fn accent_hsla(self) -> Option<Hsla> {
        self.preview_accent.map(Rgb::hsla)
    }
}

/// Accent colour choices offered in the Appearance picker: colour scheme
/// default (`None`) followed by twelve evenly spaced hues around the colour
/// wheel.
pub fn accent_options() -> Vec<Option<Rgb>> {
    std::iter::once(None)
        .chain((0..12).map(|i| Some(Rgb::from_hsl(i as f32 * 30.0 + 10.0, 0.85, 0.6))))
        .collect()
}

/// Synthesize a crisp accent RGB from a 0..360 degree hue for the Hue slider.
pub fn accent_from_hue(hue_deg: u16) -> Rgb {
    Rgb::from_hsl((hue_deg % 360) as f32, 0.85, 0.6)
}

/// Extract the closest integer hue (0..359) from an existing accent RGB.
pub fn hue_from_rgb(rgb: Rgb) -> u16 {
    ((rgb.hsla().h * 360.0).round() as i32).rem_euclid(360) as u16
}

/// Human-readable label for a Big Picture [`CoverShape`].
pub fn cover_shape_label(shape: CoverShape) -> SharedString {
    t(match shape {
        CoverShape::Auto => "bigpicture.cover_shape.auto",
        CoverShape::Portrait => "bigpicture.cover_shape.portrait",
        CoverShape::Square => "bigpicture.cover_shape.square",
        CoverShape::Landscape => "bigpicture.cover_shape.landscape",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::gallery;

    #[test]
    fn every_look_preset_references_valid_builtin_theme_and_visible_layout() {
        for preset in LookPreset::ALL {
            assert!(
                gallery::get(preset.theme_id).is_some(),
                "missing builtin theme {}",
                preset.theme_id
            );
            assert!(
                HomeLayout::VISIBLE.contains(&preset.layout),
                "layout {:?} not visible",
                preset.layout
            );
        }
    }
}

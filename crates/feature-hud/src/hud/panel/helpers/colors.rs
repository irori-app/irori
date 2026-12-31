//! Performance HUD configurable color slot metadata and accessors.

use gpui_kit::SharedString;
use irori_settings_schema::ThemeHudColors;
use irori_ui::i18n::t;

use super::chips::metric_tip;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorSlot {
    Background = 0,
    Text = 1,
    Gpu = 2,
    Cpu = 3,
    Vram = 4,
    Ram = 5,
    Engine = 6,
    Frametime = 7,
    Battery = 8,
    Wine = 9,
}

pub(in crate::hud::panel) const COLOR_SLOTS: [ColorSlot; 10] = [
    ColorSlot::Background,
    ColorSlot::Text,
    ColorSlot::Gpu,
    ColorSlot::Cpu,
    ColorSlot::Vram,
    ColorSlot::Ram,
    ColorSlot::Engine,
    ColorSlot::Frametime,
    ColorSlot::Battery,
    ColorSlot::Wine,
];

const SLUG_FALLBACK: [(&str, &str); 10] = [
    ("background", "020202"),
    ("text", "FFFFFF"),
    ("gpu", "2E9762"),
    ("cpu", "2E97CB"),
    ("vram", "AD64C1"),
    ("ram", "C26693"),
    ("engine", "EB5B5B"),
    ("frametime", "00FF00"),
    ("battery", "FF9078"),
    ("wine", "EB5B5B"),
];

const LABEL_TIP_KEYS: [(&str, &str); 10] = [
    (
        "settings.hud.color.background",
        "settings.hud.color.tip.background",
    ),
    ("settings.hud.color.text", "settings.hud.color.tip.text"),
    ("settings.hud.color.gpu", "settings.hud.color.tip.gpu"),
    ("settings.hud.color.cpu", "settings.hud.color.tip.cpu"),
    ("settings.hud.color.vram", "settings.hud.color.tip.vram"),
    ("settings.hud.color.ram", "settings.hud.color.tip.ram"),
    ("settings.hud.color.engine", "settings.hud.color.tip.engine"),
    (
        "settings.hud.color.frametime",
        "settings.hud.color.tip.frametime",
    ),
    (
        "settings.hud.color.battery",
        "settings.hud.color.tip.battery",
    ),
    ("settings.hud.color.wine", "settings.hud.color.tip.wine"),
];

impl ColorSlot {
    pub(in crate::hud::panel) fn dom_id(self, infix: &str) -> SharedString {
        SharedString::from(format!(
            "hud-color-{infix}{}",
            SLUG_FALLBACK[self as usize].0
        ))
    }

    pub(in crate::hud::panel) fn label(self) -> SharedString {
        t(LABEL_TIP_KEYS[self as usize].0)
    }

    pub(in crate::hud::panel) fn tip(self) -> SharedString {
        metric_tip(
            LABEL_TIP_KEYS[self as usize].1,
            "settings.hud.color.pick_tooltip",
        )
    }

    pub(crate) const fn fallback(self) -> &'static str {
        SLUG_FALLBACK[self as usize].1
    }

    pub(in crate::hud::panel) fn get(self, c: &ThemeHudColors) -> &str {
        match self {
            Self::Background => &c.background_color,
            Self::Text => &c.text_color,
            Self::Gpu => &c.gpu_color,
            Self::Cpu => &c.cpu_color,
            Self::Vram => &c.vram_color,
            Self::Ram => &c.ram_color,
            Self::Engine => &c.engine_color,
            Self::Frametime => &c.frametime_color,
            Self::Battery => &c.battery_color,
            Self::Wine => &c.accent_color,
        }
    }

    pub(in crate::hud::panel) fn set(self, c: &mut ThemeHudColors, value: String) {
        *match self {
            Self::Background => &mut c.background_color,
            Self::Text => &mut c.text_color,
            Self::Gpu => &mut c.gpu_color,
            Self::Cpu => &mut c.cpu_color,
            Self::Vram => &mut c.vram_color,
            Self::Ram => &mut c.ram_color,
            Self::Engine => &mut c.engine_color,
            Self::Frametime => &mut c.frametime_color,
            Self::Battery => &mut c.battery_color,
            Self::Wine => &mut c.accent_color,
        } = value;
    }
}

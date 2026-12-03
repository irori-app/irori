//! Performance HUD configurable color slot metadata and accessors.

use irori_core::ThemeHudColors;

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
    Io = 8,
    Battery = 9,
    Accent = 10,
}

pub(in crate::hud::panel) const COLOR_SLOTS: [ColorSlot; 11] = [
    ColorSlot::Background,
    ColorSlot::Text,
    ColorSlot::Gpu,
    ColorSlot::Cpu,
    ColorSlot::Vram,
    ColorSlot::Ram,
    ColorSlot::Engine,
    ColorSlot::Frametime,
    ColorSlot::Io,
    ColorSlot::Battery,
    ColorSlot::Accent,
];

impl ColorSlot {
    pub(in crate::hud::panel) const fn id(self) -> &'static str {
        match self {
            Self::Background => "hud-color-background",
            Self::Text => "hud-color-text",
            Self::Gpu => "hud-color-gpu",
            Self::Cpu => "hud-color-cpu",
            Self::Vram => "hud-color-vram",
            Self::Ram => "hud-color-ram",
            Self::Engine => "hud-color-engine",
            Self::Frametime => "hud-color-frametime",
            Self::Io => "hud-color-io",
            Self::Battery => "hud-color-battery",
            Self::Accent => "hud-color-accent",
        }
    }

    pub(in crate::hud::panel) const fn popover_id(self) -> &'static str {
        match self {
            Self::Background => "hud-color-popover-background",
            Self::Text => "hud-color-popover-text",
            Self::Gpu => "hud-color-popover-gpu",
            Self::Cpu => "hud-color-popover-cpu",
            Self::Vram => "hud-color-popover-vram",
            Self::Ram => "hud-color-popover-ram",
            Self::Engine => "hud-color-popover-engine",
            Self::Frametime => "hud-color-popover-frametime",
            Self::Io => "hud-color-popover-io",
            Self::Battery => "hud-color-popover-battery",
            Self::Accent => "hud-color-popover-accent",
        }
    }

    pub(in crate::hud::panel) const fn trigger_id(self) -> &'static str {
        match self {
            Self::Background => "hud-color-trigger-background",
            Self::Text => "hud-color-trigger-text",
            Self::Gpu => "hud-color-trigger-gpu",
            Self::Cpu => "hud-color-trigger-cpu",
            Self::Vram => "hud-color-trigger-vram",
            Self::Ram => "hud-color-trigger-ram",
            Self::Engine => "hud-color-trigger-engine",
            Self::Frametime => "hud-color-trigger-frametime",
            Self::Io => "hud-color-trigger-io",
            Self::Battery => "hud-color-trigger-battery",
            Self::Accent => "hud-color-trigger-accent",
        }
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
            Self::Io => &c.io_color,
            Self::Battery => &c.battery_color,
            Self::Accent => &c.accent_color,
        }
    }

    pub(in crate::hud::panel) fn set(self, c: &mut ThemeHudColors, value: String) {
        match self {
            Self::Background => c.background_color = value,
            Self::Text => c.text_color = value,
            Self::Gpu => c.gpu_color = value,
            Self::Cpu => c.cpu_color = value,
            Self::Vram => c.vram_color = value,
            Self::Ram => c.ram_color = value,
            Self::Engine => c.engine_color = value,
            Self::Frametime => c.frametime_color = value,
            Self::Io => c.io_color = value,
            Self::Battery => c.battery_color = value,
            Self::Accent => c.accent_color = value,
        }
    }

    pub(crate) fn fallback(self) -> &'static str {
        match self {
            Self::Background => "020202",
            Self::Text => "FFFFFF",
            Self::Gpu => "2E9762",
            Self::Cpu => "2E97CB",
            Self::Vram => "AD64C1",
            Self::Ram => "C26693",
            Self::Engine => "EB5B5B",
            Self::Frametime => "00FF00",
            Self::Io => "A491D3",
            Self::Battery => "FF9078",
            Self::Accent => "EB5B5B",
        }
    }
}

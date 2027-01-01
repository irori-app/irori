//! Shared by the settings cards and by the visual editor.
use crate::host::surface::{hairline_color, hairline_strong};
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement as _, ParentElement as _, Rgba, Styled as _, div, rems,
};
use irori_packs::{ThemeSeed, parse_hex_rgba};

/// 4-color `ThemeSeed` swatch palette ready for GPUI rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeedSwatchColors {
    pub background: Hsla,
    pub surface: Hsla,
    pub foreground: Hsla,
    pub accent: Hsla,
}

pub fn parse_seed_hex(raw: &str) -> Option<Hsla> {
    let (r, g, b, a) = parse_hex_rgba(raw).ok()?;
    Some(
        Rgba {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: f32::from(a) / 255.0,
        }
        .into(),
    )
}

/// Convert a [`ThemeSeed`] into 4 GPUI `Hsla` swatch colors.
pub fn seed_swatch_colors(seed: &ThemeSeed) -> Option<SeedSwatchColors> {
    Some(SeedSwatchColors {
        background: parse_seed_hex(&seed.background)?,
        surface: parse_seed_hex(&seed.surface)?,
        foreground: parse_seed_hex(&seed.foreground)?,
        accent: parse_seed_hex(&seed.accent)?,
    })
}

/// Render a 4-color `ThemeSeed` swatch pill (`rounded_full()` + `hairline()`).
pub fn render_seed_swatch(colors: SeedSwatchColors, dot_rem: f32, cx: &App) -> AnyElement {
    let border = hairline_strong(cx);
    let dot = |color: Hsla| {
        div()
            .size(rems(dot_rem))
            .rounded_full()
            .border_1()
            .border_color(border)
            .bg(color)
            .flex_shrink_0()
    };
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_1p5()
        .py_0p5()
        .rounded_full()
        .bg(cx.theme().background)
        .border_1()
        .border_color(hairline_color(cx))
        .child(dot(colors.background))
        .child(dot(colors.surface))
        .child(dot(colors.foreground))
        .child(dot(colors.accent))
        .into_any_element()
}

pub const COLORS: [&str; 12] = [
    "#FF7847", "#E44C64", "#DC76C6", "#AB83FF", "#788EFF", "#46B7F0", "#4DDACB", "#87CA65",
    "#FFCC5B", "#FFFFFF", "#939AA3", "#171822",
];

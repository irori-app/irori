//! Compact alternatives that share their order with D-pad edits and existing pickers.
use super::{Colors, SAMPLE_RATES};
use crate::types::{hud_position_label, hud_preset_label};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_settings_schema::{
    HudColorPalette, HudPosition, HudPreset, MangoHudProfile, ThemeHudColors,
};
use irori_ui::theme::theme_hud_colors;
use irori_ui_dialogs::perf::{
    perf_domain::{HUD_POSITIONS_SIX, HUD_PRESETS_ALL, step_slice},
    resolve_palette_colors,
};

// Persisted MangoHud RGB values, independent of the launcher's current theme.
const INKS: [&str; 4] = ["FFFFFF", "FFCF69", "7FF7C9", "8AD6FF"];
pub(super) fn hex_color(value: &str) -> Hsla {
    u32::from_str_radix(value, 16)
        .map(|rgb| gpui_kit::rgb(rgb).into())
        .unwrap_or_else(|_| gpui_kit::white())
}

pub(super) fn palette(p: &MangoHudProfile, cx: &App) -> ThemeHudColors {
    let theme =
        (p.palette == HudColorPalette::SyncIroriTheme).then(|| theme_hud_colors(cx.theme()));
    resolve_palette_colors(p, theme.as_ref()).unwrap_or_default()
}

pub fn text_color(p: &MangoHudProfile, cx: &App) -> String {
    palette(p, cx).text_color
}

fn ink_index(hex: &str) -> Option<usize> {
    INKS.iter().position(|s| s.eq_ignore_ascii_case(hex))
}

/// Materialize a linked palette only on edit. Preserve every other color and metric.
pub fn edit_text_color(
    p: &MangoHudProfile,
    step: isize,
    cx: &App,
) -> impl FnOnce(&mut MangoHudProfile) + Send + use<> {
    let colors = palette(p, cx);
    move |profile| set_ink(profile, colors, step)
}

fn set_ink(p: &mut MangoHudProfile, mut colors: ThemeHudColors, step: isize) {
    let current = ink_index(&colors.text_color)
        .and_then(|ix| INKS.get(ix))
        .copied();
    colors.text_color = match current {
        Some(now) => step_slice(&INKS, now, step),
        None => step_slice(&INKS, "FFFFFF", if step > 0 { step - 1 } else { step }),
    }
    .into();
    p.palette = HudColorPalette::Custom;
    p.custom_colors = colors;
}

pub enum QuickChoice {
    Model(&'static str),
    Preset(HudPreset),
    Ink(String),
    Position(HudPosition),
    Base(u32),
    Multiplier(u8, &'static [u8]),
}

enum OptionFace {
    Icon(IconName),
    Ink(Hsla),
    Position(HudPosition),
    Value,
}

impl QuickChoice {
    pub fn render(
        self,
        c: Colors,
        change: impl Fn(&isize, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let (name, active, values): (&str, Option<usize>, Vec<(SharedString, OptionFace)>) =
            match self {
                Self::Model(model) => (
                    "model",
                    super::LSFG_MODELS.iter().position(|s| *s == model),
                    super::LSFG_MODELS
                        .iter()
                        .map(|s| {
                            let label = s
                                .strip_prefix("lsfg-")
                                .map(SharedString::new_static)
                                .unwrap_or_else(|| super::lsfg_model_label(s));
                            (label, OptionFace::Value)
                        })
                        .collect(),
                ),
                Self::Preset(preset) => (
                    "style",
                    HUD_PRESETS_ALL.iter().position(|p| *p == preset),
                    HUD_PRESETS_ALL
                        .iter()
                        .map(|&p| {
                            let icon = match p {
                                HudPreset::MinimalFps => IconName::Gauge,
                                HudPreset::HorizontalCompact => IconName::Monitor,
                                HudPreset::BalancedGaming => IconName::Cpu,
                                HudPreset::FullDiagnostics => IconName::ChartColumn,
                                HudPreset::Custom => IconName::SlidersHorizontal,
                                HudPreset::CustomHorizontal => IconName::LayoutGrid,
                            };
                            (hud_preset_label(p), OptionFace::Icon(icon))
                        })
                        .collect(),
                ),
                Self::Ink(hex) => (
                    "ink",
                    ink_index(&hex),
                    INKS.iter()
                        .map(|v| (format!("#{v}").into(), OptionFace::Ink(hex_color(v))))
                        .collect(),
                ),
                Self::Position(pos) => (
                    "pos",
                    HUD_POSITIONS_SIX.iter().position(|p| *p == pos),
                    HUD_POSITIONS_SIX
                        .iter()
                        .map(|&p| (hud_position_label(p), OptionFace::Position(p)))
                        .collect(),
                ),
                Self::Base(base) => (
                    "sample",
                    SAMPLE_RATES.iter().position(|f| *f == base),
                    SAMPLE_RATES
                        .iter()
                        .map(|v| (v.to_string().into(), OptionFace::Value))
                        .collect(),
                ),
                Self::Multiplier(m, slots) => (
                    "mult",
                    slots.iter().position(|s| *s == m),
                    slots
                        .iter()
                        .map(|v| (format!("{v}×").into(), OptionFace::Value))
                        .collect(),
                ),
            };
        let change = std::rc::Rc::new(change);
        let from = active.map_or(if name == "ink" { -1 } else { 0 }, |i| i as isize);
        h_flex()
            .flex_shrink_0()
            .gap_0p5()
            .rounded_full()
            .bg(c.background.opacity(0.6))
            .p_0p5()
            .children(values.into_iter().enumerate().map(|(i, (label, face))| {
                let selected = Some(i) == active;
                let fg = if selected {
                    c.primary_foreground
                } else {
                    c.foreground
                };
                let change = change.clone();
                let body = match face {
                    OptionFace::Icon(icon) => Icon::new(icon)
                        .size(rems(1.1))
                        .text_color(fg)
                        .into_any_element(),
                    OptionFace::Ink(color) => div()
                        .rounded_full()
                        .size(rems(1.1))
                        .bg(color)
                        .border_1()
                        .border_color(fg.opacity(0.6))
                        .into_any_element(),
                    OptionFace::Position(pos) => div()
                        .flex()
                        .w(rems(1.24))
                        .h(rems(0.88))
                        .border_1()
                        .border_color(fg)
                        .rounded(rems(0.15))
                        .p(rems(0.08))
                        .map(|d| match pos {
                            HudPosition::TopLeft => d,
                            HudPosition::TopCenter => d.justify_center(),
                            HudPosition::TopRight => d.justify_end(),
                            HudPosition::BottomLeft => d.items_end(),
                            HudPosition::BottomCenter => d.items_end().justify_center(),
                            HudPosition::BottomRight => d.items_end().justify_end(),
                            _ => d.items_center(),
                        })
                        .child(div().w(rems(0.42)).h(rems(0.28)).bg(fg))
                        .into_any_element(),
                    OptionFace::Value => div()
                        .text_size(rems(0.8125))
                        .font_bold()
                        .text_color(fg)
                        .child(label.clone())
                        .into_any_element(),
                };
                h_flex()
                    .id(SharedString::from(format!("bp-quick-{name}-{i}")))
                    .role(Role::Button)
                    .debug_selector(move || format!("bp-quick-{name}-{i}"))
                    .aria_label(label)
                    .aria_selected(selected)
                    .min_w(rems(2.))
                    .h(rems(2.))
                    .px_1()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(c.primary))
                    .when(!selected, |d| {
                        d.hover(move |s| s.bg(c.foreground.opacity(0.12)))
                    })
                    .child(body)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        if !selected {
                            change(&(i as isize - from), window, cx);
                        }
                    })
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ink_from_a_custom_value_preserves_other_channels() {
        let mut p = MangoHudProfile::default();
        let original = ThemeHudColors {
            text_color: "123456".into(),
            gpu_color: "654321".into(),
            ..Default::default()
        };
        set_ink(&mut p, original, 1);
        assert_eq!(p.palette, HudColorPalette::Custom);
        assert_eq!(p.custom_colors.text_color, "FFFFFF");
        assert_eq!(p.custom_colors.gpu_color, "654321");
        let existing = p.custom_colors.clone();
        set_ink(&mut p, existing, -1);
        assert_eq!(p.custom_colors.text_color, "8AD6FF");
    }
}

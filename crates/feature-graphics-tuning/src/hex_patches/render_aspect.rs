//! On-demand aspect ratio / ultrawide hex encoder panel for `HexPatchesPanel`.

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, rems,
};
use irori_services_media_tuning::hex_patch::AspectBase;
use irori_ui::UiColors;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hover_wash;

use irori_ui::settings_widgets::{CAPSULE_RADIUS, capsule_input_shell};

use super::{AspectPreset, HexPatchesPanel, aspect_base_label};

const FIXED_PRESETS: [(u32, u32, AspectPreset, &str); 4] = [
    (3440, 1440, AspectPreset::Uw21x9_1440, "21:9 (3440×1440)"),
    (2560, 1080, AspectPreset::Uw21x9_1080, "21:9 (2560×1080)"),
    (5120, 1440, AspectPreset::Suw32x9, "32:9 (5120×1440)"),
    (1280, 800, AspectPreset::Deck16x10, "16:10 (1280×800)"),
];

fn aspect_chip(
    id: ElementId,
    label: SharedString,
    selected: bool,
    (active_fg, hover_bg): (Hsla, Hsla),
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .id(id)
        .keyboard_focusable(cx)
        .px_2p5()
        .py_1()
        .rounded_full()
        .border_1()
        .text_xs()
        .cursor_pointer()
        .when(selected, |d| {
            d.bg(c.primary.opacity(0.16))
                .border_color(c.primary)
                .text_color(active_fg)
                .font_semibold()
        })
        .when(!selected, |d| {
            d.bg(c.secondary)
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
        })
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

fn dim_input(state: &Entity<InputState>, mono: SharedString, cx: &App) -> AnyElement {
    capsule_input_shell(cx)
        .w(rems(6.5))
        .child(
            Input::new(state)
                .appearance(false)
                .small()
                .font_family(mono),
        )
        .into_any_element()
}

impl HexPatchesPanel {
    pub(super) fn render_aspect_helper(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let hover_bg = hover_wash(cx);
        let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);

        let mut res_presets: Vec<(AspectPreset, SharedString)> = Vec::new();
        if let Some((dw, dh)) = self.detected_display {
            res_presets.push((
                AspectPreset::Detected,
                t_args(
                    "settings.hex.aspect.detected",
                    &[("width", &dw.to_string()), ("height", &dh.to_string())],
                ),
            ));
        }
        for (w, h, preset, label) in FIXED_PRESETS {
            if self.detected_display != Some((w, h)) {
                res_presets.push((preset, label.into()));
            }
        }
        res_presets.push((AspectPreset::Custom, t("settings.hex.aspect.custom")));

        let res_chips = res_presets
            .into_iter()
            .enumerate()
            .map(|(ix, (preset, label))| {
                aspect_chip(
                    ElementId::Name(format!("hex-aspect-res-{ix}").into()),
                    label,
                    self.aspect_preset == preset,
                    (active_fg, hover_bg),
                    cx.listener(move |this, _, _, cx| {
                        this.aspect_preset = preset;
                        cx.notify();
                    }),
                    cx,
                )
            });

        let base_chips = AspectBase::ALL
            .iter()
            .copied()
            .enumerate()
            .map(|(ix, base)| {
                aspect_chip(
                    ElementId::Name(format!("hex-aspect-base-{ix}").into()),
                    aspect_base_label(base).into(),
                    self.aspect_base == base,
                    (active_fg, hover_bg),
                    cx.listener(move |this, _, _, cx| {
                        this.aspect_base = base;
                        cx.notify();
                    }),
                    cx,
                )
            });

        let find_hex = self.aspect_base.find_hex();
        let rep_hex = self
            .aspect_target_resolution(cx)
            .and_then(|(w, h)| self.aspect_base.replace_hex(w, h).ok());
        let fill_label = if self.selected_target.is_some() {
            t("settings.hex.aspect.fill_scan")
        } else {
            t("settings.hex.aspect.fill")
        };

        v_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .bg(c.bg.opacity(0.65))
            .border_t_1()
            .border_color(c.hairline)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(c.muted)
                            .child(t("settings.hex.aspect.resolution")),
                    )
                    .child(h_flex().w_full().flex_wrap().gap_1p5().children(res_chips))
                    .when(self.aspect_preset == AspectPreset::Custom, |col| {
                        col.child(
                            h_flex()
                                .pt_1()
                                .items_center()
                                .gap_2()
                                .child(dim_input(&self.custom_w_input, mono_font.clone(), cx))
                                .child(div().text_xs().text_color(c.muted).child("×"))
                                .child(dim_input(&self.custom_h_input, mono_font.clone(), cx)),
                        )
                    }),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(c.muted)
                            .child(t("settings.hex.aspect.source")),
                    )
                    .child(h_flex().w_full().flex_wrap().gap_1p5().children(base_chips)),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_family(mono_font)
                            .child(div().text_color(c.fg).child(find_hex))
                            .child(div().text_color(c.muted).child("→"))
                            .child(
                                div()
                                    .font_semibold()
                                    .text_color(active_fg)
                                    .child(rep_hex.as_deref().unwrap_or("...").to_string()),
                            ),
                    )
                    .child(
                        Button::new("hex-aspect-fill")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(fill_label)
                            .disabled(rep_hex.is_none() || self.busy.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.fill_aspect_and_scan(window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }
}

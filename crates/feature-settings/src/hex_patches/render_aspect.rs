//! On-demand aspect ratio / ultrawide hex encoder panel for `HexPatchesPanel`.

use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::hex_patch::AspectBase;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hover_wash};

use crate::widgets::{CAPSULE_RADIUS, capsule_input_shell};

use super::{AspectPreset, HexPatchesPanel, aspect_base_label};

impl HexPatchesPanel {
    pub(super) fn render_aspect_helper(&self, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, primary, fg, bg, secondary, mono_font) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.primary,
                th.foreground,
                th.background,
                th.secondary,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let hover_bg = hover_wash(cx);
        let active_fg = legible(primary, &[bg, secondary], TEXT_CONTRAST, cx);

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
        if self.detected_display != Some((3440, 1440)) {
            res_presets.push((AspectPreset::Uw21x9_1440, "21:9 (3440×1440)".into()));
        }
        if self.detected_display != Some((2560, 1080)) {
            res_presets.push((AspectPreset::Uw21x9_1080, "21:9 (2560×1080)".into()));
        }
        if self.detected_display != Some((5120, 1440)) {
            res_presets.push((AspectPreset::Suw32x9, "32:9 (5120×1440)".into()));
        }
        if self.detected_display != Some((1280, 800)) {
            res_presets.push((AspectPreset::Deck16x10, "16:10 (1280×800)".into()));
        }
        res_presets.push((AspectPreset::Custom, t("settings.hex.aspect.custom")));

        let res_chips = res_presets
            .into_iter()
            .enumerate()
            .map(|(ix, (preset, label))| {
                let selected = self.aspect_preset == preset;
                h_flex()
                    .id(ElementId::Name(format!("hex-aspect-res-{ix}").into()))
                    .keyboard_focusable(cx)
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.bg(primary.opacity(0.16))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!selected, |d| {
                        d.bg(secondary)
                            .border_color(border)
                            .text_color(muted_fg)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.aspect_preset = preset;
                        cx.notify();
                    }))
                    .child(label)
            });

        let base_chips = AspectBase::ALL
            .iter()
            .copied()
            .enumerate()
            .map(|(ix, base)| {
                let selected = self.aspect_base == base;
                h_flex()
                    .id(ElementId::Name(format!("hex-aspect-base-{ix}").into()))
                    .keyboard_focusable(cx)
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.bg(primary.opacity(0.16))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!selected, |d| {
                        d.bg(secondary)
                            .border_color(border)
                            .text_color(muted_fg)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.aspect_base = base;
                        cx.notify();
                    }))
                    .child(aspect_base_label(base))
            });

        let target_res = self.aspect_target_resolution(cx);
        let find_hex = self.aspect_base.find_hex();
        let rep_hex = target_res.and_then(|(w, h)| self.aspect_base.replace_hex(w, h).ok());
        let can_fill = rep_hex.is_some();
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
            .bg(bg.opacity(0.65))
            .border_t_1()
            .border_color(border)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .child(t("settings.hex.aspect.resolution")),
                    )
                    .child(h_flex().w_full().flex_wrap().gap_1p5().children(res_chips))
                    .when(self.aspect_preset == AspectPreset::Custom, |col| {
                        col.child(
                            h_flex()
                                .pt_1()
                                .items_center()
                                .gap_2()
                                .child(
                                    capsule_input_shell(cx).w(rems(6.5)).child(
                                        Input::new(&self.custom_w_input)
                                            .appearance(false)
                                            .small()
                                            .font_family(mono_font.clone()),
                                    ),
                                )
                                .child(div().text_xs().text_color(muted_fg).child("×"))
                                .child(
                                    capsule_input_shell(cx).w(rems(6.5)).child(
                                        Input::new(&self.custom_h_input)
                                            .appearance(false)
                                            .small()
                                            .font_family(mono_font.clone()),
                                    ),
                                ),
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
                            .text_color(muted_fg)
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
                    .border_color(border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_family(mono_font)
                            .child(div().text_color(fg).child(find_hex))
                            .child(div().text_color(muted_fg).child("→"))
                            .child(
                                div()
                                    .font_semibold()
                                    .text_color(active_fg)
                                    .child(rep_hex.unwrap_or_else(|| "...".into())),
                            ),
                    )
                    .child(
                        Button::new("hex-aspect-fill")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(fill_label)
                            .disabled(!can_fill || self.busy.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.fill_aspect_and_scan(window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }
}

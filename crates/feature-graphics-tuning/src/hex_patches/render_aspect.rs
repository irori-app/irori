//! aspect ratio / ultrawide hex encoder panel for `HexPatchesPanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, rems,
};
use irori_services_media_tuning::hex_patch::AspectBase;
use irori_ui::UiColors;
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::{CAPSULE_RADIUS, capsule_input_shell, group_panel};

use super::{AspectPreset, HexPatchesPanel, aspect_base_label};

const FIXED_PRESETS: [(u32, u32, AspectPreset, &str); 4] = [
    (3440, 1440, AspectPreset::Uw21x9_1440, "21:9 (3440×1440)"),
    (2560, 1080, AspectPreset::Uw21x9_1080, "21:9 (2560×1080)"),
    (5120, 1440, AspectPreset::Suw32x9, "32:9 (5120×1440)"),
    (1280, 800, AspectPreset::Deck16x10, "16:10 (1280×800)"),
];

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

        let base = self.aspect_base;
        let preset = self.aspect_preset;
        let sel = res_presets
            .iter()
            .find(|(p, _)| *p == preset)
            .map(|(_, s)| s.clone())
            .unwrap_or_else(|| t("settings.hex.aspect.custom"));
        let panel = cx.entity();
        let sources = Button::new("hex-source-format")
            .outline()
            .small()
            .dropdown_caret(true)
            .rounded(CAPSULE_RADIUS)
            .label(aspect_base_label(base))
            .dropdown_menu(move |mut menu, _, _| {
                for source in AspectBase::ALL.iter().copied() {
                    let panel = panel.clone();
                    menu = menu.item(
                        PopupMenuItem::new(aspect_base_label(source))
                            .checked(source == base)
                            .on_click(move |_, _, cx| {
                                panel.update(cx, |this, cx| {
                                    this.aspect_base = source;
                                    cx.notify();
                                })
                            }),
                    );
                }
                menu
            });
        let panel = cx.entity();
        let resolutions = Button::new("hex-aspect-resolution")
            .outline()
            .small()
            .dropdown_caret(true)
            .rounded(CAPSULE_RADIUS)
            .label(sel)
            .dropdown_menu(move |mut menu, _, _| {
                for (option, label) in &res_presets {
                    let option = *option;
                    let panel = panel.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(option == preset)
                            .on_click(move |_, _, cx| {
                                panel.update(cx, |this, cx| {
                                    this.aspect_preset = option;
                                    this.preset_chosen = true;
                                    cx.notify();
                                })
                            }),
                    );
                }
                menu
            });
        let row = |label: SharedString, control: AnyElement| {
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .flex_wrap()
                .justify_between()
                .px_4()
                .py_3()
                .border_t_1()
                .border_color(c.hairline)
                .text_sm()
                .child(label)
                .child(control)
        };
        let find_hex = base.find_hex();
        let rep_hex = self
            .aspect_target_resolution(cx)
            .and_then(|(w, h)| base.replace_hex(w, h).ok());
        let disabled = rep_hex.is_none() || self.busy.is_some();
        group_panel(cx)
            .debug_selector(|| "hex-aspect-card".into())
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .px_4()
                    .py_3p5()
                    .items_center()
                    .text_sm()
                    .font_semibold()
                    .child(Icon::new(IconName::Monitor).small().text_color(c.primary))
                    .child(t("settings.hex.aspect.toggle")),
            )
            .child(row(
                t("settings.hex.aspect.source"),
                sources.into_any_element(),
            ))
            .child(row(
                t("settings.hex.aspect.resolution"),
                resolutions.into_any_element(),
            ))
            .when(preset == AspectPreset::Custom, |card| {
                card.child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .pb_3()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(dim_input(&self.custom_w_input, mono_font.clone(), cx))
                        .child(div().text_xs().text_color(c.muted).child("×"))
                        .child(dim_input(&self.custom_h_input, mono_font.clone(), cx))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if rep_hex.is_none() {
                                    c.danger_fg
                                } else {
                                    c.muted
                                })
                                .child("≥ 320 × 200"),
                        ),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .border_t_1()
                    .border_color(c.hairline)
                    .when_some(rep_hex, |d, rep| {
                        d.child(
                            div()
                                .text_xs()
                                .font_family(mono_font)
                                .text_color(c.muted)
                                .child(format!("{find_hex} → {rep}")),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div().debug_selector(|| "hex-aspect-fill".into()).child(
                                    Button::new("hex-aspect-fill")
                                        .outline()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .label(t("settings.hex.aspect.fill"))
                                        .disabled(disabled)
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.fill_aspect(false, w, cx)
                                        })),
                                ),
                            )
                            .child(
                                Button::new("hex-aspect-scan")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Search)
                                    .label(t("settings.hex.aspect.fill_scan"))
                                    .disabled(disabled || self.selected_target.is_none())
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.fill_aspect(true, w, cx)),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

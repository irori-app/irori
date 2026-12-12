//! Rendering for `VkBasaltPanel`: single cohesive card containing header,
//! tonal footer (missing guidance / off summary / X11 toggle key + folder +
//! config), built-in sharpening/AA filters, and the `.fx` shader section.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::VkBasaltSettings;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::VkBasaltPanel;
use super::render_fx::pipeline_items;
use crate::graphics_mods::mod_icon_halo;
use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, group_panel,
    info_tip_icon, neutral_pill_tag, semantic_pill_tag,
};

fn has_changes(settings: &VkBasaltSettings) -> bool {
    *settings != VkBasaltSettings::default()
}

impl VkBasaltPanel {
    #[allow(clippy::too_many_arguments)]
    fn render_strength_row(
        &self,
        slug: &'static str,
        label_key: &'static str,
        tip_key: &'static str,
        help_key: &'static str,
        current: u8,
        first: bool,
        on_set: impl Fn(&mut Self, u8, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let border = hairline_color(cx);
        let levels: [(SharedString, u8); 6] = [
            (t("settings.framegen.method.none"), 0),
            ("20%".into(), 20),
            ("40%".into(), 40),
            ("60%".into(), 60),
            ("80%".into(), 80),
            ("100%".into(), 100),
        ];
        let options = levels.into_iter().map(|(text, val)| {
            let id = format!("vkb-{slug}-{val}");
            SegmentedOption {
                id: ElementId::Name(id.clone().into()),
                debug_id: id,
                label: text,
                tooltip: None,
                selected: current == val,
                on_click: Box::new(cx.listener(move |this, _, _, cx| on_set(this, val, cx))),
            }
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2p5()
            .when(!first, |row| row.border_t_1().border_color(border))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(div().text_xs().font_medium().child(t(label_key)))
                    .child(info_tip_icon(tip_key, t(help_key), cx)),
            )
            .child(capsule_choice(options, false, cx))
            .into_any_element()
    }

    fn render_builtins_section(
        &self,
        settings: &VkBasaltSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .child(self.render_strength_row(
                "cas",
                "settings.postfx.vkbasalt.effect.cas_short",
                "vkb-cas-tip",
                "settings.postfx.vkbasalt.effect.cas_help",
                settings.cas,
                true,
                |this, v, cx| this.update_settings(cx, |s| s.cas = v),
                cx,
            ))
            .child(self.render_strength_row(
                "dls",
                "settings.postfx.vkbasalt.effect.dls_short",
                "vkb-dls-tip",
                "settings.postfx.vkbasalt.effect.dls_help",
                settings.dls,
                false,
                |this, v, cx| this.update_settings(cx, |s| s.dls = v),
                cx,
            ))
            .child(self.render_strength_row(
                "fxaa",
                "settings.postfx.vkbasalt.effect.fxaa_short",
                "vkb-fxaa-tip",
                "settings.postfx.vkbasalt.effect.fxaa_help",
                settings.fxaa,
                false,
                |this, v, cx| this.update_settings(cx, |s| s.fxaa = v),
                cx,
            ))
            .child(self.render_strength_row(
                "smaa",
                "settings.postfx.vkbasalt.effect.smaa_short",
                "vkb-smaa-tip",
                "settings.postfx.vkbasalt.effect.smaa_help",
                settings.smaa,
                false,
                |this, v, cx| this.update_settings(cx, |s| s.smaa = v),
                cx,
            ))
            .into_any_element()
    }
}

impl Render for VkBasaltPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cfg!(target_os = "linux") {
            return div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t("settings.needs.linux"))
                .into_any_element();
        }
        let settings = backend(cx).settings.game(&self.id).vkbasalt;
        let (muted_fg, primary, danger, warning, success, secondary) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.primary,
                th.danger,
                th.warning,
                th.success,
                th.secondary,
            )
        };
        let border = hairline_color(cx);
        let available_fx: Vec<String> = self
            .status
            .as_ref()
            .map(|s| s.fx_effects.clone())
            .unwrap_or_default();
        let pipeline = pipeline_items(&settings, &available_fx);
        let missing = self
            .status
            .as_ref()
            .is_some_and(|s| !s.availability.available);

        let status_tag = match &self.status {
            None => neutral_pill_tag("…", cx),
            Some(s) if !s.availability.available => {
                semantic_pill_tag(t("settings.postfx.vkbasalt.missing"), danger, cx)
            }
            Some(_) if settings.enabled && pipeline.is_empty() => {
                semantic_pill_tag(t("settings.postfx.vkbasalt.no_effects"), warning, cx)
            }
            Some(_) if settings.enabled => semantic_pill_tag(
                t_args(
                    "settings.postfx.vkbasalt.active_count",
                    &[("count", &pipeline.len().to_string())],
                ),
                success,
                cx,
            ),
            Some(s) if s.availability.via_mako => {
                semantic_pill_tag(t("settings.postfx.vkbasalt.via_mako"), primary, cx)
            }
            Some(_) => semantic_pill_tag(t("settings.postfx.vkbasalt.ready"), primary, cx),
        };

        let shaders_dir = self
            .status
            .as_ref()
            .map(|s| s.shaders_dir.clone())
            .unwrap_or_else(|| irori_core::Paths::get().vkbasalt_shaders_dir());

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3p5()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .child(mod_icon_halo(
                        IconName::WandSparkles,
                        !missing && settings.enabled,
                        cx,
                    ))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(div().text_sm().font_semibold().child("vkBasalt"))
                            .child(info_tip_icon(
                                "vkb-subtitle",
                                t("settings.postfx.vkbasalt.subtitle"),
                                cx,
                            ))
                            .child(status_tag),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .when(has_changes(&settings), |row| {
                        row.child(
                            Button::new("vkb-reset")
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.reshade.config.hotkey_reset"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reset_settings(window, cx);
                                })),
                        )
                    })
                    .child(
                        Switch::new("vkb-enabled")
                            .checked(settings.enabled)
                            .disabled(missing)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.update_settings(cx, |s| s.enabled = *on);
                            })),
                    ),
            );

        let footer: AnyElement = if missing {
            div()
                .w_full()
                .px_4()
                .py_2p5()
                .bg(secondary.opacity(0.35))
                .border_t_1()
                .border_color(border)
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.postfx.vkbasalt.missing_help"))
                .into_any_element()
        } else if !settings.enabled {
            div()
                .w_full()
                .px_4()
                .py_2p5()
                .bg(secondary.opacity(0.35))
                .border_t_1()
                .border_color(border)
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.postfx.vkbasalt.off_summary"))
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py_2p5()
                .bg(secondary.opacity(0.35))
                .border_t_1()
                .border_color(border)
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(t("settings.postfx.vkbasalt.toggle_key")),
                        )
                        .child(
                            capsule_input_shell(cx).w(rems(7.5)).child(
                                Select::new(&self.toggle_key_select)
                                    .appearance(false)
                                    .xsmall(),
                            ),
                        )
                        .child(info_tip_icon(
                            "vkb-toggle-key-tip",
                            t("settings.postfx.vkbasalt.toggle_key_help"),
                            cx,
                        )),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Button::new("vkb-open-shaders")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::FolderOpen)
                                .label(t("settings.postfx.open_shaders"))
                                .on_click(move |_, _, cx| cx.open_with_system(&shaders_dir)),
                        )
                        .child(
                            Button::new("vkb-open-conf")
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::FileText)
                                .label(t("settings.postfx.vkbasalt.open_conf"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_config(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        };

        let empty_warning = (!missing && settings.enabled && pipeline.is_empty()).then(|| {
            div()
                .w_full()
                .px_4()
                .py_2()
                .bg(secondary.opacity(0.25))
                .border_t_1()
                .border_color(border)
                .text_xs()
                .text_color(warning)
                .child(t("settings.postfx.vkbasalt.empty_warning"))
        });

        let native_only = !backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::supports_reshade(&g));
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let split_internal = native_only && viewport_rem >= 88.0;

        let body = (!missing && settings.enabled).then(|| {
            let builtins = self.render_builtins_section(&settings, cx);
            let fx = self.render_fx_section(&settings, &pipeline, cx);
            if split_internal {
                h_flex()
                    .w_full()
                    .items_start()
                    .border_t_1()
                    .border_color(border)
                    .child(div().flex_1().min_w_0().child(builtins))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .border_l_1()
                            .border_color(border)
                            .child(fx),
                    )
                    .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .child(div().border_t_1().border_color(border).child(builtins))
                    .child(div().border_t_1().border_color(border).child(fx))
                    .into_any_element()
            }
        });

        group_panel(cx)
            .id("vkbasalt-panel")
            .w_full()
            .overflow_hidden()
            .child(header)
            .child(footer)
            .children(empty_warning)
            .children(body)
            .into_any_element()
    }
}

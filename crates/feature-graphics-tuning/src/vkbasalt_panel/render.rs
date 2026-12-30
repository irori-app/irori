//! Linux layer status, shortcut, effect ordering, strengths and file actions.
use gpui_kit::assets::IconName;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, rems,
};
use irori_settings_schema::VkBasaltSettings;
use irori_ui::components::{CapsuleBtn, Pill, PillTone, SectionCard};
use irori_ui::i18n::{t, t_args};
use irori_ui::settings_widgets::capsule_input_shell;
use irori_ui::{UiColors, backend, models};

use super::VkBasaltPanel;
use super::render_fx::pipeline_items;
use crate::graphics_mods::{CapsuleBtnExt as _, confirm_panel_action, confirm_spec};
use crate::reshade::card;

impl VkBasaltPanel {
    fn reset_button(&self, cx: &mut Context<Self>) -> CapsuleBtn {
        CapsuleBtn::outline("vkb-reset", t("settings.reshade.config.hotkey_reset"))
            .with_icon(IconName::RotateCcw)
            .on_click_fn(cx.listener(|_, _, w, cx| {
                let spec = confirm_spec(
                    "vkb-confirm-reset",
                    IconName::RotateCcw,
                    t("settings.postfx.vkbasalt.reset_title"),
                    t("settings.postfx.vkbasalt.reset_note"),
                    t("settings.reshade.config.hotkey_reset"),
                    false,
                );
                confirm_panel_action(spec, w, cx, |p, w, cx| p.reset_effects(true, w, cx));
            }))
    }

    fn shortcut_row(&self, cx: &mut Context<Self>) -> AnyElement {
        card::row()
            .child(
                h_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.postfx.vkbasalt.toggle_key")),
                    )
                    .child(irori_ui::tooltip::info_tip(
                        "vkb-toggle-key-tip",
                        t("settings.postfx.vkbasalt.toggle_key_help"),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        capsule_input_shell(cx).w(rems(7.5)).child(
                            Select::new(&self.toggle_key_select)
                                .appearance(false)
                                .small()
                                .accessibility_label(t("settings.postfx.vkbasalt.toggle_key")),
                        ),
                    )
                    .child(
                        CapsuleBtn::icon_only(
                            "vkb-reset-key",
                            IconName::RotateCcw,
                            t("settings.reshade.config.hotkey_reset"),
                        )
                        .on_click_fn(
                            cx.listener(|this, _, w, cx| this.set_toggle_key("Home", w, cx)),
                        ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for VkBasaltPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        if !cfg!(target_os = "linux") {
            return div()
                .text_sm()
                .text_color(c.muted)
                .child(t("settings.needs.linux"))
                .into_any_element();
        }
        if self.language.changed() {
            cx.defer_in(window, |this, w, cx| {
                this.search.update(cx, |i, cx| {
                    i.set_placeholder(t("settings.postfx.vkbasalt.search_fx"), w, cx)
                })
            });
        }
        let settings = backend(cx).settings.game(&self.id).vkbasalt;
        let available = self.available() == Some(true);
        let fx = self
            .status
            .as_ref()
            .map(|s| s.fx_effects.as_slice())
            .unwrap_or_default();
        let pipeline = pipeline_items(&settings, fx);
        let highlight = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .highlight_changed_settings;
        let modified = settings != VkBasaltSettings::default();
        let mut actions = vec![
            irori_ui::tooltip::info_tip("vkb-subtitle", t("settings.postfx.vkbasalt.subtitle"), cx)
                .into_any_element(),
        ];
        let status_tag = match &self.status {
            None => Pill::neutral("…".into()),
            Some(_) if !available => {
                Pill::tonal(t("settings.postfx.vkbasalt.missing"), PillTone::Danger)
            }
            Some(_) if settings.enabled && pipeline.is_empty() => {
                Pill::tonal(t("settings.postfx.vkbasalt.no_effects"), PillTone::Warning)
            }
            Some(_) if settings.enabled => Pill::tonal(
                t_args(
                    "settings.postfx.vkbasalt.active_count",
                    &[("count", &pipeline.len().to_string())],
                ),
                PillTone::Success,
            ),
            Some(s) if s.availability.via_mako => {
                Pill::tonal(t("settings.postfx.vkbasalt.via_mako"), PillTone::Primary)
            }
            Some(_) => Pill::tonal(t("settings.postfx.vkbasalt.ready"), PillTone::Primary),
        };
        actions.push(status_tag.into_any_element());
        if modified {
            actions.push(self.reset_button(cx).into_any_element());
        }
        if available {
            actions.push(
                Switch::new("vkb-enabled")
                    .checked(settings.enabled)
                    .accessibility_label(t("settings.postfx.vkbasalt.title"))
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.update_settings(cx, |s| s.enabled = *on)
                    }))
                    .into_any_element(),
            );
        }
        let mut panel = SectionCard::new().row(card::header(
            IconName::WandSparkles,
            c.success,
            t("settings.postfx.vkbasalt.title"),
            actions,
            cx,
        ));
        if !available || !settings.enabled {
            let msg = if self.available() == Some(false) {
                t("settings.postfx.vkbasalt.missing_help")
            } else {
                t("settings.postfx.vkbasalt.off_summary")
            };
            panel = panel.row(
                card::row()
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(12.))
                            .text_sm()
                            .text_color(c.muted)
                            .child(msg),
                    )
                    .when(!available, |r| {
                        r.child(
                            CapsuleBtn::outline(
                                "vkb-recheck",
                                t("settings.postfx.vkbasalt.recheck"),
                            )
                            .with_icon(IconName::RefreshCw)
                            .busy(self.loading)
                            .on_click_fn(cx.listener(|this, _, w, cx| this.reload(w, cx))),
                        )
                    })
                    .into_any_element(),
            );
        } else if let Some(status) = &self.status {
            let dir = status.shaders_dir.clone();
            panel = panel.row(self.shortcut_row(cx)).row(
                card::row()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(12.))
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("settings.postfx.vkbasalt.order")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(t("settings.postfx.vkbasalt.order_help")),
                            ),
                    )
                    .child(
                        CapsuleBtn::outline(
                            "vkb-effects-reset",
                            t("settings.reshade.config.hotkey_reset"),
                        )
                        .with_icon(IconName::RotateCcw)
                        .on_click_fn(cx.listener(|_, _, w, cx| {
                            let spec = confirm_spec(
                                "vkb-effects-reset-confirm",
                                IconName::RotateCcw,
                                t("settings.postfx.vkbasalt.order"),
                                t("settings.graphics.restore_effects"),
                                t("settings.reshade.config.hotkey_reset"),
                                false,
                            );
                            confirm_panel_action(spec, w, cx, Self::reset_settings);
                        })),
                    )
                    .into_any_element(),
            );
            if pipeline.is_empty() {
                panel = panel.row(
                    div()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .text_color(c.warn_fg)
                        .child(t("settings.postfx.vkbasalt.empty_warning"))
                        .into_any_element(),
                );
            }
            panel = panel
                .rows(self.builtin_rows(&settings, highlight, cx))
                .row(self.render_fx_section(&settings, &pipeline, cx))
                .row(
                    card::row()
                        .justify_start()
                        .child(
                            CapsuleBtn::outline(
                                "vkb-open-conf",
                                t("settings.postfx.vkbasalt.open_conf"),
                            )
                            .with_icon(IconName::FileText)
                            .on_click_fn(cx.listener(|this, _, w, cx| this.open_config(w, cx))),
                        )
                        .child(
                            CapsuleBtn::outline(
                                "vkb-open-shaders",
                                t("settings.postfx.open_shaders"),
                            )
                            .with_icon(IconName::FolderOpen)
                            .on_click_fn(move |_, _, cx| cx.open_with_system(&dir)),
                        )
                        .into_any_element(),
                );
        }
        div()
            .id("vkbasalt-panel")
            .w_full()
            .when(highlight && modified, |d| {
                d.rounded_xl()
                    .border_1()
                    .border_color(c.warning.opacity(0.55))
            })
            .child(panel)
            .into_any_element()
    }
}

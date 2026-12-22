//! Rendering for `VkBasaltPanel`: single cohesive hero card containing header,
//! tonal footer, built-in sharpening/AA filters, and the `.fx` shader section.

use gpui_kit::assets::IconName;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::VkBasaltSettings;
use irori_ui::components::{CapsuleBtn, HeroStatusCard, Pill, PillTone, SettingRow, divided_stack};
use irori_ui::i18n::{t, t_args};
use irori_ui::{UiColors, backend, models};

use super::VkBasaltPanel;
use super::render_fx::pipeline_items;
use crate::graphics_mods::{CapsuleBtnExt as _, hero_badges, tonal_strip};
use irori_ui::settings_widgets::{SegmentedOption, capsule_choice, capsule_input_shell};

const STRENGTH_LEVELS: &[u8] = &[0, 20, 40, 60, 80, 100];

impl VkBasaltPanel {
    fn render_builtins_section(
        &self,
        settings: &VkBasaltSettings,
        highlight_changed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = |slug: &'static str,
                   label: SharedString,
                   tip: &'static str,
                   help: SharedString,
                   cur: u8,
                   set: fn(&mut VkBasaltSettings, u8)| {
            let options = STRENGTH_LEVELS.iter().copied().map(|val| {
                let id = format!("vkb-{slug}-{val}");
                let text: SharedString = if val == 0 {
                    t("settings.framegen.method.none")
                } else {
                    format!("{val}%").into()
                };
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label: text,
                    tooltip: None,
                    selected: cur == val,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.update_settings(cx, |s| set(s, val));
                    })),
                }
            });
            let mut setting_row = SettingRow::new(label, capsule_choice(options, false, cx))
                .tooltip(tip.into(), help);
            setting_row.changed_from_default = highlight_changed && cur != 0;
            setting_row.into_any_element()
        };
        let rows = vec![
            row(
                "cas",
                t("settings.postfx.vkbasalt.effect.cas_short"),
                "vkb-cas-tip",
                t("settings.postfx.vkbasalt.effect.cas_help"),
                settings.cas,
                |s, v| s.cas = v,
            ),
            row(
                "dls",
                t("settings.postfx.vkbasalt.effect.dls_short"),
                "vkb-dls-tip",
                t("settings.postfx.vkbasalt.effect.dls_help"),
                settings.dls,
                |s, v| s.dls = v,
            ),
            row(
                "fxaa",
                t("settings.postfx.vkbasalt.effect.fxaa_short"),
                "vkb-fxaa-tip",
                t("settings.postfx.vkbasalt.effect.fxaa_help"),
                settings.fxaa,
                |s, v| s.fxaa = v,
            ),
            row(
                "smaa",
                t("settings.postfx.vkbasalt.effect.smaa_short"),
                "vkb-smaa-tip",
                t("settings.postfx.vkbasalt.effect.smaa_help"),
                settings.smaa,
                |s, v| s.smaa = v,
            ),
        ];
        divided_stack(rows, cx)
    }
    fn render_header_actions(
        &self,
        settings: &VkBasaltSettings,
        missing: bool,
        is_modified: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut actions: Vec<AnyElement> = Vec::new();
        if is_modified {
            actions.push(
                CapsuleBtn::ghost("vkb-reset", t("settings.reshade.config.hotkey_reset"))
                    .xs()
                    .on_click_fn(cx.listener(|this, _, w, cx| this.reset_settings(w, cx)))
                    .into_any_element(),
            );
        }
        actions.push(
            Switch::new("vkb-enabled")
                .checked(settings.enabled)
                .disabled(missing)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.update_settings(cx, |s| s.enabled = *on);
                }))
                .into_any_element(),
        );
        actions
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
        let settings = backend(cx).settings.game(&self.id).vkbasalt;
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
            None => Pill::neutral("…".into()),
            Some(s) if !s.availability.available => {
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
        let shaders_dir = self
            .status
            .as_ref()
            .map(|s| s.shaders_dir.clone())
            .unwrap_or_else(|| irori_core::Paths::get().vkbasalt_shaders_dir());

        let highlight_changed = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .highlight_changed_settings;
        let is_modified = settings != VkBasaltSettings::default();
        let actions = self.render_header_actions(&settings, missing, is_modified, cx);

        let footer_bar: AnyElement = if missing || !settings.enabled {
            let msg = if missing {
                t("settings.postfx.vkbasalt.missing_help")
            } else {
                t("settings.postfx.vkbasalt.off_summary")
            };
            tonal_strip(cx)
                .text_xs()
                .text_color(c.muted)
                .child(msg)
                .into_any_element()
        } else {
            tonal_strip(cx)
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("settings.postfx.vkbasalt.toggle_key")),
                        )
                        .child(
                            capsule_input_shell(cx).w(rems(7.5)).child(
                                Select::new(&self.toggle_key_select)
                                    .appearance(false)
                                    .xsmall(),
                            ),
                        )
                        .child(irori_ui::tooltip::info_tip(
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
                            CapsuleBtn::outline(
                                "vkb-open-shaders",
                                t("settings.postfx.open_shaders"),
                            )
                            .xs()
                            .with_icon(IconName::FolderOpen)
                            .on_click_fn(move |_, _, cx| cx.open_with_system(&shaders_dir)),
                        )
                        .child(
                            CapsuleBtn::ghost(
                                "vkb-open-conf",
                                t("settings.postfx.vkbasalt.open_conf"),
                            )
                            .xs()
                            .with_icon(IconName::FileText)
                            .on_click_fn(cx.listener(|this, _, w, cx| this.open_config(w, cx))),
                        ),
                )
                .into_any_element()
        };

        let mut bands = vec![footer_bar];
        if !missing && settings.enabled && pipeline.is_empty() {
            bands.push(
                tonal_strip(cx)
                    .py_2()
                    .bg(c.secondary.opacity(0.25))
                    .text_xs()
                    .text_color(c.warn_fg)
                    .child(t("settings.postfx.vkbasalt.empty_warning"))
                    .into_any_element(),
            );
        }
        if !missing && settings.enabled {
            let native_only = !backend(cx)
                .game(&self.id)
                .is_some_and(|g| irori_services_media_tuning::supports_reshade(&g));
            let vw = f32::from(irori_ui::style::visible_size(window).width)
                / f32::from(window.rem_size());
            let builtins = self.render_builtins_section(&settings, highlight_changed, cx);
            let fx = self.render_fx_section(&settings, &pipeline, cx);
            if native_only && vw >= 88.0 {
                bands.push(
                    h_flex()
                        .w_full()
                        .items_start()
                        .child(div().flex_1().min_w_0().child(builtins))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .border_l_1()
                                .border_color(c.hairline)
                                .child(fx),
                        )
                        .into_any_element(),
                );
            } else {
                bands.push(builtins);
                bands.push(fx);
            }
        }

        div()
            .id("vkbasalt-panel")
            .w_full()
            .when(highlight_changed && is_modified, |d| {
                d.rounded_xl()
                    .border_1()
                    .border_color(c.warning.opacity(0.55))
            })
            .child(HeroStatusCard {
                tone: if !missing && settings.enabled {
                    PillTone::Primary
                } else {
                    PillTone::Custom(c.muted)
                },
                badge: Some(hero_badges(
                    "vkb-subtitle",
                    t("settings.postfx.vkbasalt.subtitle"),
                    vec![status_tag.into_any_element()],
                    cx,
                )),
                actions,
                footer: Some(divided_stack(bands, cx)),
                ..HeroStatusCard::new(IconName::WandSparkles, "vkBasalt".into())
            })
            .into_any_element()
    }
}

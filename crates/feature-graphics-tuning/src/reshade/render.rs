//! Rendering for `ReshadePanel`: unified hero card, tonal footer,
//! `ReShade.ini` shortcuts/presets/toggles, and collapsible shader packs.

use gpui_kit::assets::IconName;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div, rems,
};
use irori_reshade::{Manifest, ReshadeConfig, ReshadeConfigPatch, reshade_ini};
use irori_services_media_tuning::ReshadeStatus;
use irori_ui::UiColors;
use irori_ui::components::{
    CapsuleBtn, HeroStatusCard, Pill, PillTone, RowClickFn, SettingRow, divided_stack,
};
use irori_ui::i18n::{t, t_args};

use super::ReshadePanel;
use crate::graphics_mods::{
    CapsuleBtnExt as _, InstalledActionsSpec, ModBusy, ModStateLabels, anticheat_pill, hero_badges,
    installed_mod_actions, label_with_tip, render_mod_state, tonal_strip,
};
use irori_ui::settings_widgets::{capsule_input_shell, muted};

impl ReshadePanel {
    fn render_not_installed(&self, status: &ReshadeStatus, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let busy = self.state.busy.is_some();
        let target: SharedString = status
            .target_exe
            .clone()
            .map(SharedString::from)
            .unwrap_or_else(|| t("settings.reshade.target_auto"));
        let mut badges =
            vec![Pill::neutral(t("settings.reshade.not_installed")).into_any_element()];
        badges.extend(anticheat_pill(&status.anticheat));

        let footer = tonal_strip(cx)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .flex_shrink_0()
                            .child(t("settings.reshade.target_label")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_family(mono)
                            .child(target),
                    ),
            )
            .child(
                CapsuleBtn::outline("reshade-choose", t("settings.reshade.choose_program"))
                    .xs()
                    .with_disabled(busy)
                    .on_click_fn(cx.listener(|this, _, w, cx| this.choose_program(w, cx))),
            );

        HeroStatusCard {
            badge: Some(hero_badges(
                "reshade-help-tip",
                t("settings.reshade.help"),
                badges,
                cx,
            )),
            actions: vec![
                CapsuleBtn::primary("reshade-install", t("settings.postfx.pack.install"))
                    .with_disabled(busy)
                    .on_click_fn(cx.listener(|this, _, w, cx| this.ask_install(None, w, cx)))
                    .into_any_element(),
            ],
            footer: Some(footer.into_any_element()),
            ..HeroStatusCard::new(IconName::Sparkles, t("settings.reshade.label"))
        }
        .into_any_element()
    }

    fn render_installed(
        &self,
        status: &ReshadeStatus,
        manifest: &Manifest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let incomplete = !manifest.complete;
        let version_badge = if incomplete {
            Pill::tonal(t("settings.renodx.badge.incomplete"), PillTone::Danger)
        } else if manifest.enabled {
            Pill::tonal(format!("v{}", manifest.version).into(), PillTone::Success)
        } else {
            Pill::neutral(format!("v{}", manifest.version).into())
        };
        let mut badges = vec![version_badge.into_any_element()];
        badges.extend(anticheat_pill(&status.anticheat));

        let update = status
            .update_available()
            .then(|| status.latest.clone())
            .flatten()
            .filter(|_| !incomplete)
            .map(|latest| {
                (
                    t_args("settings.reshade.update", &[("version", &latest)]),
                    Box::new(cx.listener(|this, _, w, cx| this.install(None, false, w, cx)))
                        as RowClickFn,
                )
            });
        let actions = installed_mod_actions(InstalledActionsSpec {
            id_prefix: "reshade",
            enabled: manifest.enabled,
            incomplete,
            busy: self.state.busy.is_some(),
            removing: self.state.busy == Some(ModBusy::Removing),
            update,
            on_remove: Box::new(cx.listener(|this, _, w, cx| this.confirm_remove(w, cx))),
            enabled_a11y: t("settings.reshade.enabled"),
            on_toggle: Box::new(cx.listener(|this, on: &bool, w, cx| this.set_enabled(*on, w, cx))),
        });

        let (dir_btn, ini_btn) = (manifest.dir.clone(), reshade_ini::ini_path(&manifest.dir));
        let mut bands = vec![
            tonal_strip(cx)
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .child(Pill::neutral(manifest.dll.clone().into()))
                        .child(Pill::neutral(manifest.api.label().into()))
                        .when(manifest.addon, |r| {
                            r.child(Pill::tonal(
                                t("settings.reshade.addon_badge"),
                                PillTone::Primary,
                            ))
                        }),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .child(
                            CapsuleBtn::outline(
                                "reshade-open-folder",
                                t("settings.reshade.config.open_folder"),
                            )
                            .xs()
                            .with_icon(IconName::FolderOpen)
                            .on_click_fn(move |_, _, cx| cx.open_with_system(&dir_btn)),
                        )
                        .child(
                            CapsuleBtn::ghost(
                                "reshade-open-ini",
                                t("settings.reshade.config.open_ini"),
                            )
                            .xs()
                            .with_icon(IconName::FileText)
                            .on_click_fn(move |_, _, cx| cx.open_with_system(&ini_btn)),
                        ),
                )
                .into_any_element(),
        ];
        if manifest.complete
            && let Some(cfg) = &status.config
        {
            bands.extend(self.render_config_bands(status, cfg, cx));
        }
        let mut footer = v_flex().w_full().child(divided_stack(bands, cx));
        if manifest.complete {
            footer = footer.child(self.render_shader_packs_disclosure(&manifest.dir, cx));
        }

        HeroStatusCard {
            tone: if manifest.enabled {
                PillTone::Primary
            } else {
                PillTone::Custom(c.muted)
            },
            badge: Some(hero_badges(
                "reshade-help-tip",
                t("settings.reshade.help"),
                badges,
                cx,
            )),
            subtitle: incomplete.then(|| t("settings.reshade.incomplete")),
            actions,
            footer: Some(footer.into_any_element()),
            ..HeroStatusCard::new(IconName::Sparkles, t("settings.reshade.label"))
        }
        .into_any_element()
    }

    fn render_config_bands(
        &self,
        status: &ReshadeStatus,
        cfg: &ReshadeConfig,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let disabled = self.state.busy.is_some() || self.saving_config;
        let has_presets = !status.presets.is_empty() || cfg.preset_path.is_some();

        let cell = |label, tip, help, med, ctrl: AnyElement| {
            h_flex()
                .flex_1()
                .min_w(rems(11.))
                .items_center()
                .justify_between()
                .gap_2()
                .child(label_with_tip(label, tip, help, med, cx))
                .child(ctrl)
        };
        let hotkeys = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_x_5()
            .gap_y_2()
            .px_4()
            .py_3()
            .child(cell(
                t("settings.reshade.config.overlay_key_label"),
                "reshade-overlay-key",
                t("settings.reshade.config.overlay_key_help"),
                true,
                self.overlay_key.clone().into_any_element(),
            ))
            .child(cell(
                t("settings.reshade.config.effects_key_label"),
                "reshade-effects-key",
                t("settings.reshade.config.effects_key_help"),
                true,
                self.effects_key.clone().into_any_element(),
            ))
            .into_any_element();

        let preset_ctrl = h_flex()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .when(has_presets, |row| {
                row.child(
                    capsule_input_shell(cx).w(rems(12.)).min_w_0().child(
                        Select::new(&self.preset_select)
                            .appearance(false)
                            .small()
                            .disabled(disabled)
                            .placeholder(t("settings.reshade.config.preset_placeholder")),
                    ),
                )
            })
            .child(
                CapsuleBtn::outline(
                    "reshade-import-preset",
                    t("settings.reshade.config.import_preset"),
                )
                .xs()
                .with_icon(IconName::Upload)
                .with_disabled(disabled)
                .on_click_fn(cx.listener(|this, _, w, cx| this.choose_preset(w, cx))),
            )
            .into_any_element();
        let preset = SettingRow::new(t("settings.reshade.config.preset_label"), preset_ctrl)
            .tooltip(
                "reshade-preset".into(),
                t("settings.reshade.config.preset_help"),
            )
            .into_any_element();

        let toggle = |id: &'static str,
                      label: SharedString,
                      tip: &'static str,
                      help: SharedString,
                      on: bool,
                      patch: fn(bool) -> ReshadeConfigPatch| {
            let sw = Switch::new(id)
                .small()
                .checked(on)
                .disabled(disabled)
                .accessibility_label(label.clone())
                .on_change(
                    cx.listener(move |this, v: &bool, w, cx| this.update_config(patch(*v), w, cx)),
                )
                .into_any_element();
            h_flex()
                .flex_1()
                .min_w(rems(11.))
                .items_center()
                .justify_between()
                .gap_2()
                .child(label_with_tip(label, tip, help, false, cx))
                .child(sw)
        };
        let pair = |a, b| {
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_x_5()
                .gap_y_2()
                .child(a)
                .child(b)
        };
        let toggles = v_flex()
            .w_full()
            .gap_2p5()
            .px_4()
            .py_3()
            .child(pair(
                toggle(
                    "reshade-performance-mode",
                    t("settings.reshade.config.performance_mode_label"),
                    "reshade-perf-mode",
                    t("settings.reshade.config.performance_mode_help"),
                    cfg.performance_mode,
                    |on| ReshadeConfigPatch {
                        performance_mode: Some(on),
                        ..Default::default()
                    },
                ),
                toggle(
                    "reshade-skip-tutorial",
                    t("settings.reshade.config.skip_tutorial_label"),
                    "reshade-skip-tut",
                    t("settings.reshade.config.skip_tutorial_help"),
                    cfg.skip_tutorial,
                    |on| ReshadeConfigPatch {
                        skip_tutorial: Some(on),
                        ..Default::default()
                    },
                ),
            ))
            .child(pair(
                toggle(
                    "reshade-show-fps",
                    t("settings.reshade.config.show_fps_label"),
                    "reshade-show-fps",
                    t("settings.reshade.config.show_fps_help"),
                    cfg.show_fps,
                    |on| ReshadeConfigPatch {
                        show_fps: Some(on),
                        ..Default::default()
                    },
                ),
                toggle(
                    "reshade-show-clock",
                    t("settings.reshade.config.show_clock_label"),
                    "reshade-show-clock",
                    t("settings.reshade.config.show_clock_help"),
                    cfg.show_clock,
                    |on| ReshadeConfigPatch {
                        show_clock: Some(on),
                        ..Default::default()
                    },
                ),
            ))
            .into_any_element();

        vec![hotkeys, preset, toggles]
    }
}

impl Render for ReshadePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.applies(cx) {
            return div()
                .py_3()
                .child(muted(t("settings.reshade.unsupported"), cx))
                .into_any_element();
        }
        let on_cancel = Box::new(cx.listener(|this, _, _, cx| {
            this.state.cancel();
            cx.notify();
        }));
        let on_retry = Box::new(cx.listener(|this, _, w, cx| this.reload(w, cx)));
        render_mod_state(
            ModStateLabels {
                id_prefix: "reshade",
                debug_id: None,
                title: t("settings.reshade.label"),
                checking: t("settings.reshade.checking"),
            },
            &self.state,
            on_cancel,
            on_retry,
            |s, cx| match &s.manifest {
                Some(m) => self.render_installed(s, m, cx),
                None => self.render_not_installed(s, cx),
            },
            cx,
        )
    }
}

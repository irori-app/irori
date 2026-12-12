//! Rendering for `ReshadePanel`: unified hero card with circular icon halo,
//! version/anticheat status badges, integrated tonal footer (`Target` /
//! `Game folder` / `ReShade.ini`), Steam Proton override strip, compact
//! `ReShade.ini` shortcuts/presets/toggles, and collapsible shader packs.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div, rems,
};
use irori_reshade::{Manifest, ReshadeConfig, ReshadeConfigPatch, reshade_ini};
use irori_services::ReshadeStatus;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::{Busy, Load, ReshadePanel};
use crate::graphics_mods::{mod_icon_halo, step_text};
use crate::widgets::{
    CAPSULE_RADIUS, RowState, capsule_input_shell, field_row, group_panel, info_tip_icon, muted,
    neutral_pill_tag, semantic_pill_tag,
};

struct ConfigToggle {
    id: &'static str,
    label_key: &'static str,
    tip_key: &'static str,
    help_key: &'static str,
    checked: bool,
    disabled: bool,
}

impl ReshadePanel {
    fn render_installing(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut text = self
            .step
            .map(step_text)
            .unwrap_or_else(|| t("settings.reshade.step.checking"))
            .to_string();
        if let Some(p) = self.percent {
            text = format!("{text} {}%", p.round() as u32);
        }
        let row = RowState {
            label: t("settings.reshade.label"),
            help: text.into(),
            ..Default::default()
        };
        let cancel = Button::new("reshade-cancel")
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(t("settings.common.cancel"))
            .disabled(self.cancel.as_ref().is_none_or(|c| c.is_cancelled()))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(c) = &this.cancel {
                    c.cancel();
                }
                cx.notify();
            }));
        let control = h_flex()
            .gap_2()
            .child(Button::new("reshade-installing").ghost().loading(true))
            .child(cancel)
            .into_any_element();
        field_row(row, control, cx).into_any_element()
    }

    fn anticheat_pill(status: &ReshadeStatus, cx: &Context<Self>) -> Option<AnyElement> {
        if status.anticheat.is_empty() {
            return None;
        }
        let warning = cx.theme().warning;
        Some(semantic_pill_tag(status.anticheat.join(", "), warning, cx).into_any_element())
    }

    fn render_not_installed(&self, status: &ReshadeStatus, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, secondary, mono) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.secondary,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let busy = self.busy.is_some();
        let target_label: SharedString = status
            .target_exe
            .clone()
            .map(SharedString::from)
            .unwrap_or_else(|| t("settings.reshade.target_auto"));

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
                    .child(mod_icon_halo(IconName::Sparkles, true, cx))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("settings.reshade.label")),
                            )
                            .child(info_tip_icon(
                                "reshade-help-tip",
                                t("settings.reshade.help"),
                                cx,
                            ))
                            .child(neutral_pill_tag(t("settings.reshade.not_installed"), cx))
                            .children(Self::anticheat_pill(status, cx)),
                    ),
            )
            .child(
                Button::new("reshade-install")
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.postfx.pack.install"))
                    .disabled(busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.ask_install(None, window, cx)),
                    ),
            );

        let footer = h_flex()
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
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .flex_shrink_0()
                            .child(t("settings.reshade.target_label")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_family(mono)
                            .child(target_label),
                    ),
            )
            .child(
                Button::new("reshade-choose")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.reshade.choose_program"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_program(window, cx))),
            );

        v_flex()
            .w_full()
            .child(header)
            .child(footer)
            .into_any_element()
    }

    fn render_installed_header(
        &self,
        status: &ReshadeStatus,
        manifest: &Manifest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (primary, success, danger, secondary) = {
            let th = cx.theme();
            (th.primary, th.success, th.danger, th.secondary)
        };
        let border = hairline_color(cx);
        let busy = self.busy.is_some();
        let incomplete = !manifest.complete;

        let version_badge = if incomplete {
            semantic_pill_tag(t("settings.renodx.badge.incomplete"), danger, cx)
        } else if manifest.enabled {
            semantic_pill_tag(format!("v{}", manifest.version), success, cx)
        } else {
            neutral_pill_tag(format!("v{}", manifest.version), cx)
        };

        let update = status
            .update_available()
            .then(|| status.latest.clone())
            .flatten()
            .filter(|_| !incomplete);

        let toggle = Switch::new("reshade-enabled")
            .checked(manifest.enabled)
            .disabled(busy || incomplete)
            .accessibility_label(t("settings.reshade.enabled"))
            .on_change(
                cx.listener(|this, on: &bool, window, cx| this.set_enabled(*on, window, cx)),
            );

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
                    .child(mod_icon_halo(IconName::Sparkles, manifest.enabled, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("settings.reshade.label")),
                                    )
                                    .child(info_tip_icon(
                                        "reshade-help-tip",
                                        t("settings.reshade.help"),
                                        cx,
                                    ))
                                    .child(version_badge)
                                    .children(Self::anticheat_pill(status, cx)),
                            )
                            .when(incomplete, |col| {
                                col.child(
                                    div()
                                        .text_xs()
                                        .text_color(danger)
                                        .child(t("settings.reshade.incomplete")),
                                )
                            }),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .when_some(update, |row, latest| {
                        row.child(
                            Button::new("reshade-update")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(t_args("settings.reshade.update", &[("version", &latest)]))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.install(None, false, window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("reshade-remove")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.common.remove"))
                            .loading(self.busy == Some(Busy::Removing))
                            .disabled(busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.confirm_remove(window, cx)),
                            ),
                    )
                    .when(!incomplete, |row| row.child(toggle)),
            );

        let dir_for_btn = manifest.dir.clone();
        let ini_for_btn = reshade_ini::ini_path(&manifest.dir);
        let footer = h_flex()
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
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(neutral_pill_tag(manifest.dll.clone(), cx))
                    .child(neutral_pill_tag(manifest.api.label(), cx))
                    .when(manifest.addon, |row| {
                        row.child(semantic_pill_tag(
                            t("settings.reshade.addon_badge"),
                            primary,
                            cx,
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
                        Button::new("reshade-open-folder")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("settings.reshade.config.open_folder"))
                            .on_click(move |_, _, cx| cx.open_with_system(&dir_for_btn)),
                    )
                    .child(
                        Button::new("reshade-open-ini")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FileText)
                            .label(t("settings.reshade.config.open_ini"))
                            .on_click(move |_, _, cx| cx.open_with_system(&ini_for_btn)),
                    ),
            );

        v_flex()
            .w_full()
            .child(header)
            .child(footer)
            .into_any_element()
    }

    fn render_config_toggle(
        &self,
        spec: ConfigToggle,
        patch_fn: impl Fn(bool) -> ReshadeConfigPatch + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = t(spec.label_key);
        h_flex()
            .flex_1()
            .min_w(rems(11.))
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(div().text_xs().child(label.clone()))
                    .child(info_tip_icon(spec.tip_key, t(spec.help_key), cx)),
            )
            .child(
                Switch::new(spec.id)
                    .small()
                    .checked(spec.checked)
                    .disabled(spec.disabled)
                    .accessibility_label(label)
                    .on_change(cx.listener(move |this, on: &bool, window, cx| {
                        this.update_config(patch_fn(*on), window, cx);
                    })),
            )
            .into_any_element()
    }

    /// Shortcuts, preset picker, and `ReShade.ini` behavior controls rendered
    /// inline inside the unified ReShade card.
    fn render_config_rows(
        &self,
        status: &ReshadeStatus,
        cfg: &ReshadeConfig,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled = self.busy.is_some() || self.saving_config;
        let has_presets = !status.presets.is_empty() || cfg.preset_path.is_some();
        let border = hairline_color(cx);

        let hotkeys_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_x_5()
            .gap_y_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(11.))
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("settings.reshade.config.overlay_key_label")),
                            )
                            .child(info_tip_icon(
                                "reshade-overlay-key",
                                t("settings.reshade.config.overlay_key_help"),
                                cx,
                            )),
                    )
                    .child(self.overlay_key.clone()),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(11.))
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("settings.reshade.config.effects_key_label")),
                            )
                            .child(info_tip_icon(
                                "reshade-effects-key",
                                t("settings.reshade.config.effects_key_help"),
                                cx,
                            )),
                    )
                    .child(self.effects_key.clone()),
            );

        let preset_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .child(t("settings.reshade.config.preset_label")),
                    )
                    .child(info_tip_icon(
                        "reshade-preset",
                        t("settings.reshade.config.preset_help"),
                        cx,
                    )),
            )
            .child(
                h_flex()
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
                        Button::new("reshade-import-preset")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Upload)
                            .label(t("settings.reshade.config.import_preset"))
                            .disabled(disabled)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose_preset(window, cx)),
                            ),
                    ),
            );

        let toggles_row = v_flex()
            .w_full()
            .gap_2p5()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_x_5()
                    .gap_y_2()
                    .child(self.render_config_toggle(
                        ConfigToggle {
                            id: "reshade-performance-mode",
                            label_key: "settings.reshade.config.performance_mode_label",
                            tip_key: "reshade-perf-mode",
                            help_key: "settings.reshade.config.performance_mode_help",
                            checked: cfg.performance_mode,
                            disabled,
                        },
                        |on| ReshadeConfigPatch {
                            performance_mode: Some(on),
                            ..Default::default()
                        },
                        cx,
                    ))
                    .child(self.render_config_toggle(
                        ConfigToggle {
                            id: "reshade-skip-tutorial",
                            label_key: "settings.reshade.config.skip_tutorial_label",
                            tip_key: "reshade-skip-tut",
                            help_key: "settings.reshade.config.skip_tutorial_help",
                            checked: cfg.skip_tutorial,
                            disabled,
                        },
                        |on| ReshadeConfigPatch {
                            skip_tutorial: Some(on),
                            ..Default::default()
                        },
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_x_5()
                    .gap_y_2()
                    .child(self.render_config_toggle(
                        ConfigToggle {
                            id: "reshade-show-fps",
                            label_key: "settings.reshade.config.show_fps_label",
                            tip_key: "reshade-show-fps",
                            help_key: "settings.reshade.config.show_fps_help",
                            checked: cfg.show_fps,
                            disabled,
                        },
                        |on| ReshadeConfigPatch {
                            show_fps: Some(on),
                            ..Default::default()
                        },
                        cx,
                    ))
                    .child(self.render_config_toggle(
                        ConfigToggle {
                            id: "reshade-show-clock",
                            label_key: "settings.reshade.config.show_clock_label",
                            tip_key: "reshade-show-clock",
                            help_key: "settings.reshade.config.show_clock_help",
                            checked: cfg.show_clock,
                            disabled,
                        },
                        |on| ReshadeConfigPatch {
                            show_clock: Some(on),
                            ..Default::default()
                        },
                        cx,
                    )),
            );

        v_flex()
            .w_full()
            .child(hotkeys_row)
            .child(preset_row)
            .child(toggles_row)
            .into_any_element()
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
        let mut config_rows: Option<AnyElement> = None;
        let mut packs_section: Option<AnyElement> = None;
        let body: AnyElement = if self.busy == Some(Busy::Installing) {
            self.render_installing(cx)
        } else {
            match &self.load {
                Load::Idle | Load::Loading => div()
                    .px_4()
                    .py_3()
                    .child(muted(t("settings.reshade.checking"), cx))
                    .into_any_element(),
                Load::Failed(e) => {
                    let row = RowState {
                        label: t("settings.reshade.label"),
                        error: Some(e.clone()),
                        ..Default::default()
                    };
                    let retry = Button::new("reshade-retry")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.common.try_again"))
                        .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx)))
                        .into_any_element();
                    field_row(row, retry, cx).into_any_element()
                }
                Load::Ready(status) => match &status.manifest {
                    Some(m) => {
                        if m.complete {
                            if let Some(cfg) = &status.config {
                                config_rows = Some(self.render_config_rows(status, cfg, cx));
                            }
                            packs_section = Some(self.render_shader_packs_disclosure(&m.dir, cx));
                        }
                        self.render_installed_header(status, m, cx)
                    }
                    None => self.render_not_installed(status, cx),
                },
            }
        };
        group_panel(cx)
            .overflow_hidden()
            .child(body)
            .children(config_rows)
            .children(packs_section)
            .into_any_element()
    }
}

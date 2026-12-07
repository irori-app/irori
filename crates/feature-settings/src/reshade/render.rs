//! Rendering for `ReshadePanel`: installation status, Steam DLL override
//! prompt, shortcuts, presets, and `ReShade.ini` behavior toggles.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div, rems,
};
use irori_reshade::{Manifest, ReshadeConfig, ReshadeConfigPatch, reshade_ini};
use irori_services::ReshadeStatus;
use irori_ui::i18n::{t, t_args};

use super::{Busy, Load, ReshadePanel};
use crate::graphics_mods::step_text;
use crate::widgets::{CAPSULE_RADIUS, RowState, field_row, group_heading, group_panel, muted};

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

    fn render_installed(
        &self,
        status: &ReshadeStatus,
        manifest: &Manifest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let program = manifest
            .exe
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut help = t_args(
            "settings.reshade.installed_help",
            &[
                ("dll", &manifest.dll),
                ("api", manifest.api.label()),
                ("program", &program),
            ],
        )
        .to_string();
        if manifest.addon {
            help.push('\n');
            help.push_str(&t("settings.reshade.addon_note"));
        }
        if !manifest.overrides.is_empty() {
            let dlls = manifest
                .overrides
                .iter()
                .map(|d| format!("{d}.dll"))
                .collect::<Vec<_>>()
                .join(", ");
            help.push('\n');
            help.push_str(&t_args("settings.reshade.wine_note", &[("dlls", &dlls)]));
        }
        let incomplete = !manifest.complete;
        let label = t_args(
            "settings.reshade.installed_label",
            &[("version", &manifest.version)],
        );
        let row = RowState {
            label,
            help: help.into(),
            error: incomplete.then(|| t("settings.reshade.incomplete")),
            ..Default::default()
        };
        let toggle = Switch::new("reshade-enabled")
            .checked(manifest.enabled)
            .disabled(busy || incomplete)
            .accessibility_label(t("settings.reshade.enabled"))
            .on_change(
                cx.listener(|this, on: &bool, window, cx| this.set_enabled(*on, window, cx)),
            );
        let update = status
            .update_available()
            .then(|| status.latest.clone())
            .flatten()
            .filter(|_| !incomplete);
        let control = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .when_some(update, |row, latest| {
                row.child(
                    Button::new("reshade-update")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t_args("settings.reshade.update", &[("version", &latest)]))
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.install(None, false, window, cx)
                            }),
                        ),
                )
            })
            .child(
                Button::new("reshade-remove")
                    .ghost()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.common.remove"))
                    .loading(self.busy == Some(Busy::Removing))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_remove(window, cx))),
            )
            .when(!incomplete, |row| row.child(toggle))
            .into_any_element();
        field_row(row, control, cx).into_any_element()
    }

    fn render_folder_row(&self, manifest: &Manifest, cx: &mut Context<Self>) -> AnyElement {
        let dir = manifest.dir.clone();
        let ini = reshade_ini::ini_path(&manifest.dir);
        let row = RowState {
            label: t("settings.reshade.config.files_label"),
            help: t("settings.reshade.config.files_help"),
            ..Default::default()
        };
        let dir_for_btn = dir.clone();
        let ini_for_btn = ini.clone();
        let control = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                Button::new("reshade-open-folder")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::FolderOpen)
                    .label(t("settings.reshade.config.open_folder"))
                    .on_click(move |_, _, cx| cx.open_with_system(&dir_for_btn)),
            )
            .child(
                Button::new("reshade-open-ini")
                    .ghost()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::FileText)
                    .label(t("settings.reshade.config.open_ini"))
                    .on_click(move |_, _, cx| cx.open_with_system(&ini_for_btn)),
            )
            .into_any_element();
        field_row(row, control, cx).into_any_element()
    }

    /// Shortcuts, preset picker, and `ReShade.ini` behavior controls.
    fn render_config_section(
        &self,
        status: &ReshadeStatus,
        cfg: &ReshadeConfig,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled = self.busy.is_some() || self.saving_config;
        let has_presets = !status.presets.is_empty() || cfg.preset_path.is_some();

        let preset_control = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .when(has_presets, |row| {
                row.child(
                    div().w(rems(13.)).min_w_0().child(
                        Select::new(&self.preset_select)
                            .small()
                            .disabled(disabled)
                            .placeholder(t("settings.reshade.config.preset_placeholder")),
                    ),
                )
            })
            .child(
                Button::new("reshade-import-preset")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Upload)
                    .label(t("settings.reshade.config.import_preset"))
                    .disabled(disabled)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_preset(window, cx))),
            )
            .into_any_element();

        let panel = group_panel(cx)
            .child(field_row(
                RowState {
                    label: t("settings.reshade.config.overlay_key_label"),
                    help: t("settings.reshade.config.overlay_key_help"),
                    ..Default::default()
                },
                self.overlay_key.clone().into_any_element(),
                cx,
            ))
            .child(field_row(
                RowState {
                    label: t("settings.reshade.config.effects_key_label"),
                    help: t("settings.reshade.config.effects_key_help"),
                    ..Default::default()
                },
                self.effects_key.clone().into_any_element(),
                cx,
            ))
            .child(field_row(
                RowState {
                    label: t("settings.reshade.config.preset_label"),
                    help: t("settings.reshade.config.preset_help"),
                    ..Default::default()
                },
                preset_control,
                cx,
            ))
            .child(field_row(
                RowState {
                    label: t("settings.reshade.config.performance_mode_label"),
                    help: t("settings.reshade.config.performance_mode_help"),
                    ..Default::default()
                },
                Switch::new("reshade-performance-mode")
                    .checked(cfg.performance_mode)
                    .disabled(disabled)
                    .accessibility_label(t("settings.reshade.config.performance_mode_label"))
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.update_config(
                            ReshadeConfigPatch {
                                performance_mode: Some(*on),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
                cx,
            ))
            .child(field_row(
                RowState {
                    label: t("settings.reshade.config.skip_tutorial_label"),
                    help: t("settings.reshade.config.skip_tutorial_help"),
                    ..Default::default()
                },
                Switch::new("reshade-skip-tutorial")
                    .checked(cfg.skip_tutorial)
                    .disabled(disabled)
                    .accessibility_label(t("settings.reshade.config.skip_tutorial_label"))
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.update_config(
                            ReshadeConfigPatch {
                                skip_tutorial: Some(*on),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
                cx,
            ))
            .child(field_row(
                RowState {
                    label: t("settings.reshade.config.show_fps_label"),
                    help: t("settings.reshade.config.show_fps_help"),
                    ..Default::default()
                },
                Switch::new("reshade-show-fps")
                    .checked(cfg.show_fps)
                    .disabled(disabled)
                    .accessibility_label(t("settings.reshade.config.show_fps_label"))
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.update_config(
                            ReshadeConfigPatch {
                                show_fps: Some(*on),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
                cx,
            ))
            .child(field_row(
                RowState {
                    label: t("settings.reshade.config.show_clock_label"),
                    help: t("settings.reshade.config.show_clock_help"),
                    ..Default::default()
                },
                Switch::new("reshade-show-clock")
                    .checked(cfg.show_clock)
                    .disabled(disabled)
                    .accessibility_label(t("settings.reshade.config.show_clock_label"))
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.update_config(
                            ReshadeConfigPatch {
                                show_clock: Some(*on),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
                cx,
            ));

        v_flex()
            .w_full()
            .pt_1()
            .child(group_heading(t("settings.reshade.config.heading"), cx))
            .child(div().pt_2().child(panel))
            .into_any_element()
    }

    /// Whether Steam's launch options load ReShade, with a way to fix them.
    fn render_steam_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let steam = self.steam.as_ref()?;
        let change = self.steam_change()?;
        let state = steam.state.as_ref()?;
        let help = match &change {
            Some(line) => t_args("settings.reshade.steam.needs", &[("line", line)]),
            None => t("settings.reshade.steam.clear"),
        };
        let row = RowState {
            label: t("settings.field.panel_steam_launch.label"),
            help,
            disabled_reason: (state.steam_running && !state.can_close_steam)
                .then(|| t("settings.steam_launch.session")),
            ..Default::default()
        };
        let button = Button::new("reshade-steam-line")
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(t("settings.reshade.steam.update"))
            .loading(steam.saving)
            .disabled(steam.saving || self.busy.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.update_steam_line(window, cx)))
            .into_any_element();
        Some(field_row(row, button, cx).into_any_element())
    }

    fn render_not_installed(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let row = RowState {
            label: t("settings.reshade.label"),
            help: t("settings.reshade.help"),
            ..Default::default()
        };
        let control = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("reshade-choose")
                    .ghost()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.reshade.choose_program"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_program(window, cx))),
            )
            .child(
                Button::new("reshade-install")
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.reshade.install"))
                    .disabled(busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.ask_install(None, window, cx)),
                    ),
            )
            .into_any_element();
        field_row(row, control, cx).into_any_element()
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
        let mut extra_rows: Vec<AnyElement> = Vec::new();
        let mut config_section: Option<AnyElement> = None;
        let mut packs_card: Option<AnyElement> = None;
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
                        extra_rows.push(self.render_folder_row(m, cx));
                        if m.complete {
                            if let Some(cfg) = &status.config {
                                config_section = Some(self.render_config_section(status, cfg, cx));
                            }
                            packs_card = Some(self.render_shader_packs_card(&m.dir, cx));
                        }
                        self.render_installed(status, m, cx)
                    }
                    None => self.render_not_installed(cx),
                },
            }
        };
        let steam_line = if self.busy.is_none() {
            self.render_steam_line(cx)
        } else {
            None
        };
        v_flex()
            .w_full()
            .pt_1()
            .gap_3()
            .child(
                group_panel(cx)
                    .child(body)
                    .children(extra_rows)
                    .children(steam_line),
            )
            .children(config_section)
            .children(packs_card)
            .into_any_element()
    }
}

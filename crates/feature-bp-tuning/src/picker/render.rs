//! Modal list and Ludusavi restore confirmation renderers for `Overlay::Picker`.

use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::i18n::{t, t_args};

use crate::BpTuningView;
use crate::perf_studio::{STUDIO_HUD_PRESETS, hud_preset_desc};
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::row_helpers::{
    bp_centered_overlay, bp_chip, bp_dot, bp_h_box, bp_meta_row, bp_modal_shell, bp_muted,
    bp_muted_xs, bp_title, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{bp_modal_surface, bp_section_cap};

use super::perf_choice::PerfChoiceRowExt as _;
use super::*;

fn hdr(title_key: &str, desc_key: &str) -> (SharedString, Option<SharedString>) {
    (t(title_key), Some(t(desc_key)))
}

impl BpTuningView {
    pub(super) fn picker_action_row(
        id: &'static str,
        icon: IconName,
        label: SharedString,
        flags: (bool, bool),
        c: Colors,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Self::overlay_row(
            id.into(),
            icon,
            label,
            (flags.0, flags.1, false),
            c,
            on_click,
            cx,
        )
    }

    fn picker_header(&self, kind: &PickerKind, cx: &App) -> (SharedString, Option<SharedString>) {
        match kind {
            PickerKind::PlayStatus { .. } => hdr(
                "bigpicture.page.play_status",
                "bigpicture.picker.status_subtitle",
            ),
            PickerKind::CompatTool { id } => (
                t("bigpicture.options.compat_tool"),
                (id.runner == Runner::Steam).then(|| t("bigpicture.options.steam_compat_note")),
            ),
            PickerKind::SyncMethod { .. } => {
                hdr("bigpicture.options.sync", "bigpicture.options.sync_desc")
            }
            PickerKind::FpsLimit { .. } => {
                let snap = self.perf_snapshot(cx);
                let key = if cfg!(target_os = "linux") && snap.gamescope.is_enabled() {
                    "bigpicture.perf.fps_gamescope_desc"
                } else if cfg!(target_os = "linux") && super::super::perf_studio::has_mangohud_bin()
                {
                    "bigpicture.perf.fps_live_desc"
                } else {
                    "bigpicture.options.fps_limit_desc"
                };
                hdr("bigpicture.perf.fps_limit", key)
            }
            PickerKind::Vsync { .. } => (
                SharedString::new_static("VSync"),
                Some(t("bigpicture.options.vsync_desc")),
            ),
            PickerKind::SaveInterval { .. } => hdr(
                "bigpicture.options.save_interval",
                "bigpicture.options.save_interval_desc",
            ),
            PickerKind::GameControllerProfile { .. } => {
                (t("bigpicture.options.controller_profile"), None)
            }
            PickerKind::ControllerPreset { .. } => hdr(
                "bigpicture.options.controller_preset_title",
                "bigpicture.options.controller_preset_subtitle",
            ),
            PickerKind::VirtualXboxPad { .. } => hdr(
                "bigpicture.options.virtual_xbox_pad",
                "bigpicture.options.virtual_xbox_pad_desc",
            ),
            PickerKind::ScControllerProfile { .. } => hdr(
                "bigpicture.options.sc_controller_profile",
                "bigpicture.options.sc_controller_profile_desc",
            ),
            PickerKind::RestoreList { .. } => hdr(
                "bigpicture.options.restore_pick_title",
                "bigpicture.options.restore_pick_desc",
            ),
            PickerKind::PerfChoice { row } => (row.title(), None),
            PickerKind::QuickChoice { row } => (Self::quick_choice_title(*row), None),
            PickerKind::EditorChoice { row } => (
                row.label(),
                (*row == EditorRow::HomeShelves).then(|| t("bigpicture.editor.home_shelves_desc")),
            ),
            PickerKind::InstallChoice { row } => (Self::install_choice_title(*row), None),
            PickerKind::ShaderPackAction { pack } => (
                SharedString::from(pack.spec().name),
                Some(t("bigpicture.perf.installed")),
            ),
            PickerKind::OptiscalerAction => (
                SharedString::new_static("OptiScaler"),
                Some(
                    self.perf_studio
                        .as_ref()
                        .and_then(|s| s.optiscaler_version.clone())
                        .unwrap_or_else(|| t("bigpicture.perf.installed")),
                ),
            ),
            PickerKind::OptiscalerOverwrite { file, kind } => {
                let key = match kind {
                    irori_services_media_tuning::ExistingDllKind::Optiscaler => {
                        "bigpicture.perf.opti_overwrite_optiscaler"
                    }
                    _ => "bigpicture.perf.opti_overwrite_other",
                };
                (
                    t("bigpicture.perf.opti_overwrite_title"),
                    Some(t_args(key, &[("file", file.as_str())])),
                )
            }
            PickerKind::DlssSwap => (
                SharedString::new_static("DLSS / NGX"),
                Some(t("bigpicture.perf.dlss_desc")),
            ),
            PickerKind::DlssAntiCheatConfirm {
                game_title,
                anticheat,
                ..
            } => (
                t_args(
                    "bigpicture.perf.dlss_anticheat_title",
                    &[("title", game_title.as_str())],
                ),
                Some(t_args(
                    "bigpicture.perf.dlss_anticheat_desc",
                    &[
                        ("title", game_title.as_str()),
                        ("anticheat", anticheat.as_str()),
                    ],
                )),
            ),
            PickerKind::EndSession { id, restart, .. } => (
                format!(
                    "{} · {}",
                    self.game_title_or_id(id, cx),
                    t(if *restart {
                        "bigpicture.quick.save_and_restart"
                    } else {
                        "bigpicture.overlay.drawer.stop_game"
                    })
                )
                .into(),
                Some(t("bigpicture.quick.unsaved")),
            ),
            PickerKind::GeneratorSwitch(change) => (
                format!("{} → {}", change.before.label(), change.after.label()).into(),
                Some(t(if change.applied {
                    "bigpicture.display.saved_next_session"
                } else {
                    "bigpicture.perf.one_generator"
                })),
            ),
            PickerKind::SteamManaged => hdr(
                "bigpicture.perf.steam_apply",
                "bigpicture.perf.steam_manual",
            ),
            PickerKind::SteamReopen => hdr(
                "bigpicture.perf.steam_saved_ok",
                "bigpicture.perf.steam_closed",
            ),
            PickerKind::SteamApplyConfirm { exit_after } => {
                let running_id = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.scope.game_id())
                    .filter(|id| {
                        irori_ui::backend(cx).is_running(id)
                            || irori_ui::models(cx)
                                .statuses
                                .read(cx)
                                .playing()
                                .any(|game| game == *id)
                    })
                    .cloned();
                let sub = match running_id {
                    Some(id) => t_args(
                        "bigpicture.perf.steam_confirm_close_running",
                        &[("title", self.game_title_or_id(&id, cx).as_str())],
                    ),
                    None => t(if *exit_after {
                        "bigpicture.perf.steam_unsynced_exit_desc"
                    } else {
                        "bigpicture.perf.steam_confirm_close"
                    }),
                };
                (t("bigpicture.perf.steam_apply"), Some(sub))
            }
            PickerKind::ThemeMainTrack { .. } => hdr(
                "bigpicture.media.main_track",
                "bigpicture.media.main_track_desc",
            ),
            PickerKind::RestoreConfirm { .. }
            | PickerKind::Slider { .. }
            | PickerKind::SwitchRunningGame { .. } => (SharedString::new_static(""), None),
        }
    }

    pub(crate) fn render_picker(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.picker.as_ref() else {
            return div().into_any_element();
        };
        if let PickerKind::RestoreConfirm { id, backup_ix } = &state.kind {
            return self.render_restore_confirm(id.clone(), *backup_ix, state.ix.min(1), c, m, cx);
        }
        if matches!(state.kind, PickerKind::SwitchRunningGame { .. }) {
            return self.render_switch_running_game(&state.kind, state.ix.min(2), c, m, cx);
        }
        if let Some(slider) = state.slider.as_ref() {
            return self.render_slider_picker(slider, c, m, cx);
        }
        if let Some(el) = self.try_render_visual_picker(state, c, m, cx) {
            return el;
        }

        let steam = matches!(
            state.kind,
            PickerKind::SteamManaged
                | PickerKind::SteamReopen
                | PickerKind::SteamApplyConfirm { .. }
        );
        let c = c.console_panel(cx);
        let is_dark = c.background.l < 0.5;
        let bg = bp_modal_surface(c, 0.94, 0.98, cx);
        let (title, subtitle) = self.picker_header(&state.kind, cx);
        let opts = self.picker_options(&state.kind, c, cx);
        let active_ix = state.ix.min(opts.len().saturating_sub(1));
        let kind_click = state.kind.clone();
        let is_hud_preset = matches!(
            state.kind,
            PickerKind::PerfChoice {
                row: PerfChoiceRow::HudPreset,
            }
        );

        let rows = opts.into_iter().enumerate().map(|(ix, opt)| {
            let focused = ix == active_ix;
            let k = kind_click.clone();
            let (row_bg, row_bd) = if focused {
                (
                    c.primary.opacity(if is_dark { 0.22 } else { 0.16 }),
                    c.primary,
                )
            } else {
                (c.foreground.opacity(0.04), gpui_kit::transparent_black())
            };
            bp_h_box(0.75, row_bg, row_bd)
                .id(("bp-picker-opt", ix))
                .role(Role::MenuItem)
                .aria_selected(focused)
                .min_w_0()
                .px_4()
                .py_3()
                .gap_3()
                .border_2()
                .cursor_pointer()
                .when(!focused, |d| d.hover(|s| s.bg(c.foreground.opacity(0.08))))
                .when(is_hud_preset, |d| {
                    d.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered
                            && let Some(p) = this.picker.as_mut()
                            && p.ix != ix
                        {
                            p.ix = ix;
                            cx.notify();
                        }
                    }))
                })
                .when_some(opt.dot, |d, color| d.child(bp_dot(0.625, color)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_base()
                                        .font_semibold()
                                        .text_color(c.foreground)
                                        .truncate()
                                        .child(opt.label),
                                )
                                .when_some(opt.badge, |r, badge| {
                                    r.child(bp_chip(
                                        badge,
                                        c.foreground.opacity(0.10),
                                        c.muted_foreground,
                                    ))
                                })
                                .when(opt.locked, |r| {
                                    r.child(
                                        Icon::new(IconName::Lock)
                                            .xsmall()
                                            .text_color(c.muted_foreground),
                                    )
                                }),
                        )
                        .when_some(opt.subtitle, |v, sub| {
                            v.child(bp_muted_xs(sub, c).line_clamp(2))
                        }),
                )
                .when(opt.selected, |d| {
                    d.child(
                        Icon::new(IconName::Check)
                            .small()
                            .flex_shrink_0()
                            .text_color(c.primary),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(p) = this.picker.as_mut() {
                        p.ix = ix;
                    }
                    this.apply_picker_selection(k.clone(), ix, window, cx);
                    this.refocus(window, cx);
                }))
        });

        let list_el = v_flex()
            .id("bp-picker-list")
            .track_scroll(&state.scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .gap_1p5()
            .children(rows);

        let hud_preset_preview = is_hud_preset.then(|| self.hud_preview(active_ix, c, is_dark, cx));

        let wide_preview = hud_preset_preview.is_some() && m.width >= 60.0;
        let dialog = bp_modal_shell(
            "bp-picker-dialog",
            Role::Dialog,
            title.clone(),
            if wide_preview {
                62.0
            } else if steam {
                36.
            } else {
                32.0
            },
            m,
            bg,
            c,
        )
        .max_h(rems(m.height * 0.84))
        .child(
            v_flex()
                .gap_1()
                .when(steam, |d| {
                    d.child(bp_section_cap(
                        t("bigpicture.options.game_options_sub"),
                        c.primary,
                    ))
                })
                .child(
                    bp_title(title, c)
                        .when(steam, |d| d.text_size(rems(1.72)).line_height(rems(2.2))),
                )
                .when_some(subtitle, |v, sub| {
                    v.child(bp_muted(sub, c).when(steam, |d| d.text_base().py_2()))
                }),
        )
        .map(|d| match hud_preset_preview {
            Some(preview) if wide_preview => d.child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_5()
                    .items_stretch()
                    .child(
                        v_flex()
                            .w(rems(25.0))
                            .flex_shrink_0()
                            .h_full()
                            .child(list_el),
                    )
                    .child(preview),
            ),
            Some(preview) => d.child(preview).child(list_el),
            None => d.child(list_el),
        });

        bp_centered_overlay("bp-picker-in", dialog.into_any_element())
    }

    fn hud_preview(
        &self,
        active_ix: usize,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut preview_snap = self.perf_snapshot(cx);
        let hovered_preset = STUDIO_HUD_PRESETS
            .get(active_ix)
            .copied()
            .unwrap_or(preview_snap.hud_profile.preset);
        preview_snap.hud_profile.apply_preset(hovered_preset);
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .justify_center()
            .child(bp_section_cap(
                t("bigpicture.perf.preview"),
                c.muted_foreground,
            ))
            .child(
                super::super::perf_studio::preview::render_hud_preview_stage(
                    &preview_snap,
                    c,
                    is_dark,
                    15.5,
                ),
            )
            .child(bp_muted_xs(hud_preset_desc(hovered_preset), c))
            .into_any_element()
    }

    fn render_restore_confirm(
        &self,
        id: GameId,
        backup_ix: usize,
        choice: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let backups = self.picker_backups(&id, cx);
        let Some(backup) = backups.get(backup_ix) else {
            return div().into_any_element();
        };
        let kind_label = t(if backup.differential {
            "bigpicture.options.backup_diff"
        } else {
            "bigpicture.options.backup_full"
        });
        let comment = backup
            .comment
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| SharedString::from(s.to_string()));
        let (id_cancel, id_confirm) = (id.clone(), id);
        let title = t("bigpicture.options.restore_confirm_title");
        let meta = [
            (
                "bigpicture.options.backup_date",
                format_backup_when(&backup.when),
            ),
            (
                "bigpicture.options.backup_size",
                irori_core::util::format_bytes(backup.bytes).into(),
            ),
            ("bigpicture.options.backup_type", kind_label),
        ];

        let dialog = bp_modal_shell(
            "bp-restore-confirm",
            Role::AlertDialog,
            title.clone(),
            35.0,
            m,
            bp_modal_surface(c, 0.88, 0.96, cx),
            c,
        )
        .border_color(c.foreground.opacity(0.18))
        .child(
            h_flex()
                .items_center()
                .gap_2p5()
                .child(Icon::new(IconName::ArchiveRestore).text_color(c.primary))
                .child(bp_title(title, c)),
        )
        .child(
            bp_v_box(0.75, c.foreground.opacity(0.06), c.foreground.opacity(0.10))
                .p_3p5()
                .gap_2()
                .children(meta.into_iter().map(|(k, v)| bp_meta_row(t(k), v, c)))
                .when_some(comment, |v, note| {
                    v.child(bp_meta_row(t("bigpicture.options.backup_note"), note, c))
                }),
        )
        .child(bp_muted(t("bigpicture.options.restore_confirm_warning"), c).line_height(rems(1.45)))
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(div().flex_1().child(Self::picker_action_row(
                    "bp-restore-cancel",
                    IconName::X,
                    t("bigpicture.uninstall.cancel"),
                    (choice == 0, false),
                    c,
                    move |this, _, cx| {
                        this.return_to_restore_list(id_cancel.clone(), backup_ix, cx)
                    },
                    cx,
                )))
                .child(div().flex_1().child(Self::picker_action_row(
                    "bp-restore-confirm-btn",
                    IconName::ArchiveRestore,
                    t("bigpicture.options.restore_confirm_action"),
                    (choice == 1, true),
                    c,
                    move |this, window, cx| {
                        this.confirm_ludusavi_restore(id_confirm.clone(), backup_ix, window, cx);
                    },
                    cx,
                ))),
        );

        bp_centered_overlay("bp-restore-confirm-in", dialog.into_any_element())
    }
}

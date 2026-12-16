//! Modal list and Ludusavi restore confirmation renderers for `Overlay::Picker`.

use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::super::perf_studio::{STUDIO_HUD_PRESETS, hud_preset_desc};
use super::super::{BigPictureView, Colors};
use crate::layout::Metrics;

use super::*;

impl BigPictureView {
    pub(crate) fn render_picker(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.picker.as_ref() else {
            return div().into_any_element();
        };
        let is_dark = c.background.l < 0.5;
        let bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.88 } else { 0.96 })
        };

        if let PickerKind::RestoreConfirm { id, backup_ix } = &state.kind {
            return self.render_restore_confirm(
                id.clone(),
                *backup_ix,
                state.ix.min(1),
                c,
                m,
                bg,
                cx,
            );
        }
        if let PickerKind::SwitchRunningGame {
            running,
            next,
            platform,
            vanilla,
            with_log,
        } = &state.kind
        {
            return self.render_switch_running_game(
                running.clone(),
                next.clone(),
                *platform,
                *vanilla,
                *with_log,
                state.ix.min(2),
                c,
                m,
                bg,
                cx,
            );
        }
        if let Some(slider) = state.slider.as_ref() {
            return self.render_slider_picker(slider, c, m, bg, cx);
        }

        let (title, subtitle): (SharedString, Option<SharedString>) = match &state.kind {
            PickerKind::PlayStatus { .. } => (
                t("bigpicture.page.play_status"),
                Some(t("bigpicture.picker.status_subtitle")),
            ),
            PickerKind::CompatTool { id } => (
                t("bigpicture.options.compat_tool"),
                (id.runner == Runner::Steam).then(|| t("bigpicture.options.steam_compat_note")),
            ),
            PickerKind::SyncMethod { .. } => (
                t("bigpicture.options.sync"),
                Some(t("bigpicture.options.sync_desc")),
            ),
            PickerKind::FpsLimit { .. } => {
                let snap = self.perf_snapshot(cx);
                let sub = if cfg!(target_os = "linux") && snap.gamescope.is_enabled() {
                    t("bigpicture.perf.fps_gamescope_desc")
                } else if cfg!(target_os = "linux") && super::super::perf_studio::has_mangohud_bin()
                {
                    t("bigpicture.perf.fps_live_desc")
                } else {
                    t("bigpicture.options.fps_limit_desc")
                };
                (t("bigpicture.perf.fps_limit"), Some(sub))
            }
            PickerKind::Vsync { .. } => (
                SharedString::new_static("VSync"),
                Some(t("bigpicture.options.vsync_desc")),
            ),
            PickerKind::SaveInterval { .. } => (
                t("bigpicture.options.save_interval"),
                Some(t("bigpicture.options.save_interval_desc")),
            ),
            PickerKind::RestoreList { .. } => (
                t("bigpicture.options.restore_pick_title"),
                Some(t("bigpicture.options.restore_pick_desc")),
            ),
            PickerKind::RestoreConfirm { .. }
            | PickerKind::Slider { .. }
            | PickerKind::SwitchRunningGame { .. } => (SharedString::new_static(""), None),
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
            PickerKind::OptiscalerAction => {
                let ver = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.optiscaler_version.clone())
                    .unwrap_or_else(|| t("bigpicture.perf.installed"));
                (SharedString::new_static("OptiScaler"), Some(ver))
            }
            PickerKind::OptiscalerOverwrite { file, kind } => {
                let key = match kind {
                    irori_services::ExistingDllKind::Optiscaler => {
                        "bigpicture.perf.opti_overwrite_optiscaler"
                    }
                    _ => "bigpicture.perf.opti_overwrite_other",
                };
                (
                    t("bigpicture.perf.opti_overwrite_title"),
                    Some(t_args(key, &[("file", file.as_str())])),
                )
            }
            PickerKind::SteamApplyConfirm { exit_after } => {
                let running_title = irori_ui::backend(cx)
                    .running_games()
                    .into_iter()
                    .next()
                    .or_else(|| {
                        irori_ui::models(cx)
                            .statuses
                            .read(cx)
                            .playing()
                            .next()
                            .cloned()
                    })
                    .map(|id| {
                        self.find_game(&id)
                            .map(|g| g.title.clone())
                            .unwrap_or_else(|| id.app_name.to_string())
                    });
                let sub = if let Some(running) = running_title {
                    t_args(
                        "bigpicture.perf.steam_confirm_close_running",
                        &[("title", running.as_str())],
                    )
                } else {
                    t(if *exit_after {
                        "bigpicture.perf.steam_unsynced_exit_desc"
                    } else {
                        "bigpicture.perf.steam_confirm_close"
                    })
                };
                (t("bigpicture.perf.steam_apply"), Some(sub))
            }
        };

        let opts = self.picker_options(&state.kind, c, cx);
        let active_ix = state.ix.min(opts.len().saturating_sub(1));
        let kind_click = state.kind.clone();
        let is_hud_preset = matches!(
            state.kind,
            PickerKind::PerfChoice {
                row: PerfChoiceRow::HudPreset,
            }
        );
        let rows: Vec<AnyElement> = opts
            .into_iter()
            .enumerate()
            .map(|(ix, opt)| {
                let focused = ix == active_ix;
                let k = kind_click.clone();
                h_flex()
                    .id(("bp-picker-opt", ix))
                    .role(Role::MenuItem)
                    .aria_selected(focused)
                    .w_full()
                    .min_w_0()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .rounded(rems(0.75))
                    .border_2()
                    .cursor_pointer()
                    .map(|d| {
                        if focused {
                            d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.16 }))
                                .border_color(c.primary)
                        } else {
                            d.bg(c.foreground.opacity(0.04))
                                .border_color(gpui_kit::transparent_black())
                                .hover(|s| s.bg(c.foreground.opacity(0.08)))
                        }
                    })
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
                    .when_some(opt.dot, |d, color| {
                        d.child(div().size_2p5().rounded_full().flex_shrink_0().bg(color))
                    })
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
                                        r.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(c.foreground.opacity(0.10))
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(c.muted_foreground)
                                                .child(badge),
                                        )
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
                                v.child(
                                    div()
                                        .text_xs()
                                        .text_color(c.muted_foreground)
                                        .line_clamp(2)
                                        .child(sub),
                                )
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
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let list_el = v_flex()
            .id("bp-picker-list")
            .track_scroll(&state.scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .gap_1p5()
            .children(rows);

        let hud_preset_preview: Option<AnyElement> = is_hud_preset.then(|| {
            let mut preview_snap = self.perf_snapshot(cx);
            let hovered_preset = STUDIO_HUD_PRESETS
                .get(active_ix)
                .copied()
                .unwrap_or(preview_snap.hud_profile.preset);
            preview_snap.hud_profile.apply_preset(hovered_preset);
            let preset_desc = hud_preset_desc(hovered_preset);
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .font_bold()
                        .text_color(c.muted_foreground)
                        .child(SharedString::from(
                            t("bigpicture.perf.preview").to_uppercase(),
                        )),
                )
                .child(
                    super::super::perf_studio::preview::render_hud_preview_stage(
                        &preview_snap,
                        c,
                        is_dark,
                        15.5,
                    ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(preset_desc),
                )
                .into_any_element()
        });

        let wide_preview = hud_preset_preview.is_some() && m.width >= 60.0;
        let dialog = v_flex()
            .id("bp-picker-dialog")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .w(rems(if wide_preview { 62.0 } else { 32.0 }))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .max_h(rems(m.height * 0.84))
            .p_6()
            .gap_4()
            .rounded(rems(1.1))
            .bg(bg)
            .border_1()
            .border_color(c.foreground.opacity(0.16))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_extrabold()
                            .text_color(c.foreground)
                            .child(title),
                    )
                    .when_some(subtitle, |v, sub| {
                        v.child(div().text_sm().text_color(c.muted_foreground).child(sub))
                    }),
            )
            .map(|d| {
                if let Some(preview) = hud_preset_preview {
                    if wide_preview {
                        d.child(
                            h_flex()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .gap_5()
                                .items_stretch()
                                .child(
                                    div()
                                        .w(rems(25.0))
                                        .flex_shrink_0()
                                        .h_full()
                                        .flex()
                                        .flex_col()
                                        .child(list_el),
                                )
                                .child(preview),
                        )
                    } else {
                        d.child(preview).child(list_el)
                    }
                } else {
                    d.child(list_el)
                }
            });

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-picker-in", dialog))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_restore_confirm(
        &self,
        id: GameId,
        backup_ix: usize,
        choice: usize,
        c: Colors,
        m: Metrics,
        bg: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(backup) = self.picker_backups(&id).get(backup_ix) else {
            return div().into_any_element();
        };
        let when = format_backup_when(&backup.when);
        let size = irori_core::util::format_bytes(backup.bytes);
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
        let id_cancel = id.clone();
        let id_confirm = id.clone();

        let meta_row = |label: SharedString, val: SharedString| {
            h_flex()
                .w_full()
                .justify_between()
                .gap_3()
                .child(div().text_xs().text_color(c.muted_foreground).child(label))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(val),
                )
        };

        let dialog = v_flex()
            .id("bp-restore-confirm")
            .role(Role::AlertDialog)
            .aria_label(t("bigpicture.options.restore_confirm_title"))
            .w(rems(35.0))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .p_6()
            .gap_4()
            .rounded(rems(1.1))
            .bg(bg)
            .border_1()
            .border_color(c.foreground.opacity(0.18))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(Icon::new(IconName::ArchiveRestore).text_color(c.primary))
                    .child(
                        div()
                            .text_xl()
                            .font_extrabold()
                            .text_color(c.foreground)
                            .child(t("bigpicture.options.restore_confirm_title")),
                    ),
            )
            .child(
                v_flex()
                    .p_3p5()
                    .gap_2()
                    .rounded(rems(0.75))
                    .bg(c.foreground.opacity(0.06))
                    .border_1()
                    .border_color(c.foreground.opacity(0.10))
                    .child(meta_row(t("bigpicture.options.backup_date"), when))
                    .child(meta_row(t("bigpicture.options.backup_size"), size.into()))
                    .child(meta_row(t("bigpicture.options.backup_type"), kind_label))
                    .when_some(comment, |v, note| {
                        v.child(meta_row(t("bigpicture.options.backup_note"), note))
                    }),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(rems(1.45))
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.options.restore_confirm_warning")),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(div().flex_1().child(Self::overlay_row(
                        "bp-restore-cancel".into(),
                        IconName::X,
                        t("bigpicture.uninstall.cancel"),
                        choice == 0,
                        false,
                        false,
                        c,
                        move |this, _, cx| {
                            this.return_to_restore_list(id_cancel.clone(), backup_ix, cx);
                        },
                        cx,
                    )))
                    .child(div().flex_1().child(Self::overlay_row(
                        "bp-restore-confirm-btn".into(),
                        IconName::ArchiveRestore,
                        t("bigpicture.options.restore_confirm_action"),
                        choice == 1,
                        true,
                        false,
                        c,
                        move |this, window, cx| {
                            this.confirm_ludusavi_restore(
                                id_confirm.clone(),
                                backup_ix,
                                window,
                                cx,
                            );
                        },
                        cx,
                    ))),
            );

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-restore-confirm-in", dialog))
            .into_any_element()
    }
}

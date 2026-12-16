//! Controller input handling and selection application for `Overlay::Picker`.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, ScrollHandle, Window};
use irori_core::{GameId, HudVsync, WineInstallation};
use irori_services::PlayStatus;
use irori_ui::i18n::{t, t_args};

use super::super::perf_studio::{
    active_frame_gen_method, fps_cap_options, visible_frame_gen_methods,
};
use super::super::{BigPictureView, PageView};
use crate::gamepad::GamepadInput;

use super::*;

impl BigPictureView {
    pub(crate) fn picker_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = self.picker.as_ref().map(|p| p.kind.clone()) else {
            self.close_picker(cx);
            return;
        };
        if let PickerKind::Slider { row } = kind {
            let (min, max) = row.bounds();
            let cur = self
                .picker
                .as_ref()
                .and_then(|p| p.slider.as_ref())
                .map_or(min, |s| s.value);
            match input {
                GamepadInput::Left => {
                    self.set_slider_value(cur.saturating_sub(5).max(min), window, cx);
                }
                GamepadInput::Right => {
                    self.set_slider_value((cur + 5).min(max), window, cx);
                }
                GamepadInput::PrevPage => {
                    self.set_slider_value(cur.saturating_sub(1).max(min), window, cx);
                }
                GamepadInput::NextPage => {
                    self.set_slider_value((cur + 1).min(max), window, cx);
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    self.close_picker(cx);
                }
                GamepadInput::Back | GamepadInput::Menu => {
                    self.cancel_slider_picker(cx);
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        if let PickerKind::RestoreConfirm { id, backup_ix } = kind {
            let choice = self.picker.as_ref().map_or(0, |p| p.ix).min(1);
            match input {
                GamepadInput::Left
                | GamepadInput::Right
                | GamepadInput::Up
                | GamepadInput::Down => {
                    if let Some(p) = self.picker.as_mut() {
                        p.ix = 1 - choice;
                    }
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    if choice == 1 {
                        self.confirm_ludusavi_restore(id, backup_ix, window, cx);
                    } else {
                        self.return_to_restore_list(id, backup_ix, cx);
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => {
                    self.return_to_restore_list(id, backup_ix, cx);
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        let len = match &kind {
            PickerKind::PlayStatus { .. } => PlayStatus::ALL.len() + 1,
            PickerKind::CompatTool { id } => self.picker_wine_builds(id).len() + 1,
            PickerKind::SyncMethod { .. } => SyncMethod::ALL.len(),
            PickerKind::FpsLimit { .. } => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                fps_cap_options(cur).len()
            }
            PickerKind::Vsync { .. } => HudVsync::ALL.len(),
            PickerKind::SaveInterval { .. } => SAVE_INTERVALS.len(),
            PickerKind::RestoreList { id } => self.picker_backups(id).len(),
            PickerKind::RestoreConfirm { .. } => 2,
            PickerKind::PerfChoice { row } => {
                if *row == PerfChoiceRow::FpsLimit {
                    let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                    fps_cap_options(cur).len()
                } else if *row == PerfChoiceRow::FgMethod {
                    let fg_status = self
                        .perf_studio
                        .as_ref()
                        .map(|s| s.frame_gen_status.clone())
                        .unwrap_or_default();
                    let snap = self.perf_snapshot(cx);
                    let cur = active_frame_gen_method(&snap.lsfg, &snap.afmf);
                    visible_frame_gen_methods(&fg_status, cur).len()
                } else {
                    row.option_count()
                }
            }
            PickerKind::QuickChoice { row } => self.quick_choice_options(*row, cx).len(),
            PickerKind::EditorChoice { row } => self.editor_choice_options(*row).len(),
            PickerKind::InstallChoice { row } => self.install_choice_options(*row).len(),
            PickerKind::Slider { .. } => 0,
            PickerKind::ShaderPackAction { .. } => 2,
            PickerKind::OptiscalerAction => 3,
            PickerKind::OptiscalerOverwrite { .. } => 2,
            PickerKind::SteamApplyConfirm { exit_after } => {
                if *exit_after {
                    3
                } else {
                    2
                }
            }
            PickerKind::SwitchRunningGame { .. } => 3,
        };
        let last = len.saturating_sub(1);
        match input {
            GamepadInput::Up => {
                if let Some(p) = self.picker.as_mut() {
                    p.ix = p.ix.saturating_sub(1);
                    p.scroll.scroll_to_item(p.ix);
                }
            }
            GamepadInput::Down => {
                if let Some(p) = self.picker.as_mut() {
                    p.ix = (p.ix + 1).min(last);
                    p.scroll.scroll_to_item(p.ix);
                }
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                let ix = self.picker.as_ref().map_or(0, |p| p.ix).min(last);
                self.apply_picker_selection(kind, ix, window, cx);
            }
            GamepadInput::Back | GamepadInput::Menu => {
                self.close_picker(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn return_to_restore_list(
        &mut self,
        id: GameId,
        backup_ix: usize,
        cx: &mut Context<Self>,
    ) {
        let return_overlay = self.captured_return_overlay();
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(backup_ix);
        self.picker = Some(PickerState {
            kind: PickerKind::RestoreList { id },
            ix: backup_ix,
            scroll,
            slider: None,
            return_overlay,
        });
        cx.notify();
    }

    pub(crate) fn apply_picker_selection(
        &mut self,
        kind: PickerKind,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        match kind {
            PickerKind::PlayStatus { id } => {
                let next = if ix == 0 {
                    None
                } else {
                    PlayStatus::ALL.get(ix - 1).copied()
                };
                irori_ui::play_status::set(&id, next, cx);
                self.close_picker(cx);
            }
            PickerKind::CompatTool { id } => {
                let chosen = if ix == 0 {
                    WineInstallation::default()
                } else {
                    self.picker_wine_builds(&id)
                        .get(ix - 1)
                        .cloned()
                        .unwrap_or_default()
                };
                self.mutate_page_game_settings(id, move |gs| gs.wine_version = chosen, cx);
                self.close_picker(cx);
            }
            PickerKind::SyncMethod { id } => {
                if let Some(&method) = SyncMethod::ALL.get(ix) {
                    self.mutate_page_game_settings(id, move |gs| method.apply(gs), cx);
                }
                self.close_picker(cx);
            }
            PickerKind::FpsLimit { .. } => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                if let Some(&cap) = fps_cap_options(cur).get(ix) {
                    self.set_unified_fps_limit(cap, cx);
                }
                self.close_picker(cx);
            }
            PickerKind::Vsync { .. } => {
                if let Some(&vsync) = HudVsync::ALL.get(ix) {
                    self.mutate_hud_profile(false, None, move |p| p.vsync = vsync, false, cx);
                }
                self.close_picker(cx);
            }
            PickerKind::SaveInterval { id } => {
                if let Some(&mins) = SAVE_INTERVALS.get(ix) {
                    self.mutate_page_game_settings(id, move |gs| gs.ludusavi_interval = mins, cx);
                }
                self.close_picker(cx);
            }
            PickerKind::RestoreList { id } => {
                if self.picker_backups(&id).get(ix).is_some() {
                    let return_overlay = self.captured_return_overlay();
                    self.picker = Some(PickerState {
                        kind: PickerKind::RestoreConfirm { id, backup_ix: ix },
                        ix: 0,
                        scroll: ScrollHandle::new(),
                        slider: None,
                        return_overlay,
                    });
                    cx.notify();
                } else {
                    self.close_picker(cx);
                }
            }
            PickerKind::RestoreConfirm { .. } | PickerKind::Slider { .. } => {}
            PickerKind::PerfChoice { row } => {
                self.perf_studio_set_choice(row, ix, cx);
                self.close_picker(cx);
            }
            PickerKind::QuickChoice { row } => {
                self.apply_quick_choice(row, ix, window, cx);
                self.close_picker(cx);
            }
            PickerKind::EditorChoice { row } => {
                self.editor_apply_choice(row, ix, cx);
                if row != EditorRow::HomeShelves {
                    self.close_picker(cx);
                }
            }
            PickerKind::InstallChoice { row } => {
                self.apply_install_choice(row, ix, cx);
                self.close_picker(cx);
            }
            PickerKind::ShaderPackAction { pack } => {
                self.close_picker(cx);
                if ix == 1 {
                    self.uninstall_perf_shader_pack(pack, cx);
                } else {
                    self.install_perf_shader_pack(pack, cx);
                }
            }
            PickerKind::OptiscalerAction => {
                let currently_enabled = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.optiscaler_enabled == Some(true));
                self.close_picker(cx);
                match ix {
                    0 => self.toggle_perf_optiscaler_enabled(!currently_enabled, cx),
                    1 => self.install_perf_optiscaler(true, cx),
                    2 => self.remove_perf_optiscaler(cx),
                    _ => {}
                }
            }
            PickerKind::OptiscalerOverwrite { .. } => {
                self.close_picker(cx);
                if ix == 1 {
                    self.install_perf_optiscaler(true, cx);
                }
            }
            PickerKind::SteamApplyConfirm { exit_after } => {
                self.close_picker(cx);
                if exit_after {
                    match ix {
                        0 => {
                            self.trigger_perf_steam_apply(true, cx);
                            if let Some(page) = self.page.as_mut() {
                                page.view = PageView::Hero;
                            }
                        }
                        1 => {
                            if let Some(page) = self.page.as_mut() {
                                page.view = PageView::Hero;
                            }
                        }
                        _ => {}
                    }
                } else if ix == 1 {
                    self.trigger_perf_steam_apply(true, cx);
                }
            }
            PickerKind::SwitchRunningGame {
                running,
                next,
                platform,
                vanilla,
                with_log,
            } => {
                self.close_picker(cx);
                match ix {
                    1 => self.switch_running_game_and_launch(
                        running, next, platform, vanilla, with_log, window, cx,
                    ),
                    2 => self.resume_running_game(running, window, cx),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn confirm_ludusavi_restore(
        &mut self,
        id: GameId,
        backup_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backup) = self.picker_backups(&id).get(backup_ix).cloned() else {
            self.close_picker(cx);
            return;
        };
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        self.close_picker(cx);
        if let Some(page) = self.page.as_mut() {
            page.ludusavi_busy = true;
        }
        window.push_notification(
            Notification::info(t("bigpicture.options.restore_started")).title(title.clone()),
            cx,
        );
        let b = irori_ui::backend(cx);
        let target_id = id.clone();
        let backup_id = backup.id.clone();
        let task = irori_ui::run(cx, async move {
            let res = b.restore_saves(&target_id, &backup_id, false).await;
            let refreshed = b.ludusavi_backups(&target_id).await.ok();
            Ok::<_, anyhow::Error>((res, refreshed))
        });
        let ui_task = cx.spawn_in(window, async move |this, cx| {
            let Ok((res, refreshed)) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(page) = this.page.as_mut()
                    && page.id == id
                {
                    page.ludusavi_busy = false;
                    if let Some(backups) = refreshed {
                        page.extras.ludusavi_backups = Some(backups);
                    }
                }
                match res {
                    Ok(done) => {
                        let size = irori_core::util::format_bytes(done.bytes);
                        let msg = t_args(
                            "bigpicture.options.restore_done",
                            &[("files", &done.files.to_string()), ("size", &size)],
                        );
                        window.push_notification(Notification::success(msg).title(title), cx);
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::warning(t_args(
                                "bigpicture.options.restore_failed",
                                &[("error", &format!("{err:#}"))],
                            ))
                            .title(title),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        });
        if let Some(page) = self.page.as_mut() {
            page._ludusavi_task = Some(ui_task);
        }
    }
}

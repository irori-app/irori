//! Controller input handling and selection application for `Overlay::Picker`.

use gpui_kit::{Context, Window};
use irori_core::GameId;
use irori_services::PlayStatus;
use irori_settings_schema::{
    HudVsync,
    controller_prefs::{DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF, GameRemapPreset},
};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::hooks::BpHostAction;

use super::*;
use crate::BpTuningView;
use crate::perf_studio::fps_cap_options;

impl BpTuningView {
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
                GamepadInput::Left
                | GamepadInput::Right
                | GamepadInput::PrevPage
                | GamepadInput::NextPage => {
                    let delta: i32 = match input {
                        GamepadInput::Left => -5,
                        GamepadInput::Right => 5,
                        GamepadInput::PrevPage => -1,
                        _ => 1,
                    };
                    let next = (cur as i32 + delta).clamp(min as i32, max as i32) as u32;
                    self.set_slider_value(next, window, cx);
                }
                GamepadInput::Confirm | GamepadInput::Alt => self.close_picker(cx),
                GamepadInput::Back | GamepadInput::Menu => self.cancel_slider_picker(cx),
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
                GamepadInput::Confirm | GamepadInput::Alt if choice == 1 => {
                    self.confirm_ludusavi_restore(id, backup_ix, window, cx);
                }
                GamepadInput::Confirm
                | GamepadInput::Alt
                | GamepadInput::Back
                | GamepadInput::Menu => self.return_to_restore_list(id, backup_ix, cx),
                _ => {}
            }
            cx.notify();
            return;
        }

        let len = match &kind {
            PickerKind::SwitchRunningGame { .. } => 3,
            _ => self.picker_options(&kind, Colors::base(cx), cx).len(),
        };
        let last = len.saturating_sub(1);
        let visual_row = match kind {
            PickerKind::EditorChoice { row } if super::visual::is_visual_editor_picker(&kind) => {
                Some(row)
            }
            _ => None,
        };
        if visual_row == Some(EditorRow::Accent) {
            self.handle_accent_picker_input(input, last, window, cx);
            cx.notify();
            return;
        }
        if visual_row == Some(EditorRow::BackdropOpacity) {
            self.handle_backdrop_opacity_picker_input(input, last, window, cx);
            cx.notify();
            return;
        }
        match input {
            GamepadInput::Up | GamepadInput::Down | GamepadInput::Left | GamepadInput::Right
                if visual_row.is_some()
                    || matches!(input, GamepadInput::Up | GamepadInput::Down) =>
            {
                let rem = window.rem_size();
                let size = irori_ui::style::visible_size(window);
                let metrics = irori_ui_bigpicture::layout::Metrics::styled(
                    size.width / rem,
                    size.height / rem,
                    Default::default(),
                );
                let cols = visual_row
                    .map(|row| super::visual::visual_picker_cols(row, metrics))
                    .unwrap_or(1)
                    .max(1);
                let mut next_ix = None;
                if let Some(p) = self.picker.as_mut() {
                    let prev = p.ix;
                    p.ix = if visual_row.is_some() {
                        match input {
                            GamepadInput::Left => prev.saturating_sub(1),
                            GamepadInput::Right => (prev + 1).min(last),
                            GamepadInput::Up => prev.checked_sub(cols).unwrap_or(prev),
                            GamepadInput::Down => {
                                if prev + cols <= last {
                                    prev + cols
                                } else if prev / cols < last / cols {
                                    last
                                } else {
                                    prev
                                }
                            }
                            _ => prev,
                        }
                    } else if matches!(input, GamepadInput::Up | GamepadInput::Left) {
                        prev.saturating_sub(1)
                    } else {
                        (prev + 1).min(last)
                    };
                    p.scroll.scroll_to_item(p.ix);
                    if p.ix != prev {
                        next_ix = Some(p.ix);
                    }
                }
                if let (Some(row), Some(ix)) = (visual_row, next_ix) {
                    self.host
                        .run_app_action(BpHostAction::PreviewEditorChoice { row, ix }, cx);
                }
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                let ix = self.picker.as_ref().map_or(0, |p| p.ix).min(last);
                self.apply_picker_selection(kind, ix, window, cx);
            }
            GamepadInput::Back | GamepadInput::Menu => {
                if visual_row.is_some() {
                    self.cancel_visual_picker(cx);
                } else {
                    self.close_picker(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn cancel_visual_picker(&mut self, cx: &mut Context<Self>) {
        self.host
            .run_app_action(BpHostAction::CancelVisualPicker, cx);
        self.close_picker(cx);
    }

    pub(super) fn commit_visual_picker_history(&mut self, cx: &mut Context<Self>) {
        self.host
            .run_app_action(BpHostAction::CommitVisualPickerHistory, cx);
    }

    fn handle_accent_picker_input(
        &mut self,
        input: GamepadInput,
        last: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_hue = self.picker.as_ref().is_some_and(|p| p.accent_hue_focus);
        if on_hue {
            let deg = self.picker.as_ref().map_or(24, |p| p.accent_hue_deg);
            match input {
                GamepadInput::Up => {
                    if let Some(p) = self.picker.as_mut() {
                        p.accent_hue_focus = false;
                    }
                }
                GamepadInput::Left
                | GamepadInput::Right
                | GamepadInput::PrevPage
                | GamepadInput::NextPage => {
                    let delta: i32 = match input {
                        GamepadInput::Left => -5,
                        GamepadInput::Right => 5,
                        GamepadInput::PrevPage => -1,
                        _ => 1,
                    };
                    let next = (deg as i32 + delta).rem_euclid(360) as u16;
                    self.editor_apply_accent_hue(next, cx);
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    self.editor_apply_accent_hue(deg, cx);
                    self.commit_visual_picker_history(cx);
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
                    self.close_picker(cx);
                }
                GamepadInput::Back | GamepadInput::Menu => self.cancel_visual_picker(cx),
                _ => {}
            }
            return;
        }
        match input {
            GamepadInput::Left | GamepadInput::Right => {
                let mut next_ix = None;
                if let Some(p) = self.picker.as_mut() {
                    let prev = p.ix;
                    p.ix = if input == GamepadInput::Left {
                        prev.saturating_sub(1)
                    } else {
                        (prev + 1).min(last)
                    };
                    if p.ix != prev {
                        next_ix = Some(p.ix);
                    }
                }
                if let Some(ix) = next_ix {
                    if let Some(Some(rgb)) = ix.checked_sub(1).and_then(|i| {
                        irori_ui_bigpicture::theme::looks::accent_options()
                            .get(i)
                            .copied()
                    }) && let Some(p) = self.picker.as_mut()
                    {
                        p.accent_hue_deg = irori_ui_bigpicture::theme::looks::hue_from_rgb(rgb);
                    }
                    self.host.run_app_action(
                        BpHostAction::PreviewEditorChoice {
                            row: EditorRow::Accent,
                            ix,
                        },
                        cx,
                    );
                }
            }
            GamepadInput::Down => {
                let deg = self.picker.as_ref().map_or(24, |p| p.accent_hue_deg);
                if let Some(p) = self.picker.as_mut() {
                    p.accent_hue_focus = true;
                }
                self.editor_apply_accent_hue(deg, cx);
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                let ix = self.picker.as_ref().map_or(0, |p| p.ix).min(last);
                self.apply_picker_selection(
                    PickerKind::EditorChoice {
                        row: EditorRow::Accent,
                    },
                    ix,
                    window,
                    cx,
                );
            }
            GamepadInput::Back | GamepadInput::Menu => self.cancel_visual_picker(cx),
            _ => {}
        }
    }

    fn handle_backdrop_opacity_picker_input(
        &mut self,
        input: GamepadInput,
        last: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_slider = self
            .picker
            .as_ref()
            .is_some_and(|p| p.backdrop_opacity_slider_focus);
        if on_slider {
            let pct = self.picker.as_ref().map_or(100, |p| p.backdrop_opacity_pct);
            match input {
                GamepadInput::Up => {
                    if let Some(p) = self.picker.as_mut() {
                        p.backdrop_opacity_slider_focus = false;
                    }
                }
                GamepadInput::Left
                | GamepadInput::Right
                | GamepadInput::PrevPage
                | GamepadInput::NextPage => {
                    let delta: i16 = match input {
                        GamepadInput::Left => -5,
                        GamepadInput::Right => 5,
                        GamepadInput::PrevPage => -1,
                        _ => 1,
                    };
                    let next = (i16::from(pct) + delta).clamp(0, 100) as u8;
                    self.editor_apply_backdrop_opacity(Some(next), cx);
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    self.editor_apply_backdrop_opacity(Some(pct), cx);
                    self.commit_visual_picker_history(cx);
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
                    self.close_picker(cx);
                }
                GamepadInput::Back | GamepadInput::Menu => self.cancel_visual_picker(cx),
                _ => {}
            }
            return;
        }
        match input {
            GamepadInput::Left | GamepadInput::Right => {
                let mut next_ix = None;
                if let Some(p) = self.picker.as_mut() {
                    let prev = p.ix;
                    p.ix = if input == GamepadInput::Left {
                        prev.saturating_sub(1)
                    } else {
                        (prev + 1).min(last)
                    };
                    if p.ix != prev {
                        next_ix = Some(p.ix);
                    }
                }
                if let Some(ix) = next_ix {
                    if let Some(Some(preset_pct)) =
                        irori_ui_bigpicture::backdrop_style::BACKDROP_OPACITY_PRESETS
                            .get(ix)
                            .copied()
                        && let Some(p) = self.picker.as_mut()
                    {
                        p.backdrop_opacity_pct = preset_pct;
                    }
                    self.host.run_app_action(
                        BpHostAction::PreviewEditorChoice {
                            row: EditorRow::BackdropOpacity,
                            ix,
                        },
                        cx,
                    );
                }
            }
            GamepadInput::Down => {
                let pct = self.picker.as_ref().map_or(100, |p| p.backdrop_opacity_pct);
                if let Some(p) = self.picker.as_mut() {
                    p.backdrop_opacity_slider_focus = true;
                }
                self.editor_apply_backdrop_opacity(Some(pct), cx);
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                let ix = self.picker.as_ref().map_or(0, |p| p.ix).min(last);
                self.apply_picker_selection(
                    PickerKind::EditorChoice {
                        row: EditorRow::BackdropOpacity,
                    },
                    ix,
                    window,
                    cx,
                );
            }
            GamepadInput::Back | GamepadInput::Menu => self.cancel_visual_picker(cx),
            _ => {}
        }
    }

    pub(super) fn return_to_restore_list(
        &mut self,
        id: GameId,
        backup_ix: usize,
        cx: &mut Context<Self>,
    ) {
        self.replace_picker(PickerKind::RestoreList { id }, backup_ix, false, cx);
    }

    pub fn apply_picker_selection(
        &mut self,
        kind: PickerKind,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
        match kind {
            PickerKind::PlayStatus { id } => {
                let next = ix
                    .checked_sub(1)
                    .and_then(|i| PlayStatus::ALL.get(i).copied());
                irori_ui::play_status::set(&id, next, cx);
            }
            PickerKind::CompatTool { id } => {
                let chosen = ix
                    .checked_sub(1)
                    .and_then(|i| self.picker_wine_builds(&id, cx).get(i).cloned())
                    .unwrap_or_default();
                self.mutate_page_game_settings(id, move |gs| gs.wine_version = chosen, cx);
            }
            PickerKind::SyncMethod { id } => {
                if let Some(&method) = SyncMethod::ALL.get(ix) {
                    self.mutate_page_game_settings(id, move |gs| method.apply(gs), cx);
                }
            }
            PickerKind::FpsLimit { .. } => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                if let Some(&cap) = fps_cap_options(cur).get(ix) {
                    self.set_unified_fps_limit(cap, cx);
                }
            }
            PickerKind::Vsync { .. } => {
                if let Some(&vsync) = HudVsync::ALL.get(ix) {
                    self.mutate_hud_profile(false, None, move |p| p.vsync = vsync, false, cx);
                }
            }
            PickerKind::SaveInterval { id } => {
                if let Some(&mins) = SAVE_INTERVALS.get(ix) {
                    self.mutate_page_game_settings(id, move |gs| gs.ludusavi_interval = mins, cx);
                }
            }
            PickerKind::GameControllerProfile { id } => {
                let next = match ix {
                    0 => String::new(),
                    1 => GAME_PROFILE_OFF.to_owned(),
                    2 => DEFAULT_GAME_PROFILE_ID.to_owned(),
                    other => {
                        let profiles = &irori_ui::models(cx)
                            .settings
                            .read(cx)
                            .app
                            .controller
                            .game_profiles;
                        let Some(p) = profiles.get(other.saturating_sub(3)) else {
                            self.close_picker(cx);
                            return;
                        };
                        p.id.clone()
                    }
                };
                self.mutate_page_game_settings(id, move |gs| gs.controller_profile = next, cx);
            }
            PickerKind::ControllerPreset { id } => {
                if let Some(&preset) = GameRemapPreset::ALL.get(ix) {
                    self.create_and_assign_controller_preset(id, preset, cx);
                }
            }
            PickerKind::VirtualXboxPad { id } => {
                let next = match ix {
                    1 => Some(true),
                    2 => Some(false),
                    _ => None,
                };
                self.mutate_page_game_settings(id, move |gs| gs.virtual_xbox_pad = next, cx);
            }
            PickerKind::ScControllerProfile { id } => {
                let next = ix.checked_sub(1).and_then(|i| {
                    let snap = self.host.read_snapshot(cx);
                    (snap.page_game_id.as_ref() == Some(&id))
                        .then(|| snap.page_sc_profiles.get(i).cloned())
                        .flatten()
                });
                self.mutate_page_game_settings(id, move |gs| gs.sc_controller_profile = next, cx);
            }
            PickerKind::RestoreList { id } => {
                if self.picker_backups(&id, cx).get(ix).is_some() {
                    self.replace_picker(
                        PickerKind::RestoreConfirm { id, backup_ix: ix },
                        0,
                        false,
                        cx,
                    );
                    return;
                }
            }
            PickerKind::ThemeMainTrack { id, tracks } => {
                self.choose_main_track(id, &tracks, ix, cx);
            }
            PickerKind::RestoreConfirm { .. } | PickerKind::Slider { .. } => return,
            PickerKind::PerfChoice { row } => {
                self.perf_studio_set_choice(row, ix, cx);
                if self
                    .picker
                    .as_ref()
                    .is_some_and(|p| matches!(p.kind, PickerKind::GeneratorSwitch(_)))
                {
                    return;
                }
            }
            PickerKind::GeneratorSwitch(change) => return self.confirm_generator(change, ix, cx),
            PickerKind::QuickChoice { row } => self.apply_quick_choice(row, ix, window, cx),
            PickerKind::EditorChoice { row } => {
                self.host.apply_editor_choice(row, ix, cx);
                if row == EditorRow::HomeShelves {
                    return;
                }
                self.commit_visual_picker_history(cx);
            }
            PickerKind::InstallChoice { row } => self.host.apply_install_choice(row, ix, cx),
            PickerKind::ShaderPackAction { pack } => {
                self.close_picker(cx);
                if ix == 1 {
                    self.uninstall_perf_shader_pack(pack, cx);
                } else {
                    self.install_perf_shader_pack(pack, cx);
                }
                return;
            }
            PickerKind::OptiscalerAction => return self.apply_optiscaler_action_picker(ix, cx),
            PickerKind::OptiscalerOverwrite { .. } => {
                self.close_picker(cx);
                if ix == 1 {
                    self.install_perf_optiscaler(true, cx);
                }
                return;
            }
            PickerKind::DlssSwap => return self.handle_dlss_picker_choice(ix, cx),
            PickerKind::DlssAntiCheatConfirm { action, .. } => {
                return self.apply_dlss_confirm_picker(action, ix, cx);
            }
            PickerKind::EndSession {
                id,
                started,
                restart,
            } => {
                self.close_picker(cx);
                if ix == 1 {
                    self.finish_game_session(id, started, restart, cx);
                }
                return;
            }
            PickerKind::SteamManaged
            | PickerKind::SteamReopen
            | PickerKind::SteamApplyConfirm { .. } => {
                self.apply_steam_choice(kind, ix, cx);
                return;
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
                    1 => self.host.run_action(
                        BpHostAction::SwitchRunningGame {
                            running,
                            next,
                            platform,
                            vanilla,
                            with_log,
                        },
                        window,
                        cx,
                    ),
                    2 => self
                        .host
                        .run_action(BpHostAction::ResumeRunningGame(running), window, cx),
                    _ => {}
                }
                return;
            }
        }
        self.close_picker(cx);
    }

    fn choose_main_track(&self, id: GameId, tracks: &[String], ix: usize, cx: &mut Context<Self>) {
        let next = ix.checked_sub(1).and_then(|i| tracks.get(i).cloned());
        let mut o = irori_ui::models(cx)
            .library
            .read(cx)
            .user
            .overrides
            .get(&id.key())
            .cloned()
            .unwrap_or_default();
        o.set_preview_audio_main_track(next.as_deref());
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.set_game_overrides(&id, o).await;
        })
        .detach();
    }

    fn apply_steam_choice(&mut self, kind: PickerKind, ix: usize, cx: &mut Context<Self>) {
        match kind {
            PickerKind::SteamManaged => match ix {
                0 => {
                    self.copy_steam_launch_options(cx);
                    if let Some(p) = self.picker.as_mut() {
                        p.ix = 1;
                    }
                }
                1 => {
                    self.close_picker(cx);
                    if let Some(st) = self.perf_studio.as_mut() {
                        st.verifying_apply = st.scope.game_id().cloned();
                    }
                    self.refresh_perf_game_probes(cx);
                }
                _ => self.close_picker(cx),
            },
            PickerKind::SteamReopen => {
                self.close_picker(cx);
                if ix == 0 {
                    self.retry_reopen_steam(cx);
                }
            }
            PickerKind::SteamApplyConfirm { exit_after } => {
                self.close_picker(cx);
                if exit_after {
                    if ix == 0 {
                        self.trigger_perf_steam_apply(true, cx);
                        if let Some(st) = self.perf_studio.as_mut() {
                            st.exit_after_apply = st.busy_label.is_some();
                        }
                    }
                    if ix == 1 {
                        self.host.exit_page_options_to_hero(cx);
                    }
                } else if ix == 1 {
                    self.trigger_perf_steam_apply(true, cx);
                }
            }
            _ => {}
        }
    }

    fn finish_game_session(
        &mut self,
        id: irori_core::GameId,
        started: std::time::Instant,
        restart: bool,
        cx: &mut Context<Self>,
    ) {
        self.host.set_overlay(None, cx);
        let task = irori_ui_bigpicture::overlay_state::finish_session(id, started, restart, cx);
        cx.spawn(async move |this, cx| match task.await {
            Ok(()) if restart => {
                this.update(cx, |this, cx| this.host.set_enhancer_restart(false, cx))
                    .ok();
            }
            Err(err) => {
                tracing::warn!(?err, "could not end game session");
            }
            _ => {}
        })
        .detach();
    }

    fn create_and_assign_controller_preset(
        &mut self,
        id: GameId,
        preset: GameRemapPreset,
        cx: &mut Context<Self>,
    ) {
        let pads: Vec<(
            String,
            irori_settings_schema::controller_prefs::SdlControllerProfile,
        )> = irori_ui::gamepad::model(cx)
            .map(|m| {
                m.read(cx)
                    .controllers()
                    .iter()
                    .map(|pad| (pad.identity().profile_key(), pad.sdl_profile()))
                    .collect()
            })
            .unwrap_or_default();
        let keys: Vec<String> = pads.iter().map(|(k, _)| k.clone()).collect();
        let name = preset.default_name().to_owned();

        let mut preview = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .controller
            .clone();
        for (k, sdl) in &pads {
            preview
                .sdl_profiles
                .entry(k.clone())
                .or_insert_with(|| sdl.clone());
        }
        let created_id = preview.create_game_profile_with_preset(&name, &keys, preset);

        let mut effective = self.effective_game_settings(&id, cx);
        effective.controller_profile = created_id;
        if let Some(st) = self.perf_studio.as_mut()
            && st.scope.game_id() == Some(&id)
        {
            st.game_settings = Some(effective.clone());
        }

        let b = irori_ui::backend(cx);
        let save_id = id;
        irori_ui::run(cx, async move {
            let mut synced = None;
            b.settings.update_app(|app| {
                let prev_active = app.controller.active_game_profile.clone();
                for (k, sdl) in pads {
                    app.controller.sdl_profiles.entry(k).or_insert(sdl);
                }
                let actual_id = app
                    .controller
                    .create_game_profile_with_preset(&name, &keys, preset);
                app.controller.active_game_profile = prev_active;
                effective.controller_profile = actual_id;
                synced = Some(app.controller.clone());
            });
            if let Some(prefs) = synced {
                b.sync_controller_profiles(&prefs);
            }
            b.settings.set_game(&save_id, &effective);
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    fn apply_optiscaler_action_picker(&mut self, ix: usize, cx: &mut Context<Self>) {
        let enabled = self
            .perf_studio
            .as_ref()
            .is_some_and(|s| s.optiscaler_enabled == Some(true));
        self.close_picker(cx);
        match ix {
            0 => self.toggle_perf_optiscaler_enabled(!enabled, cx),
            1 => self.install_perf_optiscaler(true, cx),
            2 => self.remove_perf_optiscaler(cx),
            _ => {}
        }
    }

    fn apply_dlss_confirm_picker(
        &mut self,
        action: irori_ui_bigpicture::types::DlssPickerAction,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        self.close_picker(cx);
        if ix == 1 {
            self.execute_dlss_picker_action(action, cx);
        }
    }

    pub(super) fn confirm_ludusavi_restore(
        &mut self,
        id: GameId,
        backup_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_picker(cx);
        self.host
            .trigger_ludusavi_restore(id, backup_ix, window, cx);
    }
}

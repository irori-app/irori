//! Row construction, live MangoHud reload, enhancer actions, and media commands
//! for the Right Quick Access drawer.

use gpui_kit::{App, Context, Window};
use irori_core::GameId;
use irori_ui::models;

use super::{QuickRow, QuickTab, step_confirm_button, step_glyph_style, step_remap_profile};
use crate::gamepad;
use crate::model::{MenuItem, step_scale, step_sounds};
use crate::view::perf_studio::PerfTab;
use crate::view::{BigPictureView, Overlay, Tab};

impl BigPictureView {
    /// Open the right-hand Quick Access drawer on `tab`.
    pub(crate) fn open_quick_access(&mut self, tab: QuickTab, cx: &mut Context<Self>) {
        let was_open = matches!(self.overlay, Some(Overlay::Menu { .. }));
        let switched_tab = was_open && self.quick_tab != tab;
        self.quick_tab = tab;
        self.overlay = Some(Overlay::Menu { ix: 0 });
        if !was_open {
            self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        } else if switched_tab {
            self.emit_cue(crate::nav_sound::Cue::Tab, cx);
        }
        self.refresh_power(cx);
        self.refresh_outputs(cx);
        cx.notify();
    }

    pub(crate) fn quick_rows(&self, cx: &App) -> Vec<QuickRow> {
        let running = irori_ui::backend(cx).running_games();
        match self.quick_tab {
            QuickTab::Menu => {
                let mut rows = Vec::new();
                for id in &running {
                    rows.push(QuickRow::ResumeGame(id.clone()));
                    rows.push(QuickRow::StopGame(id.clone()));
                }
                rows.extend([QuickRow::NavHome, QuickRow::NavLibrary, QuickRow::NavMods]);
                if Self::downloads_summary(cx).is_some() {
                    rows.push(QuickRow::ToggleDownloads);
                }
                rows.push(QuickRow::NavMediaActivity);
                // Keep Big Picture appearance items out of the way while a game runs.
                if running.is_empty() {
                    for item in self.menu(cx) {
                        if matches!(item, MenuItem::Themes | MenuItem::InterfaceSize(_)) {
                            rows.push(QuickRow::Menu(item));
                        }
                    }
                }
                rows.extend([
                    QuickRow::OfflineMode,
                    QuickRow::RefreshLibrary,
                    QuickRow::OpenPower,
                ]);
                rows
            }
            QuickTab::Performance => {
                let mut rows = vec![QuickRow::OpenPerfHud];
                // Only show next-launch Vulkan/Proton enhancers when no game is running,
                // so in-game Performance never misleads the user with restart-only toggles.
                if running.is_empty() {
                    if cfg!(target_os = "linux") {
                        rows.extend([QuickRow::OpenPerfFrameGen, QuickRow::OpenPerfPostFx]);
                    }
                    rows.push(QuickRow::OpenPerfUpscaling);
                }
                rows.push(QuickRow::OpenPerfSystem);
                if let Some(id) = running.first().cloned()
                    && self.enhancer_restart_needed
                {
                    rows.push(QuickRow::RestartRunningGame(id));
                }
                rows
            }
            QuickTab::Audio => {
                let mut rows = Vec::new();
                let np = models(cx).now_playing.read(cx).state.clone();
                if np.active_player().is_some() {
                    rows.extend([QuickRow::MediaPlayPause, QuickRow::MediaVolume]);
                    if np.players.len() > 1 {
                        rows.push(QuickRow::MediaSwitchPlayer);
                    }
                } else if np.ytm_rs_installed {
                    rows.push(QuickRow::LaunchYtmRs);
                }
                rows.extend([QuickRow::AudioOutput, QuickRow::AudioNavSounds]);
                if running.is_empty() {
                    rows.push(QuickRow::AudioStartupIntro);
                }
                rows
            }
            QuickTab::Controllers => {
                let ctrl = &models(cx).settings.read(cx).app.controller;
                let mut rows = vec![
                    QuickRow::GlyphStyle,
                    QuickRow::ConfirmButton,
                    QuickRow::HidePointer,
                ];
                // SDL_GAMECONTROLLERCONFIG is injected at launch; hide while a game runs.
                if running.is_empty() {
                    rows.push(QuickRow::GameRemapEnabled);
                    if ctrl.game_remap_enabled && !ctrl.game_profiles.is_empty() {
                        rows.push(QuickRow::GameRemapProfile);
                    }
                }
                if irori_services::bluetooth::DISCONNECTS
                    && let Some(pads) = gamepad::model(cx)
                {
                    for pad in pads.read(cx).controllers() {
                        if let Some(addr) = &pad.bluetooth {
                            rows.push(QuickRow::DisconnectController(
                                addr.clone(),
                                pad.kind.label().to_string(),
                            ));
                        }
                    }
                }
                rows
            }
        }
    }

    pub(crate) fn activate_quick_row(
        &mut self,
        row: QuickRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            QuickRow::NavHome => {
                self.overlay = None;
                self.page = None;
                self.set_tab(Tab::Home, cx);
            }
            QuickRow::NavLibrary => {
                self.overlay = None;
                self.page = None;
                self.set_tab(Tab::Library, cx);
            }
            QuickRow::NavMods => {
                self.open_mod_store(None, cx);
            }
            QuickRow::NavMediaActivity => {
                self.open_media_activity(cx);
            }
            QuickRow::OpenPower => self.open_power_menu(cx),
            QuickRow::Menu(item) => self.activate_menu_item(item, window, cx),
            QuickRow::OfflineMode => self.toggle_offline_mode(cx),
            QuickRow::OpenPerfHud => self.open_perf_studio(PerfTab::Hud, cx),
            QuickRow::OpenPerfFrameGen => self.open_perf_studio(PerfTab::FrameGen, cx),
            QuickRow::OpenPerfPostFx => self.open_perf_studio(PerfTab::PostFx, cx),
            QuickRow::OpenPerfUpscaling => self.open_perf_studio(PerfTab::Upscaling, cx),
            QuickRow::OpenPerfSystem => self.open_perf_studio(PerfTab::System, cx),
            QuickRow::AudioNavSounds => {
                self.open_picker(
                    crate::view::picker::PickerKind::QuickChoice {
                        row: crate::view::picker::QuickChoiceRow::NavSounds,
                    },
                    cx,
                );
            }
            QuickRow::AudioStartupIntro => {
                self.open_picker(
                    crate::view::picker::PickerKind::QuickChoice {
                        row: crate::view::picker::QuickChoiceRow::StartupIntro,
                    },
                    cx,
                );
            }
            QuickRow::GlyphStyle => {
                self.open_picker(
                    crate::view::picker::PickerKind::QuickChoice {
                        row: crate::view::picker::QuickChoiceRow::GlyphStyle,
                    },
                    cx,
                );
            }
            QuickRow::ConfirmButton => {
                self.open_picker(
                    crate::view::picker::PickerKind::QuickChoice {
                        row: crate::view::picker::QuickChoiceRow::ConfirmButton,
                    },
                    cx,
                );
            }
            QuickRow::GameRemapProfile => {
                self.open_picker(
                    crate::view::picker::PickerKind::QuickChoice {
                        row: crate::view::picker::QuickChoiceRow::GameRemapProfile,
                    },
                    cx,
                );
            }
            QuickRow::HidePointer | QuickRow::GameRemapEnabled => {
                self.change_quick_row(row, 1, window, cx);
            }
            QuickRow::DisconnectController(address, _) => {
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.disconnect_bluetooth(&address).await }).detach();
            }
            QuickRow::AudioOutput => self.open_audio_output_picker(window, cx),
            QuickRow::RestartRunningGame(id) => {
                self.enhancer_restart_needed = false;
                self.overlay = None;
                self.restart_running_game(id, cx);
            }
            QuickRow::MediaPlayPause => {
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.now_playing_play_pause().await }).detach();
            }
            QuickRow::MediaVolume => {
                self.open_slider_picker(crate::view::picker::PerfSliderRow::MediaVolume, cx);
            }
            QuickRow::MediaSwitchPlayer => {
                irori_ui::backend(cx).now_playing_cycle_player();
            }
            QuickRow::LaunchYtmRs => {
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.launch_ytm_rs().await }).detach();
            }
            QuickRow::ResumeGame(id) => {
                self.overlay = None;
                self.resume_running_game(id, window, cx);
            }
            QuickRow::StopGame(id) => {
                self.overlay = None;
                self.stop_running_game(id, window, cx);
            }
            QuickRow::ToggleDownloads => {
                let paused = {
                    let dl = models(cx).downloads.read(cx);
                    dl.queue.paused || dl.web.paused
                };
                let item = if paused {
                    MenuItem::ResumeDownloads
                } else {
                    MenuItem::PauseDownloads
                };
                self.activate_menu_item(item, window, cx);
            }
            QuickRow::RefreshLibrary => {
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move {
                    b.refresh_all(false).await;
                    Ok::<_, anyhow::Error>(())
                })
                .detach();
                self.overlay = None;
                cx.notify();
            }
        }
    }

    pub(crate) fn change_quick_row(
        &mut self,
        row: QuickRow,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            row,
            QuickRow::AudioNavSounds
                | QuickRow::Menu(MenuItem::Sounds(_) | MenuItem::InterfaceSize(_))
        ) {
            self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        }
        match row {
            QuickRow::Menu(MenuItem::SoundOutput) | QuickRow::AudioOutput => {
                self.switch_output(step as i32, window, cx);
            }
            QuickRow::Menu(MenuItem::InterfaceSize(current)) => {
                let next = step_scale(current, step);
                if next == current {
                    self.emit_cue(crate::nav_sound::Cue::Bump, cx);
                } else {
                    self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                    self.update_app_settings(
                        move |app| match next {
                            None => app.ui.big_picture_scale_auto = true,
                            Some(pct) => {
                                app.ui.big_picture_scale_auto = false;
                                app.ui.big_picture_scale = pct;
                            }
                        },
                        cx,
                    );
                }
            }
            QuickRow::Menu(MenuItem::Sounds(current)) => {
                let next = step_sounds(current, step);
                self.update_app_settings(move |app| app.big_picture.sounds = next, cx);
            }
            QuickRow::Menu(item @ MenuItem::Layout(_)) => {
                self.activate_menu_item(item, window, cx);
            }
            QuickRow::OfflineMode => self.toggle_offline_mode(cx),
            QuickRow::MediaPlayPause => {
                let b = irori_ui::backend(cx);
                if step > 0 {
                    irori_ui::run(cx, async move { b.now_playing_next().await }).detach();
                } else {
                    irori_ui::run(cx, async move { b.now_playing_previous().await }).detach();
                }
            }
            QuickRow::MediaVolume => {
                let delta = if step > 0 { 10 } else { -10 };
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.now_playing_step_volume(delta).await }).detach();
            }
            QuickRow::MediaSwitchPlayer => {
                irori_ui::backend(cx).now_playing_cycle_player();
            }
            QuickRow::AudioNavSounds => {
                let current = models(cx).settings.read(cx).app.big_picture.sounds;
                let next = step_sounds(current, step);
                self.update_app_settings(move |app| app.big_picture.sounds = next, cx);
            }
            QuickRow::AudioStartupIntro => {
                self.update_app_settings(
                    move |app| {
                        app.big_picture.startup_intro =
                            super::step_startup_intro(app.big_picture.startup_intro, step)
                    },
                    cx,
                );
            }
            QuickRow::GlyphStyle => {
                self.update_app_settings(
                    move |app| {
                        app.controller.glyphs = step_glyph_style(app.controller.glyphs, step)
                    },
                    cx,
                );
            }
            QuickRow::ConfirmButton => {
                self.update_app_settings(
                    move |app| {
                        app.controller.confirm_button =
                            step_confirm_button(app.controller.confirm_button, step)
                    },
                    cx,
                );
            }
            QuickRow::HidePointer => {
                self.update_app_settings(
                    |app| app.controller.hide_pointer = !app.controller.hide_pointer,
                    cx,
                );
            }
            QuickRow::GameRemapEnabled => {
                self.update_app_settings(
                    |app| app.controller.game_remap_enabled = !app.controller.game_remap_enabled,
                    cx,
                );
            }
            QuickRow::GameRemapProfile => {
                self.update_app_settings(
                    move |app| {
                        let next = step_remap_profile(
                            app.controller.active_game_profile.as_deref(),
                            &app.controller.game_profiles,
                            step,
                        );
                        app.controller.active_game_profile = next;
                    },
                    cx,
                );
            }
            _ => {}
        }
    }

    pub(crate) fn toggle_offline_mode(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        b.set_working_offline(!b.working_offline());
        cx.notify();
    }

    pub(crate) fn resume_running_game(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.find_game(&id).cloned() {
            self.run_game_action(
                crate::model::GameAction::BackToGame,
                game,
                None,
                false,
                window,
                cx,
            );
        } else {
            self.bg_grab = None;
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                let _ = b.resume_game_from_background(&id).await;
                Ok::<_, anyhow::Error>(())
            })
            .detach();
        }
    }

    pub(crate) fn stop_running_game(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.find_game(&id).cloned() {
            self.run_game_action(
                crate::model::GameAction::Stop,
                game,
                None,
                false,
                window,
                cx,
            );
        } else {
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                let _ = b.stop(&id).await;
                Ok::<_, anyhow::Error>(())
            })
            .detach();
        }
    }

    pub(crate) fn restart_running_game(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.bg_grab = None;
        let b = irori_ui::backend(cx);
        irori_ui::run(cx, async move {
            let _ = b.stop(&id).await;
            let _ = b.launch(&id, None, Vec::new()).await;
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn update_app_settings(
        &self,
        mutate: impl FnOnce(&mut irori_core::AppSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        irori_ui::run(cx, async move {
            b.settings.update_app(mutate);
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn update_app_settings_and_sync_hud(
        &self,
        mutate: impl FnOnce(&mut irori_core::AppSettings) + Send + 'static,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        irori_ui::run(cx, async move {
            b.settings.update_app(mutate);
            b.schedule_global_mangohud_live(fps_limit_update, no_display_update);
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        cx.notify();
    }
}

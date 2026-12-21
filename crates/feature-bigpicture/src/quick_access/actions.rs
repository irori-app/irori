//! Row construction, live MangoHud reload, enhancer actions, and media commands
//! for the Right Quick Access drawer.

use gpui_kit::{App, Context, Window};
use irori_core::GameId;
use irori_ui::models;

use super::media::{MediaCmd, spawn_media_cmd};
use super::{
    QuickRow, QuickTab, step_confirm_button, step_glyph_style, step_launch_splash,
    step_remap_profile, step_startup_intro,
};
use crate::gamepad::{self, ControllerKindExt as _};
use crate::model::{GameAction, MenuItem, step_scale, step_sounds};
use crate::nav_sound::Cue;
use crate::view::perf_studio::PerfTab;
use crate::view::picker::{PerfSliderRow, PickerKind, QuickChoiceRow};
use crate::view::{BigPictureView, Overlay, Tab};

impl BigPictureView {
    /// Open the right-hand Quick Access drawer on `tab`.
    pub(crate) fn open_quick_access(&mut self, tab: QuickTab, cx: &mut Context<Self>) {
        let was_open = matches!(self.overlay, Some(Overlay::Menu { .. }));
        let switched_tab = was_open && self.quick_tab != tab;
        self.quick_tab = tab;
        self.overlay = Some(Overlay::Menu { ix: 0 });
        if !was_open {
            self.emit_cue(Cue::MenuOpen, cx);
        } else if switched_tab {
            self.emit_cue(Cue::Tab, cx);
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
                    rows.extend([
                        QuickRow::ResumeGame(id.clone()),
                        QuickRow::StopGame(id.clone()),
                    ]);
                }
                rows.extend([QuickRow::NavHome, QuickRow::NavLibrary, QuickRow::NavMods]);
                if Self::downloads_summary(cx).is_some() {
                    rows.push(QuickRow::ToggleDownloads);
                }
                rows.push(QuickRow::NavMediaActivity);
                if running.is_empty() {
                    for item in self.menu(cx) {
                        match item {
                            MenuItem::Themes => rows.push(QuickRow::Menu(item)),
                            // The splash goes with the other rows on how
                            // Big Picture looks.
                            MenuItem::InterfaceSize(_) => {
                                rows.extend([QuickRow::Menu(item), QuickRow::LaunchSplash]);
                            }
                            _ => {}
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
            QuickRow::NavHome | QuickRow::NavLibrary => {
                self.overlay = None;
                self.page = None;
                self.set_tab(
                    if row == QuickRow::NavHome {
                        Tab::Home
                    } else {
                        Tab::Library
                    },
                    cx,
                );
            }
            QuickRow::NavMods => self.open_mod_store(None, cx),
            QuickRow::NavMediaActivity => self.open_media_activity(cx),
            QuickRow::OpenPower => self.open_power_menu(cx),
            QuickRow::Menu(item) => self.activate_menu_item(item, window, cx),
            QuickRow::OfflineMode => self.toggle_offline_mode(cx),
            QuickRow::OpenPerfHud
            | QuickRow::OpenPerfFrameGen
            | QuickRow::OpenPerfPostFx
            | QuickRow::OpenPerfUpscaling
            | QuickRow::OpenPerfSystem => self.open_perf_studio(
                match row {
                    QuickRow::OpenPerfHud => PerfTab::Hud,
                    QuickRow::OpenPerfFrameGen => PerfTab::FrameGen,
                    QuickRow::OpenPerfPostFx => PerfTab::PostFx,
                    QuickRow::OpenPerfUpscaling => PerfTab::Upscaling,
                    _ => PerfTab::System,
                },
                cx,
            ),
            QuickRow::AudioNavSounds
            | QuickRow::AudioStartupIntro
            | QuickRow::LaunchSplash
            | QuickRow::GlyphStyle
            | QuickRow::ConfirmButton
            | QuickRow::GameRemapProfile => self.open_picker(
                PickerKind::QuickChoice {
                    row: match row {
                        QuickRow::AudioNavSounds => QuickChoiceRow::NavSounds,
                        QuickRow::AudioStartupIntro => QuickChoiceRow::StartupIntro,
                        QuickRow::LaunchSplash => QuickChoiceRow::LaunchSplash,
                        QuickRow::GlyphStyle => QuickChoiceRow::GlyphStyle,
                        QuickRow::ConfirmButton => QuickChoiceRow::ConfirmButton,
                        _ => QuickChoiceRow::GameRemapProfile,
                    },
                },
                cx,
            ),
            QuickRow::HidePointer | QuickRow::GameRemapEnabled => {
                self.change_quick_row(row, 1, window, cx);
            }
            QuickRow::DisconnectController(addr, _) => {
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.disconnect_bluetooth(&addr).await }).detach();
            }
            QuickRow::AudioOutput => self.open_audio_output_picker(window, cx),
            QuickRow::RestartRunningGame(id) => {
                self.enhancer_restart_needed = false;
                self.overlay = None;
                self.restart_running_game(id, cx);
            }
            QuickRow::MediaPlayPause => spawn_media_cmd(MediaCmd::PlayPause, cx),
            QuickRow::LaunchYtmRs => spawn_media_cmd(MediaCmd::LaunchYtm, cx),
            QuickRow::MediaVolume => self.open_slider_picker(PerfSliderRow::MediaVolume, cx),
            QuickRow::MediaSwitchPlayer => irori_ui::backend(cx).now_playing_cycle_player(),
            QuickRow::ResumeGame(id) => {
                self.overlay = None;
                self.resume_running_game(id, window, cx);
            }
            QuickRow::StopGame(id) => {
                self.overlay = None;
                self.stop_running_game(id, window, cx);
            }
            QuickRow::ToggleDownloads => {
                let dl = models(cx).downloads.read(cx);
                let item = if dl.queue.paused || dl.web.paused {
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
            self.emit_cue(Cue::Toggle, cx);
        }
        match row {
            QuickRow::Menu(MenuItem::SoundOutput) | QuickRow::AudioOutput => {
                self.switch_output(step as i32, window, cx);
            }
            QuickRow::Menu(MenuItem::InterfaceSize(current)) => {
                let next = step_scale(current, step);
                if next == current {
                    self.emit_cue(Cue::Bump, cx);
                } else {
                    self.emit_cue(Cue::Toggle, cx);
                    self.update_app_settings(
                        move |app| {
                            app.ui.big_picture_scale_auto = next.is_none();
                            if let Some(pct) = next {
                                app.ui.big_picture_scale = pct;
                            }
                        },
                        cx,
                    );
                }
            }
            QuickRow::Menu(item @ MenuItem::Layout(_)) => self.activate_menu_item(item, window, cx),
            QuickRow::OfflineMode => self.toggle_offline_mode(cx),
            QuickRow::MediaVolume => {
                spawn_media_cmd(MediaCmd::StepVol(if step > 0 { 10 } else { -10 }), cx);
            }
            QuickRow::MediaPlayPause => {
                spawn_media_cmd(
                    if step > 0 {
                        MediaCmd::Next
                    } else {
                        MediaCmd::Prev
                    },
                    cx,
                );
            }
            QuickRow::MediaSwitchPlayer => irori_ui::backend(cx).now_playing_cycle_player(),
            QuickRow::Menu(MenuItem::Sounds(_))
            | QuickRow::AudioNavSounds
            | QuickRow::AudioStartupIntro
            | QuickRow::LaunchSplash
            | QuickRow::GlyphStyle
            | QuickRow::ConfirmButton
            | QuickRow::HidePointer
            | QuickRow::GameRemapEnabled
            | QuickRow::GameRemapProfile => self.update_app_settings(
                move |app| match row {
                    QuickRow::Menu(MenuItem::Sounds(cur)) => {
                        app.big_picture.sounds = step_sounds(cur, step);
                    }
                    QuickRow::AudioNavSounds => {
                        app.big_picture.sounds = step_sounds(app.big_picture.sounds, step);
                    }
                    QuickRow::AudioStartupIntro => {
                        app.big_picture.startup_intro =
                            step_startup_intro(app.big_picture.startup_intro, step);
                    }
                    QuickRow::LaunchSplash => {
                        app.big_picture.launch_splash =
                            step_launch_splash(app.big_picture.launch_splash, step);
                    }
                    QuickRow::GlyphStyle => {
                        app.controller.glyphs = step_glyph_style(app.controller.glyphs, step);
                    }
                    QuickRow::ConfirmButton => {
                        app.controller.confirm_button =
                            step_confirm_button(app.controller.confirm_button, step);
                    }
                    QuickRow::HidePointer => {
                        app.controller.hide_pointer = !app.controller.hide_pointer;
                    }
                    QuickRow::GameRemapEnabled => {
                        app.controller.game_remap_enabled = !app.controller.game_remap_enabled;
                    }
                    QuickRow::GameRemapProfile => {
                        app.controller.active_game_profile = step_remap_profile(
                            app.controller.active_game_profile.as_deref(),
                            &app.controller.game_profiles,
                            step,
                        );
                    }
                    _ => {}
                },
                cx,
            ),
            _ => {}
        }
    }

    pub(crate) fn toggle_offline_mode(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        b.set_working_offline(!b.working_offline());
        cx.notify();
    }

    fn run_running_game_action(
        &mut self,
        id: GameId,
        stop: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.find_game(&id).cloned() {
            let act = if stop {
                GameAction::Stop
            } else {
                GameAction::BackToGame
            };
            self.run_game_action(act, game, None, false, window, cx);
        } else {
            if !stop {
                self.bg_grab = None;
            }
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                if stop {
                    let _ = b.stop(&id).await;
                } else {
                    let _ = b.resume_game_from_background(&id).await;
                }
                Ok::<_, anyhow::Error>(())
            })
            .detach();
        }
    }

    pub(crate) fn resume_running_game(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_running_game_action(id, false, window, cx);
    }

    pub(crate) fn stop_running_game(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_running_game_action(id, true, window, cx);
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
        irori_ui::state::enqueue(cx, async move {
            b.settings.update_app(mutate);
        });
        cx.notify();
    }
}

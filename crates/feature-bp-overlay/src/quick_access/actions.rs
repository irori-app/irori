//! Row construction, live MangoHud reload, enhancer actions, and media commands
//! for the Quick Access drawer.

use irori_services_media_tuning::MediaTuningServiceExt as _;
use std::collections::HashSet;

use gpui_kit::{App, Context, Window};
use irori_core::GameId;
use irori_services::game_window::OpenWindow;
use irori_ui::models;

use super::media::{
    MediaCmd, active_bp_media, can_switch_bp_media, cycle_bp_media_player, dispatch_bp_media_cmd,
    spawn_media_cmd,
};
use super::{
    QuickAccessDrawer, QuickRow, QuickTab, step_confirm_button, step_glyph_style,
    step_launch_splash, step_remap_profile, step_startup_intro,
};
use crate::gamepad::{self, ControllerKindExt as _};
use irori_ui_bigpicture::hooks::{BpHostAction, BpHostSnapshot, SystemSheet};
use irori_ui_bigpicture::model::{MenuItem, step_scale, step_sounds};
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::overlay_state::{downloads_pause_state, update_app_settings};
use irori_ui_bigpicture::row_helpers::slice_index;
use irori_ui_bigpicture::types::{
    FilePickerMode, FilePickerTarget, Overlay, PerfSliderRow, PerfTab, PickerKind, QuickChoiceRow,
    Tab,
};

fn toggle_programs(cx: &App) {
    update_app_settings(|app| app.observe_programs = !app.observe_programs, cx)
}

fn toggle_steam(cx: &App) {
    update_app_settings(|app| app.observe_steam = !app.observe_steam, cx)
}

/// Pure row order for `QuickTab::Menu` (1D vertical list: Now playing,
/// navigation, customization when idle, windows, tools, session actions, Power).
pub(crate) fn build_menu_rows(
    running: &[GameId],
    open_windows: &[OpenWindow],
    running_pids: &HashSet<u32>,
    running_titles: &[String],
    has_downloads: bool,
    in_game_mode: bool,
) -> Vec<QuickRow> {
    let mut rows = Vec::new();
    for id in running {
        rows.push(QuickRow::ResumeGame(id.clone()));
    }
    rows.extend(running.iter().cloned().map(QuickRow::ConfigureGame));
    if has_downloads {
        rows.push(QuickRow::ToggleDownloads);
    }
    rows.extend([
        QuickRow::NavHome,
        QuickRow::NavLibrary,
        QuickRow::NavMods,
        QuickRow::NavMediaActivity,
    ]);
    if running.is_empty() {
        rows.push(QuickRow::Customize);
    }
    for win in open_windows {
        if win.is_irori {
            continue;
        }
        if win.pid.is_some_and(|p| running_pids.contains(&p)) {
            continue;
        }
        let title_lc = win.title.trim().to_lowercase();
        if !title_lc.is_empty() && running_titles.contains(&title_lc) {
            continue;
        }
        rows.push(QuickRow::OpenWindowRow(win.clone()));
    }
    if !running.is_empty() {
        rows.push(QuickRow::OpenGameOsk);
        if in_game_mode {
            rows.push(QuickRow::SaveClip);
            rows.push(QuickRow::MarkMoment);
        }
    }
    rows.extend(running.iter().cloned().map(QuickRow::StopGame));
    rows.push(QuickRow::OpenPower);
    rows
}

/// Pure row list for `QuickTab::System`. Inside Steam Game Mode
/// (`SteamGamepadUI=1`), Steam owns brightness, Wi-Fi, Bluetooth, and Display.
pub(crate) fn build_system_rows(
    unreadable_logins: bool,
    has_brightness: bool,
    in_game_mode: bool,
) -> Vec<QuickRow> {
    let mut rows = Vec::new();
    if unreadable_logins {
        rows.push(QuickRow::UnlockKeyring);
    }
    if !in_game_mode {
        if has_brightness {
            rows.push(QuickRow::Brightness);
        }
        rows.extend([
            QuickRow::OpenDisplay,
            QuickRow::OpenBluetooth,
            QuickRow::OpenWifi,
        ]);
    }
    rows.extend([
        QuickRow::OfflineMode,
        QuickRow::ObserveSteam,
        QuickRow::ObservePrograms,
    ]);
    rows
}

/// Picker-backed Quick Access rows that fall back cleanly to inline cycling
/// (`change_quick_row`) when `feature-bp-tuning` is not compiled/mounted.
fn falls_back_to_inline_step_without_tuning(row: &QuickRow) -> bool {
    matches!(
        row,
        QuickRow::AudioNavSounds
            | QuickRow::AudioStartupIntro
            | QuickRow::LaunchSplash
            | QuickRow::GlyphStyle
            | QuickRow::ConfirmButton
            | QuickRow::GameRemapProfile
            | QuickRow::AudioOutput
            | QuickRow::MediaVolume
    )
}

impl QuickAccessDrawer {
    /// Open the Quick Access drawer on `tab`.
    pub(crate) fn open_quick_access(&mut self, tab: QuickTab, cx: &mut Context<Self>) {
        let snap = self.host.read_snapshot(cx);
        let tab = tab.normalize_visible(snap.has_bp_tuning, snap.enhancer_restart_needed);
        let was_open = matches!(self.host.current_overlay(cx), Some(Overlay::Menu { .. }));
        let switched_tab = was_open && self.tab != tab;
        self.customizing = false;
        self.pending_end = None;
        self.focus_anchor = None;
        self.tab = tab;
        if tab == QuickTab::Audio {
            self.volume.invalidate();
        }
        self.host.set_overlay(Some(Overlay::Menu { ix: 0 }), cx);
        self.qa_scroll.scroll_to_item(0);
        if !was_open {
            self.host.emit_cue(Cue::MenuOpen, cx);
        } else if switched_tab {
            self.host.emit_cue(Cue::Tab, cx);
        }
        cx.notify();
    }

    pub(crate) fn quick_rows(&self, snap: &BpHostSnapshot, cx: &App) -> Vec<QuickRow> {
        let running = irori_ui::activity::controlled(cx);
        if let Some((id, _, restart)) = &self.pending_end {
            return vec![
                QuickRow::CancelEnd,
                QuickRow::ConfirmEnd(id.clone(), *restart),
            ];
        }
        let rows = match self.tab {
            QuickTab::Menu if self.customizing => Self::customize_rows(snap, cx),
            QuickTab::Menu => {
                let running_pids = irori_ui::backend(cx).running_game_pids();
                let lib = models(cx).library.read(cx);
                let running_titles: Vec<String> = running
                    .iter()
                    .filter_map(|id| lib.snapshot.get(id).map(|g| g.title.trim().to_lowercase()))
                    .filter(|t| !t.is_empty())
                    .collect();
                build_menu_rows(
                    &running,
                    &snap.system_hub.open_windows,
                    &running_pids,
                    &running_titles,
                    downloads_pause_state(cx).0 > 0,
                    irori_core::platform::in_steam_game_mode(),
                )
            }
            QuickTab::Performance => {
                let mut rows = vec![QuickRow::OpenPerfHud, QuickRow::OpenPerfSystem];
                if running.is_empty() {
                    rows.push(QuickRow::OpenPerfUpscaling);
                    if cfg!(target_os = "linux") {
                        rows.extend([QuickRow::OpenPerfFrameGen, QuickRow::OpenPerfPostFx]);
                    }
                }
                rows.extend([
                    QuickRow::BackgroundMute,
                    QuickRow::BackgroundFps,
                    QuickRow::BackgroundPause,
                ]);
                if let Some(id) = irori_ui::activity::target(cx)
                    && snap.enhancer_restart_needed
                {
                    rows.push(QuickRow::RestartRunningGame(id));
                }
                rows
            }
            QuickTab::Audio => {
                let mut rows = vec![
                    QuickRow::AudioOutput,
                    QuickRow::SystemVolume,
                    QuickRow::AudioNavSounds,
                ];
                if running.is_empty() {
                    rows.push(QuickRow::AudioStartupIntro);
                } else {
                    rows.extend(Self::ambient_rows(snap, cx));
                }
                if active_bp_media(cx).is_some() {
                    rows.extend([QuickRow::MediaPlayPause, QuickRow::MediaVolume]);
                    if can_switch_bp_media(cx) {
                        rows.push(QuickRow::MediaSwitchPlayer);
                    }
                } else if models(cx).now_playing.read(cx).state.ytm_rs_installed {
                    rows.push(QuickRow::LaunchYtmRs);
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
                    let on_game_page = snap.has_page;
                    let has_game_override = snap
                        .page_game_settings
                        .as_ref()
                        .is_some_and(|gs| !gs.controller_profile.trim().is_empty());
                    let show_profile = if on_game_page {
                        ctrl.game_remap_enabled || has_game_override
                    } else {
                        ctrl.game_remap_enabled && !ctrl.game_profiles.is_empty()
                    };
                    if show_profile {
                        rows.push(QuickRow::GameRemapProfile);
                    }
                    if cfg!(target_os = "linux") {
                        rows.push(QuickRow::VirtualXboxPad);
                    }
                    rows.push(QuickRow::DsuServer);
                    rows.push(QuickRow::ConfigureDsuEmulators);
                }
                #[cfg(feature = "steam-controller")]
                {
                    let b = irori_ui::backend(cx);
                    let sc_cfg = b.steam_controller_config();
                    let sc_st = b.steam_controller_status();
                    let has_sc_pad = gamepad::model(cx).is_some_and(|m| {
                        m.read(cx)
                            .controllers()
                            .iter()
                            .any(|p| p.kind == irori_ui::gamepad::ControllerKind::SteamController)
                    });
                    if sc_cfg.native_enabled || sc_st.connected_count > 0 || has_sc_pad {
                        rows.push(QuickRow::SteamControllerMode);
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
            QuickTab::System => {
                let mut system = build_system_rows(
                    irori_ui::backend(cx).unreadable_logins(),
                    snap.system_hub.brightness_pct.is_some(),
                    irori_core::platform::in_steam_game_mode(),
                );
                system.push(QuickRow::RefreshLibrary);
                system
            }
        };
        rows.into_iter()
            .filter(|r| r.is_supported(snap.has_bp_tuning, snap.has_bp_store, snap.has_mod_store))
            .collect()
    }

    pub(crate) fn activate_quick_row(
        &mut self,
        row: QuickRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snap = self.host.read_snapshot(cx);
        if !snap.has_bp_tuning
            && let QuickRow::StopGame(id) | QuickRow::RestartRunningGame(id) = &row
        {
            if let Some(started) = irori_ui::backend(cx).session_started(id) {
                self.pending_end = Some((
                    id.clone(),
                    started,
                    matches!(row, QuickRow::RestartRunningGame(_)),
                ));
                self.focus_anchor = None;
                self.host.set_overlay(Some(Overlay::Menu { ix: 0 }), cx);
                self.qa_scroll.scroll_to_item(0);
                cx.notify();
            }
            return;
        }
        if !snap.has_bp_tuning && falls_back_to_inline_step_without_tuning(&row) {
            self.change_quick_row(row, 1, window, cx);
            return;
        }
        match row {
            QuickRow::Customize => self.set_customizing(true, cx),
            QuickRow::SystemVolume => {
                self.change_volume(&snap, irori_services::audio::Change::ToggleMute, cx)
            }
            QuickRow::CancelEnd => self.open_quick_access(self.tab, cx),
            QuickRow::ConfirmEnd(id, restart) => {
                if let Some((target, started, action)) = self.pending_end.take()
                    && target == id
                    && restart == action
                {
                    self.host.set_overlay(None, cx);
                    irori_ui_bigpicture::overlay_state::finish_session(id, started, restart, cx)
                        .detach();
                }
            }
            QuickRow::NavHome | QuickRow::NavLibrary => {
                let tab = if row == QuickRow::NavHome {
                    Tab::Home
                } else {
                    Tab::Library
                };
                self.host
                    .run_action(BpHostAction::ClosePageAndSetTab(tab), window, cx);
            }
            QuickRow::NavMods => self.host.open_mod_store(None, cx),
            QuickRow::NavMediaActivity => self.host.open_media_activity(cx),
            QuickRow::OpenPower => self.host.open_power_menu(cx),
            QuickRow::Menu(item) => {
                self.host
                    .run_action(BpHostAction::RunMenuItem(item), window, cx);
            }
            QuickRow::OfflineMode => self.toggle_offline_mode(cx),
            QuickRow::ObservePrograms => toggle_programs(cx),
            QuickRow::ObserveSteam => toggle_steam(cx),
            QuickRow::OpenPerfHud
            | QuickRow::OpenPerfFrameGen
            | QuickRow::OpenPerfPostFx
            | QuickRow::OpenPerfUpscaling
            | QuickRow::OpenPerfSystem => self.host.open_perf_studio(
                match row {
                    QuickRow::OpenPerfHud => PerfTab::Hud,
                    QuickRow::OpenPerfFrameGen => PerfTab::FrameGen,
                    QuickRow::OpenPerfPostFx => PerfTab::PostFx,
                    QuickRow::OpenPerfUpscaling => PerfTab::Upscaling,
                    _ => PerfTab::System,
                },
                None,
                cx,
            ),
            QuickRow::AudioNavSounds
            | QuickRow::AudioStartupIntro
            | QuickRow::LaunchSplash
            | QuickRow::GlyphStyle
            | QuickRow::ConfirmButton => self.host.open_picker(
                PickerKind::QuickChoice {
                    row: match row {
                        QuickRow::AudioNavSounds => QuickChoiceRow::NavSounds,
                        QuickRow::AudioStartupIntro => QuickChoiceRow::StartupIntro,
                        QuickRow::LaunchSplash => QuickChoiceRow::LaunchSplash,
                        QuickRow::GlyphStyle => QuickChoiceRow::GlyphStyle,
                        _ => QuickChoiceRow::ConfirmButton,
                    },
                },
                cx,
            ),
            QuickRow::GameRemapProfile => {
                if let Some(id) = snap.page_game_id.clone() {
                    self.host
                        .open_picker(PickerKind::GameControllerProfile { id }, cx);
                } else {
                    self.host.open_picker(
                        PickerKind::QuickChoice {
                            row: QuickChoiceRow::GameRemapProfile,
                        },
                        cx,
                    );
                }
            }
            QuickRow::BackgroundMute
            | QuickRow::BackgroundFps
            | QuickRow::BackgroundPause
            | QuickRow::HidePointer
            | QuickRow::GameRemapEnabled
            | QuickRow::VirtualXboxPad
            | QuickRow::SteamControllerMode
            | QuickRow::DsuServer
            | QuickRow::AmbientScope
            | QuickRow::AmbientPreviews
            | QuickRow::AmbientDelay
            | QuickRow::AmbientStoreTrailers
            | QuickRow::AmbientPreviewVolume
            | QuickRow::AmbientMusicVolume => {
                self.change_quick_row(row, 1, window, cx);
            }
            QuickRow::AmbientCollectionMusic(_, _) | QuickRow::AmbientLibraryMusic => {
                let (target, title) = match row {
                    QuickRow::AmbientCollectionMusic(cat, _) => (
                        FilePickerTarget::CollectionMusic(cat),
                        irori_ui::i18n::t("bigpicture.media.collection_music"),
                    ),
                    _ => (
                        FilePickerTarget::LibraryMusic,
                        irori_ui::i18n::t("bigpicture.media.library_music"),
                    ),
                };
                let start = models(cx)
                    .settings
                    .read(cx)
                    .app
                    .ambient_media
                    .last_music_dir
                    .as_deref()
                    .filter(|path| !path.is_empty())
                    .map(std::path::PathBuf::from);
                // Directory access runs on the picker worker, never during input dispatch.
                self.host
                    .open_file_picker(target, FilePickerMode::Directory, start, title, cx);
            }
            QuickRow::ConfigureDsuEmulators => {
                self.host
                    .run_action(BpHostAction::ConfigureDsuEmulators, window, cx);
            }
            QuickRow::DisconnectController(addr, _) => {
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.disconnect_bluetooth(&addr).await }).detach();
            }
            QuickRow::AudioOutput => {
                self.host
                    .run_action(BpHostAction::OpenAudioOutputPicker, window, cx);
            }
            QuickRow::RestartRunningGame(id) => {
                self.host
                    .run_action(BpHostAction::RestartRunningGame(id), window, cx);
            }
            QuickRow::MediaPlayPause => dispatch_bp_media_cmd(MediaCmd::PlayPause, cx),
            QuickRow::LaunchYtmRs => spawn_media_cmd(MediaCmd::LaunchYtm, cx),
            QuickRow::MediaVolume => {
                self.host.open_picker(
                    PickerKind::Slider {
                        row: PerfSliderRow::MediaVolume,
                    },
                    cx,
                );
            }
            QuickRow::MediaSwitchPlayer => cycle_bp_media_player(cx),
            QuickRow::ResumeGame(_)
            | QuickRow::ConfigureGame(_)
            | QuickRow::StopGame(_)
            | QuickRow::OpenWindowRow(_)
            | QuickRow::OpenGameOsk
            | QuickRow::SaveClip
            | QuickRow::MarkMoment
            | QuickRow::UnlockKeyring
            | QuickRow::Brightness
            | QuickRow::OpenWifi
            | QuickRow::OpenBluetooth
            | QuickRow::OpenDisplay
            | QuickRow::ToggleDownloads
            | QuickRow::RefreshLibrary => {
                self.activate_system_quick_row(row, &snap, window, cx);
            }
        }
    }

    fn activate_system_quick_row(
        &mut self,
        row: QuickRow,
        snap: &BpHostSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            QuickRow::ConfigureGame(id) => {
                self.host.set_overlay(None, cx);
                self.host
                    .run_action(BpHostAction::ConfigureGame(id), window, cx);
            }
            QuickRow::ResumeGame(id) => {
                self.host.set_overlay(None, cx);
                self.host
                    .run_action(BpHostAction::ResumeRunningGame(id), window, cx);
            }
            QuickRow::StopGame(id) => {
                if let Some(started) = irori_ui::backend(cx).session_started(&id) {
                    self.host.open_picker(
                        PickerKind::EndSession {
                            id,
                            started,
                            restart: false,
                        },
                        cx,
                    );
                }
            }
            QuickRow::OpenWindowRow(win) => {
                if snap.system_hub.confirm_close_window.as_ref() == Some(&win.id) {
                    self.host
                        .run_action(BpHostAction::CloseOpenWindow(win.id), window, cx);
                } else {
                    self.host
                        .run_action(BpHostAction::FocusOpenWindow(win.id), window, cx);
                }
            }
            QuickRow::OpenGameOsk => self.host.open_system_sheet(SystemSheet::GameOsk, cx),
            QuickRow::SaveClip => {
                irori_ui::backend(cx).save_clip();
                self.host.emit_cue(Cue::Confirm, cx);
            }
            QuickRow::MarkMoment => {
                if let Some(game) = irori_ui::activity::target(cx) {
                    crate::overlay::mark_moment(game, cx);
                    self.host.emit_cue(Cue::Confirm, cx);
                }
            }
            QuickRow::UnlockKeyring => {
                self.host
                    .run_action(BpHostAction::UnlockKeyring, window, cx);
            }
            QuickRow::SteamControllerMode => {
                #[cfg(feature = "steam-controller")]
                {
                    irori_ui::backend(cx).toggle_steam_controller_desktop_mode();
                    cx.notify();
                }
            }
            QuickRow::Brightness => {
                self.host
                    .run_action(BpHostAction::StepBrightness(1), window, cx);
            }
            QuickRow::OpenWifi => self.host.open_system_sheet(SystemSheet::Wifi, cx),
            QuickRow::OpenBluetooth => self.host.open_system_sheet(SystemSheet::Bluetooth, cx),
            QuickRow::OpenDisplay => self.host.open_system_sheet(SystemSheet::Display, cx),
            QuickRow::ToggleDownloads => {
                let (active, _, paused) = downloads_pause_state(cx);
                if active == 0 {
                    return;
                }
                let item = if paused {
                    MenuItem::ResumeDownloads
                } else {
                    MenuItem::PauseDownloads
                };
                self.host
                    .run_action(BpHostAction::RunMenuItem(item), window, cx);
            }
            QuickRow::RefreshLibrary => {
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move {
                    b.refresh_all(false).await;
                    Ok::<_, anyhow::Error>(())
                })
                .detach();
                self.host.set_overlay(None, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    pub(crate) fn change_quick_row(
        &mut self,
        row: QuickRow,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snap = self.host.read_snapshot(cx);
        if !matches!(
            row,
            QuickRow::AudioNavSounds
                | QuickRow::Menu(MenuItem::Sounds(_) | MenuItem::InterfaceSize(_))
        ) {
            self.host.emit_cue(Cue::Toggle, cx);
        }
        match row {
            QuickRow::SystemVolume => {
                let increment = crate::overlay::prefs(cx).volume_step();
                self.change_volume(
                    &snap,
                    irori_services::audio::Change::Step(if step > 0 {
                        increment
                    } else {
                        -increment
                    }),
                    cx,
                );
            }
            QuickRow::BackgroundMute | QuickRow::BackgroundFps | QuickRow::BackgroundPause => {
                update_app_settings(
                    move |app| {
                        let prefs = &mut app.big_picture;
                        match row {
                            QuickRow::BackgroundMute => {
                                prefs.mute_background_game = !prefs.mute_background_game
                            }
                            QuickRow::BackgroundFps => {
                                prefs.background_fps_cap =
                                    super::step_bg_fps_cap(prefs.background_fps_cap, step)
                            }
                            _ => {
                                prefs.pause_playtime_when_minimized =
                                    !prefs.pause_playtime_when_minimized
                            }
                        }
                    },
                    cx,
                );
            }
            QuickRow::Menu(MenuItem::SoundOutput) | QuickRow::AudioOutput => {
                self.host
                    .run_action(BpHostAction::CycleAudioOutput(step as i32), window, cx);
            }
            QuickRow::Menu(MenuItem::InterfaceSize(current)) => {
                let next = step_scale(current, step);
                if next == current {
                    self.host.emit_cue(Cue::Bump, cx);
                } else {
                    self.host.emit_cue(Cue::Toggle, cx);
                    update_app_settings(
                        move |app| {
                            app.ui.big_picture_scale_auto = next.is_none();
                            if let Some(pct) = next {
                                app.ui.big_picture_scale = pct;
                            }
                        },
                        cx,
                    );
                    cx.notify();
                }
            }
            QuickRow::Menu(item @ MenuItem::Layout(_)) => {
                self.host
                    .run_action(BpHostAction::RunMenuItem(item), window, cx);
            }
            QuickRow::OfflineMode => self.toggle_offline_mode(cx),
            QuickRow::ObservePrograms => toggle_programs(cx),
            QuickRow::ObserveSteam => toggle_steam(cx),
            QuickRow::MediaVolume => {
                dispatch_bp_media_cmd(MediaCmd::StepVol(if step > 0 { 10 } else { -10 }), cx);
            }
            QuickRow::MediaPlayPause => {
                dispatch_bp_media_cmd(
                    if step > 0 {
                        MediaCmd::Next
                    } else {
                        MediaCmd::Prev
                    },
                    cx,
                );
            }
            QuickRow::MediaSwitchPlayer => cycle_bp_media_player(cx),
            QuickRow::GameRemapProfile if snap.has_page => {
                if let (Some(id), Some(gs)) = (snap.page_game_id, snap.page_game_settings) {
                    let profiles = &models(cx).settings.read(cx).app.controller.game_profiles;
                    let mut choices = vec![
                        String::new(),
                        irori_core::controller_prefs::GAME_PROFILE_OFF.to_owned(),
                        irori_core::controller_prefs::DEFAULT_GAME_PROFILE_ID.to_owned(),
                    ];
                    choices.extend(profiles.iter().map(|p| p.id.clone()));
                    let cur = gs.controller_profile.trim().to_owned();
                    let ix = slice_index(&choices, &cur) as isize;
                    let next_ix = (ix + step).rem_euclid(choices.len() as isize) as usize;
                    let next = choices.get(next_ix).cloned().unwrap_or_default();
                    self.host.run_action(
                        BpHostAction::MutatePageControllerProfile { id, profile: next },
                        window,
                        cx,
                    );
                }
            }
            QuickRow::Menu(MenuItem::Sounds(_))
            | QuickRow::AudioNavSounds
            | QuickRow::AudioStartupIntro
            | QuickRow::LaunchSplash
            | QuickRow::GlyphStyle
            | QuickRow::ConfirmButton
            | QuickRow::HidePointer
            | QuickRow::GameRemapEnabled
            | QuickRow::GameRemapProfile
            | QuickRow::VirtualXboxPad
            | QuickRow::DsuServer => {
                update_app_settings(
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
                        QuickRow::VirtualXboxPad => {
                            app.controller.virtual_xbox_pad = !app.controller.virtual_xbox_pad;
                        }
                        QuickRow::DsuServer => {
                            app.controller.dsu_server_enabled = !app.controller.dsu_server_enabled;
                        }
                        _ => {}
                    },
                    cx,
                );
                cx.notify();
            }
            QuickRow::SteamControllerMode => {
                #[cfg(feature = "steam-controller")]
                {
                    irori_ui::backend(cx).toggle_steam_controller_desktop_mode();
                    cx.notify();
                }
            }
            QuickRow::Brightness => {
                self.host
                    .run_action(BpHostAction::StepBrightness(step as i8), window, cx);
            }
            QuickRow::AmbientScope
            | QuickRow::AmbientPreviews
            | QuickRow::AmbientDelay
            | QuickRow::AmbientStoreTrailers
            | QuickRow::AmbientPreviewVolume
            | QuickRow::AmbientMusicVolume => {
                Self::change_ambient(row, step, cx);
            }
            _ => {}
        }
    }

    pub(crate) fn toggle_offline_mode(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        b.set_working_offline(!b.working_offline());
        self.host.notify(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

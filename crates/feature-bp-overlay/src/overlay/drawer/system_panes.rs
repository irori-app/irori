//! Audio, Controllers, and System panes for the in-game overlay drawer.

use gpui_kit::{App, Context, SharedString};
use irori_services::audio::VolumeTarget;
use irori_settings_schema::settings::{OverlaySide, OverlayToggleTrigger};
use irori_ui::i18n::t;
use irori_ui::models;

use super::OverlayDrawerView;
use super::state::{DrawerItem, DrawerPane, DrawerRow, SectionHeader};
use crate::gamepad::{self, ControllerKindExt as _};
use crate::overlay::PendingBpDest;
use irori_ui_bigpicture::media::{MediaCmd, spawn_media_cmd};
use irori_ui_bigpicture::quick_types::{step_confirm_button, step_glyph_style};

impl OverlayDrawerView {
    pub(super) fn controllers_root_items(&self, cx: &App) -> Vec<DrawerItem> {
        let mut items = vec![
            DrawerItem::headed(SectionHeader::ControllerSettings, DrawerRow::GlyphStyle),
            DrawerItem::plain(DrawerRow::ConfirmButton),
            DrawerItem::plain(DrawerRow::HidePointer),
            DrawerItem::plain(DrawerRow::ControllerProfileInfo),
            DrawerItem::headed(SectionHeader::Favorites, DrawerRow::OverlayTrigger),
            DrawerItem::plain(DrawerRow::Panel(super::panel::Control::VolumeKeys)),
            DrawerItem::plain(DrawerRow::EditFavorites),
        ];
        if irori_services::bluetooth::DISCONNECTS
            && let Some(pads) = gamepad::model(cx)
        {
            for pad in pads.read(cx).controllers() {
                if let Some(addr) = &pad.bluetooth {
                    items.push(DrawerItem::plain(DrawerRow::DisconnectController {
                        address: addr.clone(),
                        label: pad.kind.label().to_string(),
                    }));
                }
            }
        }
        items
    }

    pub(super) fn system_root_items(&self) -> Vec<DrawerItem> {
        let mut items = vec![DrawerItem::headed(
            SectionHeader::SessionSystem,
            DrawerRow::DisplaySummary,
        )];
        if self.brightness.is_some() {
            items.push(DrawerItem::plain(DrawerRow::Brightness));
        }
        if cfg!(target_os = "linux") {
            items.push(DrawerItem::plain(DrawerRow::GamescopeIntegration));
            items.push(DrawerItem::plain(DrawerRow::PauseGameOnSleep));
        }
        items.extend([
            DrawerItem::plain(DrawerRow::OfflineMode),
            DrawerItem::plain(DrawerRow::OverlaySide),
            DrawerItem::plain(DrawerRow::OverlayTrigger),
            DrawerItem::plain(DrawerRow::Panel(super::panel::Control::Open)),
            DrawerItem::plain(DrawerRow::Panel(super::panel::Control::Compatibility)),
            DrawerItem::plain(DrawerRow::OpenBigPicture),
        ]);
        items
    }

    pub(super) fn refresh_gamescope_integration(&mut self, cx: &mut Context<Self>) {
        if !cfg!(target_os = "linux") {
            return;
        }
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            b.spawn_blocking(irori_core_io::session_config::read_gamescope_integration)
                .await
                .unwrap_or(false)
        });
        cx.spawn(async move |this, cx| {
            if let Some(enabled) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    this.gamescope_integration = enabled;
                    cx.notify();
                })
            {
                tracing::debug!(?err, "overlay drawer closed before session config loaded");
            }
        })
        .detach();
    }

    pub(super) fn refresh_displays(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.hw.displays(false).await });
        cx.spawn(async move |this, cx| {
            if let Some(report) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    this.displays = report.displays.clone();
                    cx.notify();
                })
            {
                tracing::debug!(?err, "overlay drawer closed before displays loaded");
            }
        })
        .detach();
    }

    pub(super) fn display_modes_items(&self) -> Vec<DrawerItem> {
        if self.mode_confirm.is_some() {
            // Focus starts on index 0 (`RevertDisplayMode`) for safe auto-revert UX.
            return vec![
                DrawerItem::plain(DrawerRow::RevertDisplayMode),
                DrawerItem::plain(DrawerRow::KeepDisplayMode),
            ];
        }
        let Some(display) = self
            .displays
            .iter()
            .find(|d| d.primary && d.enabled && !d.connector.is_empty())
            .or_else(|| {
                self.displays
                    .iter()
                    .find(|d| d.enabled && !d.connector.is_empty())
            })
        else {
            return Vec::new();
        };
        irori_ui_bigpicture::display_modes::display_mode_choices(display)
            .into_iter()
            .map(|mode| {
                DrawerItem::plain(DrawerRow::SelectDisplayMode {
                    connector: display.connector.clone(),
                    mode,
                    active: display.current == Some(mode),
                })
            })
            .collect()
    }

    fn apply_drawer_display_mode(
        &mut self,
        connector: String,
        mode: irori_services::displays::DisplayMode,
        cx: &mut Context<Self>,
    ) {
        let prev_hint = self
            .displays
            .iter()
            .find(|d| d.connector == connector)
            .and_then(|d| d.current);
        let label = self
            .displays
            .iter()
            .find(|d| d.connector == connector)
            .map(|d| d.label())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| connector.clone());
        let b = irori_ui::backend(cx);
        let conn_task = connector.clone();
        let worker = b.clone();
        let task = irori_ui::state::run_infallible(cx, async move {
            worker
                .hw
                .apply_display_mode(conn_task, mode, prev_hint)
                .await
        });
        cx.spawn(async move |this, cx| {
            let Some(res) = task.await else {
                return;
            };
            let rollback = res.as_ref().ok().map(|a| (a.connector.clone(), a.previous));
            if let Err(err) = this.update(cx, |this, cx| match res {
                Ok(applied) => {
                    this.mode_confirm_gen = this.mode_confirm_gen.wrapping_add(1);
                    let confirm_gen = this.mode_confirm_gen;
                    this.mode_confirm =
                        Some(irori_ui_bigpicture::display_modes::DisplayModeConfirm::new(
                            applied.connector,
                            label,
                            applied.previous,
                            applied.applied,
                            confirm_gen,
                        ));
                    this.stack.set_focused_row(0);
                    this.mode_revert_task = Some(cx.spawn(async move |this, cx| {
                        for _ in 0..irori_ui_bigpicture::display_modes::MODE_REVERT_SECONDS {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(1))
                                .await;
                            let mut stop = false;
                            let res = this.update(cx, |this, cx| {
                                let matches = this
                                    .mode_confirm
                                    .as_ref()
                                    .is_some_and(|c| c.generation == confirm_gen);
                                if !matches {
                                    stop = true;
                                    return;
                                }
                                let expired = this.mode_confirm.as_mut().is_some_and(|c| c.tick());
                                if expired {
                                    stop = true;
                                    this.revert_drawer_display_mode(true, cx);
                                } else {
                                    cx.notify();
                                }
                            });
                            if res.is_err() || stop {
                                break;
                            }
                        }
                    }));
                    cx.notify();
                }
                Err(err) => {
                    tracing::warn!("drawer display mode switch failed: {err:#}");
                    this.set_status(t("bigpicture.display.error"), true, cx);
                }
            }) {
                tracing::debug!(?err, "overlay drawer closed before mode switch finished");
                // The release hook could not see the result yet.
                if let Some((connector, previous)) = rollback {
                    let worker = b.clone();
                    b.spawn(async move {
                        if let Err(err) = worker.hw.revert_display_mode(connector, previous).await {
                            tracing::warn!(?err, "late display mode rollback failed");
                        }
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn confirm_drawer_display_mode(&mut self, cx: &mut Context<Self>) {
        self.mode_revert_task = None;
        let Some(confirm) = self.mode_confirm.take() else {
            return;
        };
        let b = irori_ui::backend(cx);
        irori_ui::state::enqueue(cx, async move {
            if let Err(err) =
                b.hw.confirm_display_mode(confirm.connector, confirm.applied)
                    .await
            {
                tracing::warn!("confirming drawer display mode failed: {err:#}");
            }
        });
        self.set_status(t("bigpicture.display.mode_kept"), false, cx);
        self.refresh_displays(cx);
    }

    pub(super) fn revert_drawer_display_mode(&mut self, expired: bool, cx: &mut Context<Self>) {
        self.mode_revert_task = None;
        let Some(confirm) = self.mode_confirm.take() else {
            return;
        };
        let b = irori_ui::backend(cx);
        irori_ui::state::enqueue(cx, async move {
            if let Err(err) =
                b.hw.revert_display_mode(confirm.connector, confirm.previous)
                    .await
            {
                tracing::warn!("reverting drawer display mode failed: {err:#}");
            }
        });
        let key = if expired {
            "bigpicture.display.mode_auto_reverted"
        } else {
            "bigpicture.display.mode_reverted"
        };
        self.set_status(t(key), false, cx);
        self.refresh_displays(cx);
    }

    pub(super) fn refresh_brightness(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.hw.brightness().await });
        cx.spawn(async move |this, cx| {
            if let Some(level) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    let focus = this.focused_item(cx);
                    this.brightness = level.map(|br| br.percent);
                    this.restore_focus(focus, cx);
                    cx.notify();
                })
            {
                tracing::debug!(?err, "overlay drawer closed before brightness refreshed");
            }
        })
        .detach();
    }

    pub(super) fn handle_system_or_audio_activate(
        &mut self,
        row: &DrawerRow,
        cx: &mut Context<Self>,
    ) -> bool {
        match row {
            DrawerRow::MediaPlayPause => {
                spawn_media_cmd(MediaCmd::PlayPause, cx);
                true
            }
            DrawerRow::MediaSwitchPlayer => {
                irori_ui::backend(cx).hw.now_playing_cycle_player();
                true
            }
            DrawerRow::GameVolume => {
                self.change_audio(VolumeTarget::Game, None, cx);
                true
            }
            DrawerRow::SystemVolume => {
                self.change_audio(VolumeTarget::System, None, cx);
                true
            }
            DrawerRow::InputVolume => {
                self.change_audio(VolumeTarget::Microphone, None, cx);
                true
            }
            DrawerRow::OpenMicrophone | DrawerRow::OpenAudioOutputs => {
                self.stack.push(if *row == DrawerRow::OpenMicrophone {
                    DrawerPane::Microphone
                } else {
                    DrawerPane::AudioOutputs
                });
                self.scroll.scroll_to_item(0);
                self.refresh_audio(cx);
                cx.notify();
                true
            }
            DrawerRow::SelectDevice { input, id, .. } => {
                self.fetch_devices(Some((*input, id.clone())), cx);
                true
            }
            DrawerRow::DisconnectController { address, .. } => {
                let addr = address.clone();
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.hw.disconnect_bluetooth(&addr).await }).detach();
                true
            }
            DrawerRow::OpenBigPicture => {
                (self.on_promote_bp)(PendingBpDest::QuickAccess, cx);
                true
            }
            DrawerRow::DisplaySummary => {
                if irori_ui::backend(cx).hw.supports_display_mode_switch() {
                    self.stack.push(DrawerPane::DisplayModes);
                    self.scroll.scroll_to_item(0);
                    self.refresh_displays(cx);
                    cx.notify();
                } else {
                    self.set_status(t("bigpicture.display.modes_unsupported"), false, cx);
                }
                true
            }
            DrawerRow::SelectDisplayMode {
                connector,
                mode,
                active,
            } => {
                if !active {
                    self.apply_drawer_display_mode(connector.clone(), *mode, cx);
                }
                true
            }
            DrawerRow::KeepDisplayMode => {
                self.confirm_drawer_display_mode(cx);
                true
            }
            DrawerRow::RevertDisplayMode => {
                self.revert_drawer_display_mode(false, cx);
                true
            }
            DrawerRow::GlyphStyle
            | DrawerRow::ConfirmButton
            | DrawerRow::HidePointer
            | DrawerRow::ControllerProfileInfo
            | DrawerRow::GamescopeIntegration
            | DrawerRow::PauseGameOnSleep
            | DrawerRow::OfflineMode
            | DrawerRow::OverlaySide
            | DrawerRow::OverlayTrigger => self.step_system_or_audio_row(row, 1, cx),
            _ => false,
        }
    }

    pub(super) fn step_system_or_audio_row(
        &mut self,
        row: &DrawerRow,
        step: isize,
        cx: &mut Context<Self>,
    ) -> bool {
        let vol_step = crate::overlay::prefs(cx).volume_step();
        match row {
            DrawerRow::MediaPlayPause => {
                spawn_media_cmd(
                    if step > 0 {
                        MediaCmd::Next
                    } else {
                        MediaCmd::Prev
                    },
                    cx,
                );
                true
            }
            DrawerRow::MediaVolume => {
                spawn_media_cmd(MediaCmd::StepVol(if step > 0 { 10 } else { -10 }), cx);
                true
            }
            DrawerRow::MediaSwitchPlayer => {
                irori_ui::backend(cx).hw.now_playing_cycle_player();
                true
            }
            DrawerRow::GameVolume => {
                let delta = if step > 0 { vol_step } else { -vol_step };
                self.change_audio(VolumeTarget::Game, Some(delta), cx);
                true
            }
            DrawerRow::SystemVolume => {
                let delta = if step > 0 { vol_step } else { -vol_step };
                self.change_audio(VolumeTarget::System, Some(delta), cx);
                true
            }
            DrawerRow::InputVolume => {
                let delta = if step > 0 { vol_step } else { -vol_step };
                self.change_audio(VolumeTarget::Microphone, Some(delta), cx);
                true
            }
            DrawerRow::GlyphStyle => {
                self.update_app_settings(
                    move |app| {
                        app.controller.glyphs = step_glyph_style(app.controller.glyphs, step);
                    },
                    cx,
                );
                true
            }
            DrawerRow::ConfirmButton => {
                self.update_app_settings(
                    move |app| {
                        app.controller.confirm_button =
                            step_confirm_button(app.controller.confirm_button, step);
                    },
                    cx,
                );
                true
            }
            DrawerRow::HidePointer => {
                self.update_app_settings(
                    |app| app.controller.hide_pointer = !app.controller.hide_pointer,
                    cx,
                );
                true
            }
            DrawerRow::ControllerProfileInfo => {
                self.step_controller_profile(step, cx);
                true
            }
            DrawerRow::Brightness => {
                let Some(current) = self.brightness else {
                    return true;
                };
                let next = (i32::from(current) + if step > 0 { 5 } else { -5 }).clamp(5, 100) as u8;
                let b = irori_ui::backend(cx);
                let task = irori_ui::run(cx, async move { b.hw.set_brightness(next).await });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    this.update(cx, |this, cx| {
                        match result {
                            Ok(applied) => {
                                this.brightness = Some(applied);
                                this.status_banner = None;
                            }
                            Err(err) => {
                                tracing::debug!(?err, "overlay brightness change failed");
                                this.set_status(t("bigpicture.quick.live_failed"), true, cx);
                                this.refresh_brightness(cx);
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
                true
            }
            DrawerRow::GamescopeIntegration => {
                let next = !self.gamescope_integration;
                self.gamescope_integration = next;
                self.set_status(t("bigpicture.display.applies_next_session"), false, cx);
                let b = irori_ui::backend(cx);
                let task = irori_ui::state::run_infallible(cx, async move {
                    if let Err(err) = b.set_gamescope_integration(next).await {
                        tracing::warn!(?err, "saving IRORI_GAMESCOPE_INTEGRATION failed");
                        return !next;
                    }
                    next
                });
                cx.spawn(async move |this, cx| {
                    if let Some(saved) = task.await
                        && let Err(err) = this.update(cx, |this, cx| {
                            this.gamescope_integration = saved;
                            cx.notify();
                        })
                    {
                        tracing::debug!(?err, "overlay drawer closed before session config saved");
                    }
                })
                .detach();
                true
            }
            DrawerRow::PauseGameOnSleep => {
                self.update_app_settings(
                    |app| {
                        app.big_picture.pause_game_on_sleep = !app.big_picture.pause_game_on_sleep;
                    },
                    cx,
                );
                true
            }
            DrawerRow::OfflineMode => {
                let b = irori_ui::backend(cx);
                b.set_working_offline(!b.working_offline());
                cx.notify();
                true
            }
            DrawerRow::OverlaySide => {
                let next = match self.side {
                    OverlaySide::Right | OverlaySide::Center => OverlaySide::Left,
                    OverlaySide::Left => OverlaySide::Right,
                };
                self.side = next;
                (self.on_side_change)(next, cx);
                self.update_app_settings(move |app| app.overlay.side = next, cx);
                true
            }
            DrawerRow::OverlayTrigger => {
                if irori_core::platform::in_steam_game_mode() {
                    self.set_status(
                        t("bigpicture.overlay.drawer.steam_trigger_locked"),
                        false,
                        cx,
                    );
                    return true;
                }
                self.update_app_settings(
                    |app| {
                        app.overlay.toggle_trigger = match app.overlay.toggle_trigger {
                            OverlayToggleTrigger::Guide => OverlayToggleTrigger::SelectStart,
                            OverlayToggleTrigger::SelectStart => OverlayToggleTrigger::Guide,
                        };
                    },
                    cx,
                );
                true
            }
            _ => false,
        }
    }

    fn step_controller_profile(&mut self, step: isize, cx: &mut Context<Self>) {
        use irori_settings_schema::controller_prefs::{DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF};
        let custom_ids: Vec<String> = models(cx)
            .settings
            .read(cx)
            .app
            .controller
            .game_profiles
            .iter()
            .map(|p| p.id.clone())
            .collect();
        let mut choices: Vec<String> = Vec::with_capacity(3 + custom_ids.len());
        choices.push(String::new());
        choices.push(GAME_PROFILE_OFF.to_owned());
        choices.push(DEFAULT_GAME_PROFILE_ID.to_owned());
        choices.extend(custom_ids);
        let cur_ix = choices
            .iter()
            .position(|id| id == &self.game_settings.controller_profile)
            .unwrap_or(0) as isize;
        let next_ix = (cur_ix + step).rem_euclid(choices.len() as isize) as usize;
        if let Some(next) = choices.get(next_ix) {
            self.game_settings.controller_profile = next.clone();
            let effective = self.game_settings.clone();
            let game_id = self.game_id.clone();
            let b = irori_ui::backend(cx);
            irori_ui::state::enqueue(cx, async move {
                b.settings.set_game(&game_id, &effective);
            });
            cx.notify();
        }
    }

    pub(super) fn update_app_settings(
        &self,
        mutate: impl FnOnce(&mut irori_settings_schema::AppSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        irori_ui::state::enqueue(cx, async move {
            b.settings.update_app(mutate);
        });
        cx.notify();
    }
}

pub(super) fn overlay_trigger_label(trigger: OverlayToggleTrigger) -> SharedString {
    match trigger {
        OverlayToggleTrigger::Guide => t("bigpicture.overlay.drawer.trigger_guide"),
        OverlayToggleTrigger::SelectStart => t("bigpicture.overlay.drawer.trigger_select_start"),
    }
}

pub(super) fn overlay_side_label(side: OverlaySide) -> SharedString {
    match side {
        OverlaySide::Right | OverlaySide::Center => t("bigpicture.overlay.drawer.side_right"),
        OverlaySide::Left => t("bigpicture.overlay.drawer.side_left"),
    }
}

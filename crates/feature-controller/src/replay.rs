//! Unified Clip / Instant Replay Studio rendered inside `SettingsForm` for both
//! Global defaults (`Settings -> Game defaults -> Replay`) and Per-Game
//! settings (`Game Settings -> Clips`).

use irori_services_media_tuning::MediaTuningServiceExt as _;
mod capture_storage;
mod cards;
mod hero;
mod shortcuts;

use std::path::PathBuf;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, Hsla, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_core::settings::ReplaySettings;
use irori_services_media_tuning::{Recorder, RecorderInfo, ShortcutState};
use irori_ui::i18n::t;
use irori_ui::{backend, models};

/// Where gpu-screen-recorder is published.
pub(super) const FLATHUB_URL: &str = "https://flathub.org/apps/com.dec05eba.gpu_screen_recorder";

/// Minimum viewport width (in `rem`) for the 2-column Replay Bento layout.
const TWO_COL_MIN_REM: f32 = 76.0;

/// Subtle inset fill matching `irori_ui::surface::surface_inset`.
pub(super) fn inset_bg(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.45 } else { 0.60 };
    theme.muted.opacity(alpha)
}

pub struct ReplayPanel {
    /// The game whose settings are shown; `None` for global defaults.
    pub(super) game: Option<GameId>,
    /// `None` while probing; `Some(None)` if not installed; `Some(Some(_))` when ready.
    pub(super) recorder: Option<Option<(Recorder, RecorderInfo)>>,
    /// Whether 1-click user-scope Flatpak install is available on this host.
    pub(super) can_install_flatpak: Option<bool>,
    /// True while 1-click Flatpak installation of `gpu-screen-recorder` is running.
    pub(super) installing: bool,
    /// Cancellation token for an in-flight 1-click installation.
    pub(super) install_cancel: Option<CancellationToken>,
    /// Latest trimmed progress line from `flatpak install`.
    pub(super) install_status: Option<SharedString>,
    /// Last 1-click installation failure, if any.
    pub(super) install_error: Option<SharedString>,
    pub(super) shortcut: ShortcutState,
    pub(super) asking: bool,
    /// True for 2s after copying compositor shortcut lines.
    pub(super) copied: bool,
    /// Per-game disclosure state for the shortcuts block when replay is off.
    pub(super) ways_open: bool,
    /// Whether the custom connector input is expanded under Display chips.
    pub(super) custom_monitor_open: bool,
    pub(super) folder_input: Entity<InputState>,
    pub(super) monitor_input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl ReplayPanel {
    pub fn new(game: Option<GameId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings_model = models(cx).settings.clone();
        let initial = match &game {
            Some(id) => backend(cx).settings.game(id).replay,
            None => backend(cx).settings.app().game.replay.clone(),
        };
        let initial_folder = initial.folder.clone();
        let initial_monitor = initial.monitor.clone();

        let folder_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.field.replay_folder.placeholder"))
                .default_value(initial_folder)
        });
        let monitor_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.replay.custom_monitor_placeholder"))
                .default_value(initial_monitor)
        });

        let mut subs = vec![
            cx.observe(&settings_model, |_, _, cx| cx.notify()),
            // A buffer starts and stops with a session.
            cx.observe(&models(cx).statuses.clone(), |_, _, cx| cx.notify()),
        ];

        subs.push(cx.subscribe_in(
            &folder_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let val = state.read(cx).value().trim().to_string();
                    this.update_replay(|r| r.folder = val, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &monitor_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let val = state.read(cx).value().trim().to_string();
                    this.update_replay(|r| r.monitor = val, cx);
                }
            },
        ));

        let mut this = Self {
            game,
            recorder: None,
            can_install_flatpak: None,
            installing: false,
            install_cancel: None,
            install_status: None,
            install_error: None,
            shortcut: backend(cx).clip_shortcut(),
            asking: false,
            copied: false,
            ways_open: false,
            custom_monitor_open: false,
            folder_input,
            monitor_input,
            _subscriptions: subs,
        };
        this.detect(cx);
        this
    }

    pub(super) fn current_and_defaults(&self, cx: &App) -> (ReplaySettings, ReplaySettings) {
        let b = backend(cx);
        let defaults = b.settings.app().game.replay.clone();
        match &self.game {
            Some(id) => (b.settings.game(id).replay, defaults),
            None => (defaults, ReplaySettings::default()),
        }
    }

    pub(super) fn show_changed_markers(&self, cx: &App) -> bool {
        self.game.is_some()
            || models(cx)
                .settings
                .read(cx)
                .app
                .ui
                .highlight_changed_settings
    }

    pub(super) fn override_count(
        &self,
        current: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &App,
    ) -> usize {
        changed_replay_count(
            self.game.is_some(),
            models(cx)
                .settings
                .read(cx)
                .app
                .ui
                .highlight_changed_settings,
            current,
            defaults,
        )
    }

    pub(super) fn update_replay(
        &self,
        mutate: impl FnOnce(&mut ReplaySettings),
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        match &self.game {
            Some(id) => {
                let defaults = b.settings.app().game.replay.clone();
                let mut replay = b.settings.game(id).replay;
                mutate(&mut replay);
                if replay == defaults {
                    b.settings.set_game_value(id, "iroriReplay", None);
                } else if let Ok(val) = serde_json::to_value(&replay) {
                    b.settings.set_game_value(id, "iroriReplay", Some(val));
                }
            }
            None => {
                b.settings.update_app(|a| mutate(&mut a.game.replay));
            }
        }
        cx.notify();
    }

    pub(super) fn reset_all_overrides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let next = match &self.game {
            Some(id) => {
                b.settings.set_game_value(id, "iroriReplay", None);
                b.settings.app().game.replay.clone()
            }
            None => {
                let fresh = ReplaySettings::default();
                b.settings.update_app(|a| a.game.replay = fresh.clone());
                fresh
            }
        };
        self.custom_monitor_open = false;
        self.folder_input
            .update(cx, |s, cx| s.set_value(next.folder.clone(), window, cx));
        self.monitor_input
            .update(cx, |s, cx| s.set_value(next.monitor.clone(), window, cx));
        cx.notify();
    }

    pub(super) fn detect(&mut self, cx: &mut Context<Self>) {
        self.recorder = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let found = b.replay_recorder_info().await;
            let can_flatpak =
                irori_core::task::spawn_blocking(move || b.can_install_replay_flatpak())
                    .await
                    .unwrap_or(false);
            (found, can_flatpak)
        });
        cx.spawn(async move |this, cx| {
            let (found, can_flatpak) = task.await.unwrap_or((None, false));
            let _ = this.update(cx, |this, cx| {
                this.recorder = Some(found);
                this.can_install_flatpak = Some(can_flatpak);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn install_recorder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing {
            return;
        }
        let cancel = CancellationToken::new();
        self.installing = true;
        self.install_cancel = Some(cancel.clone());
        self.install_status = Some(t("settings.replay.install_checking"));
        self.install_error = None;
        cx.notify();

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.install_replay_recorder_with_progress(cancel, move |line| {
                let _ = tx.send(line.to_string());
            })
            .await
        });

        cx.spawn_in(window, async move |this, cx| {
            while let Some(line) = rx.recv().await {
                let ok = this.update(cx, |this, cx| {
                    this.install_status = Some(line.into());
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = false;
                this.install_cancel = None;
                this.install_status = None;
                match result {
                    Ok(true) => {
                        this.install_error = None;
                        window.push_notification(
                            Notification::success(t("settings.replay.installed_notice")),
                            cx,
                        );
                        this.detect(cx);
                    }
                    Ok(false) => {
                        this.install_error = None;
                        cx.notify();
                    }
                    Err(e) => {
                        let detail: SharedString = format!("{e:#}").into();
                        this.install_error = Some(detail.clone());
                        window.push_notification(
                            Notification::error(detail).title(t("settings.replay.install_failed")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn cancel_install(&mut self, cx: &mut Context<Self>) {
        if let Some(token) = self.install_cancel.take() {
            token.cancel();
        }
        self.install_status = Some(t("settings.replay.install_cancelling"));
        cx.notify();
    }

    pub(super) fn ask_for_shortcut(&mut self, cx: &mut Context<Self>) {
        self.asking = true;
        cx.notify();
        let b = backend(cx);
        let task =
            irori_ui::state::run_infallible(cx, async move { b.listen_for_clip_shortcut().await });
        cx.spawn(async move |this, cx| {
            let state = task.await.unwrap_or(ShortcutState::Unavailable);
            let _ = this.update(cx, |this, cx| {
                this.shortcut = state;
                this.asking = false;
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn set_shortcut(&mut self, state: ShortcutState, cx: &mut Context<Self>) {
        self.shortcut = state;
        cx.notify();
    }

    pub(crate) fn copy_binding(
        &mut self,
        lines: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(lines));
        self.copied = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_clips_folder(&self, folder: PathBuf, cx: &mut Context<Self>) {
        let task = irori_ui::state::run_infallible(cx, async move {
            let _ = tokio::fs::create_dir_all(&folder).await;
            folder
        });
        cx.spawn(async move |_, cx| {
            if let Some(dir) = task.await {
                cx.update(|cx| cx.open_with_system(&dir));
            }
        })
        .detach();
    }

    pub(super) fn browse_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.picker.choose_folder")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let Some(path) = picked else {
                return;
            };
            let text = path.display().to_string();
            let _ = this.update_in(cx, |this, window, cx| {
                this.folder_input
                    .update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                this.update_replay(|r| r.folder = text, cx);
            });
        })
        .detach();
    }

    pub(super) fn save_clip_now(&self, cx: &mut Context<Self>) {
        backend(cx).save_clip();
    }

    pub(super) fn format_size(mib: u64) -> String {
        if mib >= 1024 {
            format!("{:.1} GB", mib as f64 / 1024.0)
        } else {
            format!("{mib} MB")
        }
    }

    pub(super) fn format_duration(seconds: u32) -> String {
        if seconds >= 60 && seconds.is_multiple_of(60) {
            format!("{} min", seconds / 60)
        } else {
            format!("{seconds}s")
        }
    }
}

impl Render for ReplayPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (settings, defaults) = self.current_and_defaults(cx);
        if matches!(self.shortcut, ShortcutState::Off) && !self.asking {
            let current = backend(cx).clip_shortcut();
            if !matches!(current, ShortcutState::Off) {
                self.shortcut = current;
            }
        }

        let recording = backend(cx).replay();
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let two_col = viewport_rem >= TWO_COL_MIN_REM;

        let hero = self.render_hero(&settings, &defaults, recording.as_ref(), cx);
        let missing_recorder = matches!(self.recorder, Some(None));

        if !settings.enabled {
            let shortcuts_el = if self.game.is_none() {
                Some(self.render_shortcuts_card(cx))
            } else if !missing_recorder {
                Some(self.render_shortcuts_disclosure(cx))
            } else {
                None
            };
            return v_flex()
                .w_full()
                .max_w(rems(60.))
                .min_w_0()
                .gap_4()
                .child(hero)
                .children(shortcuts_el);
        }

        let video_card = self.render_video_buffer_card(&settings, &defaults, cx);
        let shortcuts_card = self.render_shortcuts_card(cx);
        let capture_card = self.render_capture_audio_card(&settings, &defaults, cx);
        let storage_card = self.render_storage_behavior_card(&settings, &defaults, cx);

        let body = if two_col {
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_4()
                        .child(video_card)
                        .child(shortcuts_card),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_4()
                        .child(capture_card)
                        .child(storage_card),
                )
        } else {
            v_flex()
                .w_full()
                .min_w_0()
                .gap_4()
                .child(video_card)
                .child(capture_card)
                .child(storage_card)
                .child(shortcuts_card)
        };

        v_flex()
            .w_full()
            .max_w(rems(84.))
            .min_w_0()
            .gap_4()
            .child(hero)
            .child(div().w_full().min_w_0().child(body))
    }
}

/// Count replay settings differing from `defaults` for either per-game
/// overrides or global `Highlight changed settings` mode.
pub(super) fn changed_replay_count(
    is_game: bool,
    highlight_changed: bool,
    current: &ReplaySettings,
    defaults: &ReplaySettings,
) -> usize {
    if !is_game && (!highlight_changed || !current.enabled) {
        return 0;
    }
    [
        current.enabled != defaults.enabled,
        current.seconds != defaults.seconds,
        current.quality != defaults.quality,
        current.fps != defaults.fps,
        current.resolution != defaults.resolution,
        current.codec != defaults.codec,
        current.hdr != defaults.hdr,
        current.storage != defaults.storage,
        is_game && current.folder != defaults.folder,
        current.cursor != defaults.cursor,
        current.restart != defaults.restart,
        current.journal != defaults.journal,
        current.capture != defaults.capture,
        current.monitor != defaults.monitor,
        current.audio != defaults.audio,
    ]
    .into_iter()
    .filter(|&changed| changed)
    .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_replay_count_tracks_global_highlight_and_ignores_dormant_children() {
        let def = ReplaySettings::default();
        let mut custom = ReplaySettings {
            seconds: 120,
            storage: "disk".into(),
            folder: "/custom/clips".into(),
            ..ReplaySettings::default()
        };

        assert_eq!(changed_replay_count(false, false, &custom, &def), 0);
        // While disabled globally, dormant child fields do not count.
        assert_eq!(changed_replay_count(false, true, &custom, &def), 0);

        custom.enabled = true;
        // Global mode counts enabled + seconds + storage, excluding directory path `folder`.
        assert_eq!(changed_replay_count(false, true, &custom, &def), 3);
        assert_eq!(changed_replay_count(false, false, &custom, &def), 0);
        // Per-game mode counts all 4 overrides including `folder`.
        assert_eq!(changed_replay_count(true, false, &custom, &def), 4);
    }
}

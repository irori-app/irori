//! What Big Picture asks the backend to do: game commands, favourites and
//! hidden games, and the quick menu's entries. Failures become notifications.

mod menu;

use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, SharedString, Window};
use irori_core::{GameId, GameInfo, InstallInfoQuery, InstallPlatform, UpdateRequest};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::{BigPictureView, Overlay};
use crate::model::{
    GameAction, GameState, default_install_request, default_platform, install_dir_for, is_romm_game,
};
use crate::text::store_name;

impl BigPictureView {
    pub(super) fn game_state(game: &GameInfo, cx: &App) -> GameState {
        let m = models(cx);
        let id = game.id();
        let lib = m.library.read(cx);
        let statuses = m.statuses.read(cx);
        GameState {
            installed: game.is_installed,
            installable: game.installable,
            playing: statuses.is_playing(&id),
            busy: statuses.kind(&id).filter(|k| k.is_busy()),
            in_queue: m.downloads.read(cx).queue.active.iter().any(|i| i.id == id),
            has_update: lib.has_update(&id),
            favourite: lib.is_favourite(&id),
            hidden: lib.is_hidden(&id),
            external: !irori_ui::backend(cx).store_manages_installs(id.runner),
            read_only: id.runner.is_read_only(),
            needs_prepare: false,
            sync_romm: is_romm_game(&id) && irori_ui::hooks::romm_configured(cx),
        }
    }

    /// Run `action` for `game`; Install uses `platform` when given, else
    /// the game's default. When `vanilla` is true, Play / PlayWithLog skip
    /// deploying mods for this launch.
    pub(crate) fn run_game_action(
        &mut self,
        action: GameAction,
        game: Arc<GameInfo>,
        platform: Option<InstallPlatform>,
        vanilla: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let id = game.id();
        if matches!(action, GameAction::Play | GameAction::PlayWithLog) {
            let other_running = b
                .running_games()
                .into_iter()
                .find(|r| r != &id)
                .or_else(|| {
                    models(cx)
                        .statuses
                        .read(cx)
                        .playing()
                        .find(|r| *r != &id)
                        .cloned()
                });
            if let Some(running) = other_running {
                self.open_picker(
                    super::picker::PickerKind::SwitchRunningGame {
                        running,
                        next: id,
                        platform,
                        vanilla,
                        with_log: action == GameAction::PlayWithLog,
                    },
                    cx,
                );
                return;
            }
        }
        self.run_game_action_direct(action, game, platform, vanilla, window, cx);
    }

    /// Stop `running`, wait briefly for it to exit cleanly, then launch `next`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn switch_running_game_and_launch(
        &mut self,
        running: GameId,
        next: GameId,
        platform: Option<InstallPlatform>,
        vanilla: bool,
        with_log: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(next_game) = self.find_game(&next).cloned() else {
            return;
        };
        let b = irori_ui::backend(cx);
        self.pending.insert(running.clone());
        self.pending.insert(next.clone());
        cx.notify();
        let stop_id = running.clone();
        let stop_task = irori_ui::run(cx, async move {
            let _ = b.stop(&stop_id).await;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
            while b.running_games().iter().any(|r| r == &stop_id)
                && std::time::Instant::now() < deadline
            {
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            }
            Ok::<_, anyhow::Error>(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let _ = stop_task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.pending.remove(&running);
                this.pending.remove(&next);
                let action = if with_log {
                    GameAction::PlayWithLog
                } else {
                    GameAction::Play
                };
                this.run_game_action_direct(action, next_game, platform, vanilla, window, cx);
            });
        })
        .detach();
    }

    fn run_game_action_direct(
        &mut self,
        action: GameAction,
        game: Arc<GameInfo>,
        platform: Option<InstallPlatform>,
        vanilla: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let id = game.id();
        let title = game.title.clone();
        let error = |key: &str| t_args(key, &[("title", title.as_str())]);
        // What a fix offered for a failed launch starts again.
        let verbose = LaunchParams {
            verbose: true,
            ..Default::default()
        };
        let retry = if action == GameAction::PlayWithLog {
            verbose.clone()
        } else {
            LaunchParams::default()
        };
        let (task, error_title): (irori_ui::BackendTask<Result<()>>, SharedString) = match action {
            GameAction::Play => {
                if irori_ui::hooks::before_launch(&id, &retry, window, cx) {
                    return;
                }
                self.emit_cue(crate::nav_sound::Cue::Launch, cx);
                // The log the user chose to watch stays in view instead.
                if !self.show_log {
                    self.open_launch_splash(game.clone(), cx);
                }
                let id = id.clone();
                (
                    irori_ui::run(cx, async move {
                        if vanilla {
                            b.launch_game_vanilla(&id).await
                        } else {
                            b.launch(&id, None, Vec::new()).await
                        }
                    }),
                    error("bigpicture.error.launch"),
                )
            }
            GameAction::Prepare => {
                let id = id.clone();
                let bundled = self
                    .page
                    .as_ref()
                    .map(|p| p.extras.matched_bundled.clone())
                    .unwrap_or_default();
                let ready = t_args("bigpicture.prepare.ready", &[("title", title.as_str())]);
                let failed_title = error("bigpicture.error.prepare");
                let task = irori_ui::run(cx, async move {
                    if !bundled.is_empty() {
                        b.install_bundled_redists(&id, bundled).await
                    } else {
                        b.prepare_game(&id, irori_core::PrepareMode::Interactive)
                            .await
                    }
                });
                cx.spawn_in(window, async move |this, cx| {
                    let result = task.await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(report) if report.has_failures() => {
                            this.show_log = true;
                            let detail = report
                                .failed_steps()
                                .next()
                                .map(|s| s.label.clone())
                                .unwrap_or_default();
                            window.push_notification(
                                Notification::error(detail).title(failed_title),
                                cx,
                            );
                            cx.notify();
                        }
                        Ok(_) => {
                            if let Some(page) = &mut this.page {
                                page.extras.needs_prepare = false;
                                page.extras.matched_bundled.clear();
                            }
                            window.push_notification(Notification::success(ready), cx);
                            cx.notify();
                        }
                        Err(e) if irori_services::LaunchCancelled::of(&e) => {}
                        Err(e) => {
                            window.push_notification(
                                Notification::error(format!("{e:#}")).title(failed_title),
                                cx,
                            );
                        }
                    });
                })
                .detach();
                return;
            }
            GameAction::PlayWithLog => {
                if irori_ui::hooks::before_launch(&id, &verbose, window, cx) {
                    return;
                }
                self.show_log = true;
                let id = id.clone();
                let params = verbose.clone();
                (
                    irori_ui::run(cx, async move {
                        if vanilla {
                            b.launch_game_vanilla_with(&id, params).await
                        } else {
                            b.launch_with(&id, params).await
                        }
                    }),
                    error("bigpicture.error.launch"),
                )
            }
            GameAction::Stop => {
                let id = id.clone();
                (
                    irori_ui::run(cx, async move { b.stop(&id).await }),
                    error("bigpicture.error.stop"),
                )
            }
            // The desktop answers at once; failures are told there.
            GameAction::BackToGame => {
                self.emit_cue(crate::nav_sound::Cue::Launch, cx);
                self.bg_grab = None;
                irori_ui::game_window::back_to_game(id, window, cx);
                return;
            }
            // The launch itself ends quietly; nothing to track here.
            GameAction::CancelLaunch => {
                self.emit_cue(crate::nav_sound::Cue::Back, cx);
                b.cancel_launch(&id);
                return;
            }
            GameAction::Install => {
                if id.runner.is_read_only() {
                    return;
                }
                if !b.store_manages_installs(id.runner) {
                    let id = id.clone();
                    (
                        irori_ui::run(cx, async move {
                            b.client_action(&id, irori_core::ClientAction::Install)
                                .await
                        }),
                        error("bigpicture.error.install"),
                    )
                } else {
                    let app = models(cx).settings.read(cx).app.clone();
                    let dir = install_dir_for(&app, &id);
                    let platform = platform.unwrap_or_else(|| default_platform(&game));
                    let id = id.clone();
                    let game = game.clone();
                    (
                        irori_ui::run(cx, async move {
                            let third_party = |launcher: &str| {
                                t_args(
                                    "bigpicture.error.third_party",
                                    &[("title", game.title.as_str()), ("launcher", launcher)],
                                )
                            };
                            if let Some(launcher) = &game.third_party_managed_app {
                                bail!("{}", third_party(launcher));
                            }
                            let store = b.store(id.runner).with_context(|| {
                                t_args(
                                    "bigpicture.error.store_unavailable",
                                    &[("store", store_name(id.runner).as_str())],
                                )
                            })?;
                            let info = store
                                .install_info(&id.app_name, platform, &InstallInfoQuery::default())
                                .await
                                .with_context(|| t("bigpicture.error.install_options"))?;
                            if let Some(launcher) = &info.third_party_managed_app {
                                bail!("{}", third_party(launcher));
                            }
                            let request = default_install_request(&info, &dir, platform);
                            b.enqueue_install(id, game.title.clone(), request, info.download_size);
                            Ok(())
                        }),
                        error("bigpicture.error.install"),
                    )
                }
            }
            GameAction::CancelDownload => {
                let id = id.clone();
                (
                    irori_ui::run(cx, async move {
                        b.cancel_download(&id, true);
                        Ok(())
                    }),
                    error("bigpicture.error.cancel_download"),
                )
            }
            GameAction::Update => {
                let id = id.clone();
                let queued_title = title.clone();
                (
                    irori_ui::run(cx, async move {
                        b.enqueue_update(id, queued_title, UpdateRequest::default());
                        Ok(())
                    }),
                    error("bigpicture.error.update"),
                )
            }
            // Asks first; see `Overlay::Uninstall`.
            GameAction::Uninstall => return,
            GameAction::SyncRomm => {
                self.sync_romm(window, cx);
                return;
            }
        };
        self.track(id, task, error_title, retry, window, cx);
    }

    pub(super) fn uninstall(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let b = irori_ui::backend(cx);
        let managed = b.store_manages_installs(id.runner);
        let args = self.uninstall_opts;
        let task_id = id.clone();
        let task = irori_ui::run(cx, async move {
            if managed {
                b.uninstall(&task_id, args).await
            } else {
                b.client_action(&task_id, irori_core::ClientAction::Uninstall)
                    .await
            }
        });
        let error_title = t_args("bigpicture.error.uninstall", &[("title", title.as_str())]);
        self.track(id, task, error_title, LaunchParams::default(), window, cx);
    }

    pub(crate) fn repair_game(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let b = irori_ui::backend(cx);
        let task_id = id.clone();
        let task = irori_ui::run(cx, async move { b.repair(&task_id).await });
        let error_title = t_args("bigpicture.error.repair", &[("title", title.as_str())]);
        self.track(id, task, error_title, LaunchParams::default(), window, cx);
    }

    pub(crate) fn move_game_install(
        &mut self,
        id: GameId,
        dest: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let b = irori_ui::backend(cx);
        let task_id = id.clone();
        let task = irori_ui::run(cx, async move { b.move_install(&task_id, dest).await });
        let error_title = t_args("bigpicture.error.move", &[("title", title.as_str())]);
        self.track(id, task, error_title, LaunchParams::default(), window, cx);
    }

    pub(crate) fn import_game_folder(
        &mut self,
        id: GameId,
        folder: std::path::PathBuf,
        platform: InstallPlatform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let b = irori_ui::backend(cx);
        let task_id = id.clone();
        let task = irori_ui::run(
            cx,
            async move { b.import(&task_id, &folder, platform).await },
        );
        let error_title = t_args("bigpicture.error.import", &[("title", title.as_str())]);
        self.track(id, task, error_title, LaunchParams::default(), window, cx);
    }

    pub(crate) fn run_client_action(
        &mut self,
        id: GameId,
        action: irori_core::ClientAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let b = irori_ui::backend(cx);
        let task_id = id.clone();
        let task = irori_ui::run(cx, async move { b.client_action(&task_id, action).await });
        let error_title = t_args("bigpicture.error.launch", &[("title", title.as_str())]);
        self.track(id, task, error_title, LaunchParams::default(), window, cx);
    }

    /// Mark `id` busy until `task` finishes, then report a failure (a
    /// launch's fix starts the game again with `retry`).
    fn track(
        &mut self,
        id: GameId,
        task: irori_ui::BackendTask<Result<()>>,
        error_title: SharedString,
        retry: LaunchParams,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending.insert(id.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.pending.remove(&id);
                this.launch_task_finished(&id, result.is_ok(), cx);
                match result {
                    Ok(()) => {}
                    Err(e) if irori_core::ExecutableChoiceRequired::of(&e).is_some() => {
                        this.open_executable_chooser(id, Some(retry.verbose), window, cx);
                    }
                    // Only Play can hit saves that changed in both places.
                    Err(e)
                        if irori_ui::save_conflict::resolve_launch_error(
                            &id,
                            retry.clone(),
                            &e,
                            window,
                            cx,
                        ) => {}
                    Err(e) if irori_ui::hooks::resolve_launch_error(&id, retry, &e, window, cx) => {
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(error_title),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Open the controller-friendly executable chooser overlay for `id`,
    /// scanning ranked candidates off the UI thread.
    pub(super) fn open_executable_chooser(
        &mut self,
        id: GameId,
        retry_verbose: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        self.overlay = Some(Overlay::ChooseExecutable {
            id: id.clone(),
            title,
            candidates: Vec::new(),
            loading: true,
            ix: 0,
            retry_verbose,
        });
        cx.notify();
        let b = irori_ui::backend(cx);
        let lookup = id.clone();
        let task = irori_ui::run(cx, async move { b.executable_candidates(&lookup).await });
        cx.spawn_in(window, async move |this, cx| {
            let found = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if let Some(Overlay::ChooseExecutable {
                    id: open_id,
                    candidates,
                    loading,
                    ix,
                    ..
                }) = &mut this.overlay
                    && *open_id == id
                {
                    *candidates = found;
                    *loading = false;
                    *ix = 0;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Persist a chosen executable in Big Picture and immediately launch when
    /// `retry_verbose` is set.
    pub(super) fn pick_executable(
        &mut self,
        id: GameId,
        choice: Option<String>,
        retry_verbose: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let save_id = id.clone();
        let task = irori_ui::run(
            cx,
            async move { b.set_game_executable(&save_id, choice).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(()) => {
                    if let Some(verbose) = retry_verbose {
                        let params = LaunchParams {
                            verbose,
                            ..Default::default()
                        };
                        let b = irori_ui::backend(cx);
                        let title = this
                            .find_game(&id)
                            .map(|g| g.title.clone())
                            .unwrap_or_else(|| id.app_name.to_string());
                        let error_title =
                            t_args("bigpicture.error.launch", &[("title", title.as_str())]);
                        let launch_id = id.clone();
                        let launch_params = params.clone();
                        let launch_task = irori_ui::run(cx, async move {
                            b.launch_with(&launch_id, launch_params).await
                        });
                        this.track(id, launch_task, error_title, params, window, cx);
                    } else {
                        window.push_notification(
                            Notification::success(t("bigpicture.exe_picker.saved")),
                            cx,
                        );
                    }
                }
                Err(e) => {
                    window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("bigpicture.exe_picker.save_failed")),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// Saving user data writes a file, so it runs off the UI thread.
    pub(super) fn set_favourite(&mut self, id: GameId, on: bool, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move { b.userdata.set_favourite(&id, on) })
            .detach();
    }

    pub(super) fn set_hidden(&mut self, id: GameId, on: bool, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move { b.userdata.set_hidden(&id, on) }).detach();
    }
}

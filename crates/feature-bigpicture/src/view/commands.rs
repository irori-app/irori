//! What Big Picture asks the backend to do: game commands, favourites and
//! hidden games, and the quick menu's entries. Failures become notifications.

use irori_services_mods::ModsServiceExt as _;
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
    pub(super) fn cleanup_on_release(
        &mut self,
        window_handle: gpui_kit::AnyWindowHandle,
        cx: &mut App,
    ) {
        crate::session::save(
            crate::session::BigPictureSession {
                tab: self.tab,
                grid: self.grid.clone(),
                home_focus: self.home_focus,
                library_filter: self.library.filter.clone(),
                library_ix: self.library.ix,
                page_id: self.page.as_ref().map(|p| p.id.clone()),
                show_log: self.show_log,
            },
            cx,
        );
        if let Some(img) = self.active_picture.take() {
            irori_ui::art::drop_image_asset_in(img, window_handle, cx);
        }
        if let Some(tuning) = self.tuning.as_ref() {
            tuning.cleanup_on_release(cx);
        }
        if let Some(intro) = self.intro.take() {
            intro.cleanup(cx);
        }
        self.packs.bp_packs_panel = None;
        self.packs.bp_trial_bar = None;
        let report = self.packs.pack_ambient.stop_immediate();
        tracing::debug!(
            generation = report.generation,
            "stopped pack ambient on release"
        );
        if self.look.pack.as_ref().is_some_and(|p| p.is_trial) {
            self.packs.teardown(cx);
        }
        super::restore_minimized_on_blur(cx);
    }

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
            external: !irori_ui::backend(cx).store_manages_installs(&id.runner),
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
                    super::PickerKind::SwitchRunningGame {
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
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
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
        let retry = LaunchParams {
            verbose: action == GameAction::PlayWithLog,
            ..Default::default()
        };
        let (task, error_title): (irori_ui::BackendTask<Result<()>>, SharedString) = match action {
            GameAction::Play | GameAction::PlayWithLog => {
                if irori_ui::hooks::before_launch(&id, &retry, window, cx) {
                    return;
                }
                irori_ui::ambient_media::hold_for_launch(id.clone(), cx);
                let with_log = action == GameAction::PlayWithLog;
                if with_log {
                    self.show_log = true;
                } else {
                    self.emit_cue(crate::nav_sound::Cue::Launch, cx);
                    // The log the user chose to watch stays in view instead.
                    if !self.show_log {
                        self.open_launch_splash(game.clone(), cx);
                    }
                }
                let id = id.clone();
                let params = retry.clone();
                (
                    irori_ui::run(cx, async move {
                        match (with_log, vanilla) {
                            (false, true) => b.launch_game_vanilla(&id).await,
                            (false, false) => b.launch(&id, None, Vec::new()).await,
                            (true, true) => b.launch_game_vanilla_with(&id, params).await,
                            (true, false) => b.launch_with(&id, params).await,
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
                        Err(e) => window.push_notification(
                            Notification::error(format!("{e:#}")).title(failed_title),
                            cx,
                        ),
                    });
                })
                .detach();
                return;
            }
            GameAction::Stop => {
                let tid = id.clone();
                (
                    irori_ui::run(cx, async move { b.stop(&tid).await }),
                    error("bigpicture.error.stop"),
                )
            }
            GameAction::BackToGame => {
                self.emit_cue(crate::nav_sound::Cue::Launch, cx);
                self.bg_grab = None;
                irori_ui::game_window::back_to_game(id, window, cx);
                return;
            }
            GameAction::CancelLaunch => {
                self.emit_cue(crate::nav_sound::Cue::Back, cx);
                b.cancel_launch(&id);
                return;
            }
            GameAction::Install => {
                if id.runner.is_read_only() {
                    return;
                }
                let (tid, game) = (id.clone(), game.clone());
                let task = if !b.store_manages_installs(&id.runner) {
                    irori_ui::run(cx, async move {
                        b.client_action(&tid, irori_core::ClientAction::Install)
                            .await
                    })
                } else {
                    let dir = install_dir_for(&models(cx).settings.read(cx).app, &id);
                    let platform = platform.unwrap_or_else(|| default_platform(&game));
                    irori_ui::run(cx, async move {
                        let third_party = |launcher: &str| {
                            t_args(
                                "bigpicture.error.third_party",
                                &[("title", game.title.as_str()), ("launcher", launcher)],
                            )
                        };
                        if let Some(launcher) = unsupported_third_party_launcher(&game, None) {
                            bail!("{}", third_party(launcher));
                        }
                        let store = b.store(&tid.runner).with_context(|| {
                            t_args(
                                "bigpicture.error.store_unavailable",
                                &[("store", store_name(tid.runner.clone()).as_str())],
                            )
                        })?;
                        let info = store
                            .install_info(&tid.app_name, platform, &InstallInfoQuery::default())
                            .await
                            .with_context(|| t("bigpicture.error.install_options"))?;
                        if let Some(launcher) = unsupported_third_party_launcher(
                            &game,
                            info.third_party_managed_app.as_deref(),
                        ) {
                            bail!("{}", third_party(launcher));
                        }
                        let req = default_install_request(&info, &dir, platform);
                        b.enqueue_install(tid, game.title.clone(), req, info.download_size);
                        Ok(())
                    })
                };
                (task, error("bigpicture.error.install"))
            }
            GameAction::CancelDownload => {
                let tid = id.clone();
                (
                    irori_ui::run(cx, async move {
                        b.cancel_download(&tid, true);
                        Ok(())
                    }),
                    error("bigpicture.error.cancel_download"),
                )
            }
            GameAction::Update => {
                let (tid, qtitle) = (id.clone(), title.clone());
                (
                    irori_ui::run(cx, async move {
                        b.enqueue_update(tid, qtitle, UpdateRequest::default());
                        Ok(())
                    }),
                    error("bigpicture.error.update"),
                )
            }
            GameAction::Uninstall => return,
            GameAction::SyncRomm => {
                self.sync_romm(window, cx);
                return;
            }
        };
        self.track(id, task, error_title, retry, window, cx);
    }

    fn track_default(
        &mut self,
        id: GameId,
        error_key: &'static str,
        task: irori_ui::BackendTask<Result<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.game_title_or_id(&id);
        let error_title = t_args(error_key, &[("title", title.as_str())]);
        self.track(id, task, error_title, LaunchParams::default(), window, cx);
    }

    pub(super) fn uninstall(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        let (b, args, tid) = (irori_ui::backend(cx), self.uninstall_opts, id.clone());
        let managed = b.store_manages_installs(&id.runner);
        let task = irori_ui::run(cx, async move {
            if managed {
                b.uninstall(&tid, args).await
            } else {
                b.client_action(&tid, irori_core::ClientAction::Uninstall)
                    .await
            }
        });
        self.track_default(id, "bigpicture.error.uninstall", task, window, cx);
    }

    pub(crate) fn repair_game(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        let (b, tid) = (irori_ui::backend(cx), id.clone());
        let task = irori_ui::run(cx, async move { b.repair(&tid).await });
        self.track_default(id, "bigpicture.error.repair", task, window, cx);
    }

    pub(crate) fn move_game_install(
        &mut self,
        id: GameId,
        dest: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, tid) = (irori_ui::backend(cx), id.clone());
        let task = irori_ui::run(cx, async move { b.move_install(&tid, dest).await });
        self.track_default(id, "bigpicture.error.move", task, window, cx);
    }

    pub(crate) fn import_game_folder(
        &mut self,
        id: GameId,
        folder: std::path::PathBuf,
        platform: InstallPlatform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, tid) = (irori_ui::backend(cx), id.clone());
        let task = irori_ui::run(cx, async move { b.import(&tid, &folder, platform).await });
        self.track_default(id, "bigpicture.error.import", task, window, cx);
    }

    pub(crate) fn run_client_action(
        &mut self,
        id: GameId,
        action: irori_core::ClientAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, tid) = (irori_ui::backend(cx), id.clone());
        let task = irori_ui::run(cx, async move { b.client_action(&tid, action).await });
        self.track_default(id, "bigpicture.error.launch", task, window, cx);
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
        let title = self.game_title_or_id(&id);
        self.overlay = Some(Overlay::ChooseExecutable {
            id: id.clone(),
            title,
            candidates: Vec::new(),
            loading: true,
            ix: 0,
            retry_verbose,
        });
        cx.notify();
        let (b, lookup) = (irori_ui::backend(cx), id.clone());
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
        let (b, save_id) = (irori_ui::backend(cx), id.clone());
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
                        let (b, launch_id, launch_params) =
                            (irori_ui::backend(cx), id.clone(), params.clone());
                        let title = this.game_title_or_id(&id);
                        let error_title =
                            t_args("bigpicture.error.launch", &[("title", title.as_str())]);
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
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}"))
                        .title(t("bigpicture.exe_picker.save_failed")),
                    cx,
                ),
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

    pub(super) fn return_game(
        &self,
        _cx: &App,
        fallback: impl FnOnce() -> Option<GameId>,
    ) -> Option<GameId> {
        #[cfg(windows)]
        {
            use irori_services::game_window::GameWindowSource as _;
            select_return(
                self.drawer_return.as_ref(),
                |id| irori_ui::backend(_cx).window_session(id),
                fallback,
            )
        }
        #[cfg(not(windows))]
        {
            fallback()
        }
    }

    pub(super) fn apply_pending_ingame_return(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.intro = None;
        self.menu_guard_until =
            Some(std::time::Instant::now() + std::time::Duration::from_millis(900));
        #[cfg(windows)]
        {
            self.drawer_return = irori_ui_bigpicture::overlay_state::take_drawer_return(cx);
        }
        if irori_ui_bigpicture::overlay_state::take_pending_compose_osk(cx) {
            self.close_all_modals(cx);
            self.open_game_osk_modal(cx);
            self.focus.focus(window, cx);
            return;
        }
        #[cfg(any(target_os = "linux", windows, test))]
        match irori_ui_bigpicture::overlay_state::take_pending_bp_dest(cx) {
            Some(irori_ui_bigpicture::overlay_state::PendingBpDest::Home) => {
                self.page = None;
                self.close_all_modals(cx);
                self.set_tab(super::Tab::Home, cx);
                self.focus.focus(window, cx);
                return;
            }
            Some(irori_ui_bigpicture::overlay_state::PendingBpDest::Library) => {
                self.page = None;
                self.close_all_modals(cx);
                self.set_tab(super::Tab::Library, cx);
                self.focus.focus(window, cx);
                return;
            }
            Some(irori_ui_bigpicture::overlay_state::PendingBpDest::Mods) => {
                self.page = None;
                self.close_all_modals(cx);
                self.open_mod_store(None, cx);
                self.focus.focus(window, cx);
                return;
            }
            Some(irori_ui_bigpicture::overlay_state::PendingBpDest::Friends(game)) => {
                // The native surface is gone. Leave the exact game's Resume
                // command underneath Friends, even with several games open.
                if let Some(game) = self.return_game(cx, || Some(game))
                    && irori_ui::backend(cx).session_started(&game).is_some()
                {
                    self.return_home_for_running_game(game.clone(), cx);
                    self.open_menu(cx);
                    self.with_bridge(None, cx, |this, _, cx| {
                        if let Some(qa) = this.quick_access.as_ref() {
                            qa.focus_resume(&game, cx);
                        }
                    });
                } else {
                    self.page = None;
                    self.close_all_modals(cx);
                    self.set_tab(super::Tab::Home, cx);
                }
                self.focus.focus(window, cx);
                window.defer(cx, irori_ui::hooks::open_friends_hub);
                return;
            }
            Some(irori_ui_bigpicture::overlay_state::PendingBpDest::QuickAccess) | None => {}
        }
        if let Some(running_id) = self.return_game(cx, || {
            irori_ui_bigpicture::overlay_state::running_game(cx)
                .or_else(|| irori_ui::backend(cx).running_games().into_iter().next())
        }) {
            self.return_home_for_running_game(running_id, cx);
        } else {
            self.page = None;
            self.close_all_modals(cx);
            self.tab = super::Tab::Home;
            self.home_focus = super::HomeFocus::Games;
            self.after_focus_change(cx);
        }
        self.focus.focus(window, cx);
    }
}

/// Never substitute a different game if the verified session has ended.
#[cfg(any(windows, test))]
pub(super) fn select_return(
    bound: Option<&(GameId, std::time::Instant)>,
    session: impl FnOnce(&GameId) -> Option<std::time::Instant>,
    fallback: impl FnOnce() -> Option<GameId>,
) -> Option<GameId> {
    match bound {
        Some((id, started)) => (session(id) == Some(*started)).then(|| id.clone()),
        None => fallback(),
    }
}

/// Name of the third-party launcher blocking installation, or `None` when Irori
/// can install the title (native builds, EA app, and Ubisoft Connect).
pub(super) fn unsupported_third_party_launcher<'a>(
    game: &'a GameInfo,
    info_launcher: Option<&'a str>,
) -> Option<&'a str> {
    if game.is_ea_managed || game.is_ubisoft_managed {
        return None;
    }
    info_launcher.or(game.third_party_managed_app.as_deref())
}

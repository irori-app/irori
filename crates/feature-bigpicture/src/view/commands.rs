//! What Big Picture asks the backend to do: game commands, favourites and
//! hidden games, and the quick menu's entries. Failures become notifications.

use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, SharedString, Task, Window};
use irori_core::{GameId, GameInfo, InstallInfoQuery, InstallPlatform, RemoveArgs, UpdateRequest};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::{BigPictureView, Overlay, page};
use crate::model::{
    GameAction, GameState, MenuItem, default_install_request, default_platform, install_dir_for,
    is_romm_game, menu_items, next_scale,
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
            external: !id.runner.manages_installs(),
            read_only: id.runner.is_read_only(),
            needs_prepare: false,
            sync_romm: is_romm_game(&id) && irori_ui::hooks::romm_configured(cx),
        }
    }

    /// Run `action` for `game`; Install uses `platform` when given, else
    /// the game's default. When `vanilla` is true, Play / PlayWithLog skip
    /// deploying mods for this launch.
    pub(super) fn run_game_action(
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
        let (task, error_title): (Task<Result<()>>, SharedString) = match action {
            GameAction::Play => {
                if irori_ui::hooks::before_launch(&id, &retry, window, cx) {
                    return;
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
                irori_ui::game_window::back_to_game(id, window, cx);
                return;
            }
            // The launch itself ends quietly; nothing to track here.
            GameAction::CancelLaunch => {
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
        let task_id = id.clone();
        let task = irori_ui::run(cx, async move {
            b.uninstall(
                &task_id,
                RemoveArgs {
                    delete_files: true,
                    ..Default::default()
                },
            )
            .await
        });
        let error_title = t_args("bigpicture.error.uninstall", &[("title", title.as_str())]);
        self.track(id, task, error_title, LaunchParams::default(), window, cx);
    }

    /// Mark `id` busy until `task` finishes, then report a failure (a
    /// launch's fix starts the game again with `retry`).
    fn track(
        &mut self,
        id: GameId,
        task: Task<Result<()>>,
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
                match result {
                    Ok(()) => {}
                    Err(e) if irori_core::ExecutableChoiceRequired::of(&e).is_some() => {
                        this.open_executable_chooser(id, Some(retry.verbose), window, cx);
                    }
                    // Only Play can hit saves that changed in both places.
                    Err(e)
                        if irori_ui::save_conflict::resolve_launch_error(
                            &id, retry, &e, window, cx,
                        ) => {}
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

    pub(super) fn menu(&self, cx: &App) -> Vec<MenuItem> {
        let m = models(cx);
        let dl = m.downloads.read(cx);
        let queue = &dl.queue;
        let web = &dl.web;
        let active = !queue.active.is_empty() || !web.active.is_empty();
        let web_paused = web.paused
            || (!web.active.is_empty()
                && web
                    .active
                    .iter()
                    .all(|w| w.state == irori_services::WebDownloadState::Paused));
        let paused = match (!queue.active.is_empty(), !web.active.is_empty()) {
            (true, true) => queue.paused && web_paused,
            (true, false) => queue.paused,
            (false, true) => web_paused,
            (false, false) => false,
        };
        let app = &m.settings.read(cx).app;
        menu_items(
            active,
            paused,
            irori_ui::hooks::romm_configured(cx),
            app.ui.big_picture_scale,
            self.look.layout(),
            app.big_picture.sounds,
            &self.power,
        )
    }

    pub(super) fn activate_menu_item(
        &mut self,
        item: MenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        match item {
            MenuItem::PauseDownloads | MenuItem::ResumeDownloads => {
                let pause = item == MenuItem::PauseDownloads;
                let task = irori_ui::run(cx, async move {
                    if pause {
                        b.pause_all_downloads();
                    } else {
                        b.resume_all_downloads();
                    }
                    Ok(())
                });
                cx.spawn_in(window, async move |_, cx| {
                    if let Err(e) = task.await {
                        let _ = cx.update(|window, cx| {
                            window.push_notification(
                                Notification::error(format!("{e:#}"))
                                    .title(t("bigpicture.error.downloads")),
                                cx,
                            )
                        });
                    }
                })
                .detach();
            }
            MenuItem::InterfaceSize(current) => {
                let next = next_scale(current);
                let task = irori_ui::run(cx, async move {
                    b.settings.update_app(|app| app.ui.big_picture_scale = next);
                    Ok::<_, anyhow::Error>(())
                });
                task.detach();
            }
            MenuItem::Layout(_) => self.next_layout(cx),
            MenuItem::Sounds(current) => {
                let next = crate::model::next_sounds(current);
                let task = irori_ui::run(cx, async move {
                    b.settings.update_app(|app| app.big_picture.sounds = next);
                    Ok::<_, anyhow::Error>(())
                });
                task.detach();
            }
            MenuItem::Themes => self.open_editor(window, cx),
            MenuItem::ToggleFullscreen => window.toggle_fullscreen(),
            MenuItem::SetUpEmulation => {
                self.overlay = None;
                crate::exit_big_picture(cx);
                irori_ui::hooks::open_emulation_setup(window, cx);
            }
            MenuItem::SyncRomm => self.sync_romm(window, cx),
            MenuItem::ExitBigPicture => {
                self.overlay = None;
                crate::exit_big_picture(cx);
            }
            MenuItem::SoundOutput => self.switch_output(1, window, cx),
            MenuItem::QuitIrori => cx.quit(),
            MenuItem::Power(action) => self.overlay = Some(Overlay::Power { action, choice: 0 }),
        }
        cx.notify();
    }

    /// Run an on-demand RomM library sync and report completion or error via a
    /// Big Picture notification without leaving Game Mode.
    pub(super) fn sync_romm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.syncing_romm {
            return;
        }
        let Some(task) = irori_ui::hooks::sync_romm(cx) else {
            return;
        };
        self.syncing_romm = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.syncing_romm = false;
                match result {
                    Ok(summary) => {
                        let msg = if summary.games == 1 {
                            t("bigpicture.romm.sync_done_one")
                        } else {
                            t_args(
                                "bigpicture.romm.sync_done_other",
                                &[("count", &summary.games.to_string())],
                            )
                        };
                        window.push_notification(Notification::success(msg), cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("bigpicture.romm.sync_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Load locally cached compat, achievements, HLTB, and per-game settings
    /// overrides off the UI thread (zero network calls).
    pub(super) fn load_page_extras(
        id: GameId,
        game: Option<Arc<GameInfo>>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let b = irori_ui::backend(cx);
        let defaults = models(cx).settings.read(cx).app.game.clone();
        let (key, read_id) = (id.key(), id.clone());
        let read_task = irori_ui::run(cx, async move {
            let compat = match game.as_ref() {
                Some(g) => b
                    .cached_compat(g)
                    .await
                    .flatten()
                    .map(|c| page::CachedCompat {
                        protondb: c
                            .protondb
                            .map(|t| t.label())
                            .filter(|l| !matches!(*l, "Pending" | "Unknown")),
                        steam_deck: c.steam_deck.map(|d| d.label()).filter(|l| *l != "Unknown"),
                    }),
                None => None,
            };
            let achievements = b.achievement_index().await.games.get(&key).cloned();
            let b_set = b.clone();
            let mods_id = read_id.clone();
            let prep_id = read_id.clone();
            let overrides_count = b
                .spawn_blocking(move || b_set.settings.overrides(&read_id))
                .await
                .ok()
                .map(|o| page::count_effective_overrides(&defaults, &o));
            let b_mods = b.clone();
            let mods = b
                .spawn_blocking(move || b_mods.game_mods_summary(&mods_id))
                .await
                .unwrap_or_default();
            let offer = b.first_launch_offer(&prep_id).await;
            let needs_prepare = offer.should_prompt;
            let matched_bundled = offer
                .matched_bundled
                .into_iter()
                .map(|r| r.rel_path)
                .collect();
            let hltb_main_hours = b.hltb_times().hours.get(&key).copied();
            Ok(page::PageExtras {
                compat,
                achievements,
                hltb_main_hours,
                overrides_count,
                mods,
                needs_prepare,
                matched_bundled,
            })
        });
        cx.spawn(async move |this, cx| {
            if let Ok(extras) = read_task.await {
                let _ = this.update(cx, |this, cx| {
                    let prev_row = this.page.as_ref().and_then(|page| {
                        (page.id == id && page.ix > 0).then(|| {
                            this.page_game(cx)
                                .and_then(|g| this.current_page_rows(&g, cx).get(page.ix).copied())
                        })?
                    });
                    if let Some(page) = &mut this.page
                        && page.id == id
                    {
                        page.extras = extras;
                        let new_ix = prev_row.and_then(|prev| {
                            let game = this.page_game(cx)?;
                            this.current_page_rows(&game, cx)
                                .iter()
                                .position(|r| *r == prev)
                        });
                        if let Some(ix) = new_ix
                            && let Some(page) = &mut this.page
                        {
                            page.ix = ix;
                        }
                        cx.notify();
                    }
                });
            }
        })
    }
}

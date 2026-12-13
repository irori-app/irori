//! Game launch pipeline, session teardown, and launch logging helpers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use irori_core::log_cap;
use irori_core::process::{self, CancellationToken};
use irori_core::{
    Event, GameId, GameInfo, InstallPlatform, LaunchOption, LaunchRequest, Paths, SaveConflict,
    SaveDownloadFailed, StatusKind, SyncDirection, util,
};
use irori_runtime::Target;
use serde_json::Value;

use crate::Backend;
use crate::inhibit::Inhibitor;

use super::log::{append_log, run_script, write_log_header};
use super::sandbox_spawn::{
    LaunchedChild, SpawnedGame, cleanup_firewall, preflight_windows_sandbox, spawn_game,
};
use super::{
    LAUNCH_CANCEL_GRACE, LaunchParams, RunningGame, SessionEnd, check_launch, failed_start,
    launch_sandbox, launch_steam_runtime, launch_step, propagate_env_remove,
};

impl Backend {
    /// Launch a game and track it until it exits.
    pub async fn launch(
        &self,
        id: &GameId,
        option: Option<LaunchOption>,
        extra_args: Vec<String>,
    ) -> Result<()> {
        Box::pin(self.launch_with(
            id,
            LaunchParams {
                option,
                extra_args,
                ..Default::default()
            },
        ))
        .await
    }

    /// Launch with one-off choices (skip the store's version check, verbose
    /// logs for this session).
    pub async fn launch_with(&self, id: &GameId, params: LaunchParams) -> Result<()> {
        Box::pin(self.launch_with_inner(id, params)).await
    }

    async fn launch_with_inner(&self, id: &GameId, params: LaunchParams) -> Result<()> {
        let LaunchParams {
            option,
            extra_args,
            skip_version_check,
            verbose,
            stream,
            steam,
            skip_save_download,
            sandbox: sandbox_override,
        } = params;
        if id.runner.is_read_only() {
            bail!(
                "{} is a read-only library source; its games cannot be launched from Irori.",
                id.runner.store_name()
            );
        }
        if self.is_running(id) {
            bail!("already running");
        }
        // "Start when ready": if first-launch preparation is already running
        // for this game, wait for it to finish rather than refusing the click.
        if let Some(notify) = self.preparing_waiter(id) {
            self.statuses.context(id, "Starting once setup finishes");
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self
                .preparing_waiter(id)
                .is_some_and(|cur| Arc::ptr_eq(&cur, &notify))
            {
                notified.await;
            }
            if self.is_running(id) {
                bail!("already running");
            }
        }
        if self.statuses.is_busy(id) {
            bail!("another operation is in progress");
        }
        let game = self.installed_game(id)?;
        let store = self
            .store(id.runner)
            .with_context(|| format!("{} is not available", id.runner))?;
        // Cancelling fires `cancel`: the steps below pass it on to what they
        // start, and none starts once it fired.
        let (guard, cancel) = self.statuses.launch_guard(id);

        if game.browser_url.is_none()
            && !launch_step(&cancel, async {
                Ok(store.is_available(&id.app_name).await)
            })
            .await?
        {
            return Err(irori_core::GameFilesMissing {
                title: game.title.clone(),
                path: game.install_path(),
            }
            .into());
        }

        let app = self.settings.app();
        if let Some(o) = &option {
            self.settings.set_game_value(
                id,
                "lastUsedLaunchOption",
                Some(serde_json::to_value(o).unwrap_or(Value::Null)),
            );
        }
        let mut settings = self.settings.game(id);
        settings.sandbox = launch_sandbox(
            id.runner,
            Self::target_platform(&game),
            self.settings.overrides(id).is_overridden("iroriSandbox"),
            settings.sandbox,
            app.store_sandbox.get(id.runner.id()).copied(),
            app.game.sandbox,
            sandbox_override,
        );
        settings.steam_runtime = launch_steam_runtime(
            id.runner,
            self.settings.overrides(id).is_overridden("steamRuntime"),
            settings.steam_runtime.take(),
        );
        if verbose {
            settings.verbose_logs = true;
        }
        if let Some(client) = &stream {
            client.apply(&mut settings, app.sunshine.match_client);
        }
        // After the stream, which may turn gamescope on.
        if let Some(steam) = &steam
            && let Err(skipped) = steam.apply(id.runner, &mut settings)
            && skipped != crate::steam_overlay::Skipped::Off
        {
            tracing::info!("{id} starts without Steam's overlay: {skipped:?}");
        }
        let ctx = self.op_context(id, cancel.clone());
        let target = Target {
            id,
            game: &game,
            platform: Self::target_platform(&game),
        };

        if settings.auto_sync_saves
            && store.supports_cloud_saves()
            && game.cloud_save_enabled
            && !skip_save_download
            && self.is_online()
        {
            ctx.step.as_ref()("Syncing saves");
            match launch_step(&cancel, async { Ok(self.save_locations(id).await) }).await? {
                // A save folder Irori can't work out is the game's setup,
                // not the cloud's; the game page's cloud saves say so.
                Err(e) => tracing::warn!("pre-launch save sync of {id}: {e:#}"),
                Ok(saves) => {
                    self.snapshot_saves(id, &saves, SyncDirection::Download)
                        .await;
                    let synced = launch_step(&cancel, async {
                        Ok(self
                            .sync_saves_limited(
                                id,
                                &store,
                                SyncDirection::Download,
                                &saves,
                                &cancel,
                            )
                            .await)
                    })
                    .await?;
                    if let Err(e) = synced {
                        // Playing on would build on saves the next upload
                        // overwrites, or that overwrite the cloud's; the
                        // caller asks the user.
                        if SaveConflict::of(&e).is_some() {
                            return Err(e);
                        }
                        tracing::warn!("pre-launch save sync of {id}: {e:#}");
                        return Err(SaveDownloadFailed {
                            reason: format!("{e:#}"),
                        }
                        .into());
                    }
                }
            }
        }

        ctx.step.as_ref()("Preparing");
        if cfg!(target_os = "linux")
            && settings.vkbasalt.is_active()
            && let Err(e) = self
                .sync_vkbasalt_config(Some(id), settings.vkbasalt.clone())
                .await
        {
            tracing::warn!("Could not write vkBasalt.conf for {}: {e:#}", id.key());
        }
        // Another launcher starts its games with its own settings; Irori's
        // Wine, wrappers and variables would only apply to the opener.
        // Aurelia launches Steam games directly without Wine/umu setup here, so
        // prepare Linux HUD, Gamescope, FPS limit, and GameMode wrappers only.
        let aurelia_direct = id.runner == irori_core::Runner::Steam
            && store.manages_installs()
            && app.steam_aurelia_launch;
        let mut environment = if id.runner.manages_installs() {
            Box::pin(launch_step(
                &cancel,
                irori_runtime::prepare_launch(&app, &settings, target, &ctx),
            ))
            .await?
        } else if aurelia_direct {
            let native_target = irori_runtime::Target {
                platform: irori_core::HostPlatform::current().native(),
                ..target
            };
            Box::pin(launch_step(
                &cancel,
                irori_runtime::prepare_launch(&app, &settings, native_target, &ctx),
            ))
            .await?
        } else {
            Default::default()
        };
        // A store's update may have deleted ReShade from the game folder.
        self.restore_graphics_mods(id).await;
        // Wine loads its own DLL unless told to prefer the game folder's.
        if environment.wine.is_some() {
            self.reshade_launch_env(id, &mut environment.env).await;
            self.mods_launch_env(id, &game, &mut environment.env).await;
            self.optiscaler_launch_env(id, &mut environment.env).await;
        }
        if id.runner.manages_installs()
            && let Some(sdl_cfg) = app
                .controller
                .sdl_gamecontrollerconfig_for_override(Some(settings.controller_profile.as_str()))
        {
            irori_core::controller_prefs::merge_sdl_gamecontrollerconfig(
                &mut environment.env,
                &sdl_cfg,
            );
        }
        check_launch(&cancel)?;
        // prepare_launch refuses rather than leaving the sandbox out, so a
        // game set to run sandboxed that got this far is in one.
        let sandbox = (settings.sandbox.is_enabled()
            && irori_runtime::sandbox::applies_to(id.runner)
            && target.platform != InstallPlatform::Browser)
            .then_some(settings.sandbox);
        preflight_windows_sandbox(self, sandbox).await?;

        // "Turn off logs" sends everything to /dev/null; stores and scripts
        // still get a path to write to.
        let log_file = if app.disable_logs {
            PathBuf::from(irori_core::platform::null_device())
        } else {
            Paths::get().game_log_file(id)
        };
        write_log_header(&log_file, &game, &settings, sandbox)?;

        // A script run alongside stops with the session, or as soon as this
        // launch fails (dropped below without `end`).
        let mut alongside = None;
        if !settings.before_launch_script_path.is_empty() {
            ctx.step.as_ref()("Running script");
            if settings.before_launch_script_alongside {
                alongside = Some(crate::programs::Programs::start(
                    crate::programs::script_alongside(&settings.before_launch_script_path, &game),
                    &log_file,
                ));
            } else {
                launch_step(
                    &cancel,
                    run_script(
                        &settings.before_launch_script_path,
                        &game,
                        &log_file,
                        Some(&cancel),
                    ),
                )
                .await?;
            }
        }

        // Programs alongside run with the Wine layer the store gets.
        let request_env = environment.clone();
        let mut programs = self
            .plan_programs(id, &game, &settings, &request_env)
            .map(|plan| crate::programs::Programs::prepare(plan, &log_file));
        // Under umu, a game whose programs join its container offers it.
        if crate::programs::shares_container(
            &settings.launch_programs,
            &environment,
            irori_core::HostPlatform::current(),
        ) {
            environment
                .env
                .entry(crate::programs::UMU_NSENTER.into())
                .or_insert_with(|| "1".into());
        }
        let request = LaunchRequest {
            option,
            extra_args,
            offline: settings.offline_mode || !self.is_online(),
            skip_version_check,
            log_file: log_file.clone(),
            environment,
            settings: settings.clone(),
        };
        check_launch(&cancel)?;
        // What the store set up for this session (GOG's Galaxy service, an
        // Xbox launch view) ends with `after_exit`, also when the launch is
        // cancelled once the store began.
        // Mods go in before the store builds the launch: a program a mod
        // brings (a script extender's loader as the game's program) must be
        // there when the store checks it.
        let mods = self.apply_mods(id, &game, &log_file).await?;
        let mut plan = match crate::downloads::stop_within(
            store.launch(&id.app_name, &request, ctx),
            &cancel,
            LAUNCH_CANCEL_GRACE,
        )
        .await
        {
            Some(Ok(plan)) if !cancel.is_cancelled() => plan,
            Some(Err(e)) if !cancel.is_cancelled() => {
                if mods {
                    self.restore_mods(id, &game.title).await;
                }
                return Err(e);
            }
            _ => {
                return Err(self
                    .abandon_launch(id, &store, &game.title, &log_file, mods)
                    .await);
            }
        };
        // An Intel Mac build started from Irori's arm64 process would hang:
        // it goes through Rosetta, which the UI offers to install if needed.
        if target.platform == InstallPlatform::Mac && plan.watch.is_none() {
            let folder = game.install_path();
            let command = std::mem::replace(&mut plan.command, process::CommandSpec::new(""));
            match irori_runtime::rosetta::for_launch(command, folder, settings.rosetta, &game.title)
                .await
            {
                Ok(command) => plan.command = command,
                Err(e) => {
                    if mods {
                        self.restore_mods(id, &game.title).await;
                    }
                    if let Err(e) = store.after_exit(&id.app_name, 0).await {
                        tracing::warn!("after a refused launch of {id}: {e:#}");
                    }
                    return Err(e);
                }
            }
        }
        propagate_env_remove(&mut plan.command, &request.environment.env_remove);
        append_log(&log_file, &format!("Launch command: {}\n\n", plan.command));
        // Windows' own graphics preference, for a program Irori starts.
        if id.runner.manages_installs()
            && plan.watch.is_none()
            && target.platform != InstallPlatform::Browser
            && let Some(note) = self
                .apply_gpu_preference(
                    id,
                    game.install
                        .as_ref()
                        .map_or("", |i| i.install_path.as_str()),
                    &settings,
                    &plan.command,
                )
                .await
        {
            append_log(&log_file, &note);
        }
        // A graphics card hidden from the game (Windows): enabled again when
        // the session ends, or as soon as this launch fails or is cancelled,
        // since every early return drops it.
        let mut hidden_gpu = None;
        if !settings.hide_gpu.trim().is_empty()
            && plan.watch.is_none()
            && target.platform != InstallPlatform::Browser
            && let Some(hidden) = self.hide_gpu_for_launch(id, &settings.hide_gpu).await
        {
            if let Some(note) = &hidden.note {
                append_log(&log_file, note);
            }
            hidden_gpu = hidden.held;
        }

        // Programs started before the game; the game waits for each. A
        // launch that fails from here drops them, which stops them.
        if let Some(programs) = &mut programs {
            programs.start_before(&cancel).await;
        }
        // The game writes its own output; past the cap, cut the log back to
        // the details above (Wine warnings in a loop can add 100 MiB/s).
        let header = std::fs::metadata(&log_file).map(|m| m.len()).unwrap_or(0);
        // The last moment a cancel counts: from here on the game runs, and
        // stopping it is Stop.
        if cancel.is_cancelled() {
            return Err(self
                .abandon_launch(id, &store, &game.title, &log_file, mods)
                .await);
        }
        let SpawnedGame {
            pid,
            mut child,
            sandbox_job,
            firewall: windows_sandbox_firewall,
        } = match spawn_game(
            self,
            id,
            &game,
            sandbox,
            plan.watch.is_some(),
            &plan.command,
            &log_file,
            app.disable_logs,
        )
        .await
        {
            Ok(started) => started,
            Err(e) => {
                if mods {
                    self.restore_mods(id, &game.title).await;
                }
                if let Err(ae) = store.after_exit(&id.app_name, 0).await {
                    tracing::warn!("after a failed launch of {id}: {ae:#}");
                }
                return Err(e);
            }
        };
        let bound = (!app.disable_logs).then(|| {
            self.spawn(log_cap::bound_log(
                log_file.clone(),
                header,
                log_cap::GAME_LOG_CAP,
            ))
        });
        if let Some(programs) = &mut programs {
            programs.start_with_game();
        }
        let awake = self.spawn(Inhibitor::acquire_owned(format!("Playing {}", game.title)));
        // A game another program owns is followed through it below. A browser
        // opened through `xdg-open` may start the user's whole browser, which
        // is no game's to keep.
        let handoff = (plan.watch.is_none()
            && id.runner != irori_core::Runner::Launchers
            && target.platform != InstallPlatform::Browser)
            .then(|| crate::follow::Handoff::new(pid));
        let started = Instant::now();
        let started_at = util::now_rfc3339();
        // Open until everything after the session is done, below.
        let open = crate::power::OpenSession::new(self);
        self.running.lock().insert(
            id.clone(),
            RunningGame {
                pid,
                started,
                stopping: false,
                watch: plan.watch.clone(),
                sandbox,
                sandbox_job,
                handoff: handoff.clone(),
                wine_prefix: None,
                background: Default::default(),
            },
        );
        // For client-owned launches (such as Steam starting silently), keep
        // `Launching` until the game's watch observes an actual game process.
        let defer_playing = plan.watch.is_some() && matches!(child, LaunchedChild::Regular(_));
        let launch_guard = if defer_playing {
            Some(guard)
        } else {
            guard.hand_off();
            None
        };
        // Kept on disk, so an Irori that closes or crashes before the game
        // ends follows it again when it starts. A game another program owns
        // is that program's to follow, and a browser is no game's.
        if plan.watch.is_none() && target.platform != InstallPlatform::Browser {
            let process_start = self
                .spawn_blocking(move || crate::running::process_start(pid))
                .await
                .ok()
                .flatten();
            let folder = (id.runner == irori_core::Runner::Launchers)
                .then(|| game.install.as_ref().map(|i| i.install_path.clone()))
                .flatten()
                .filter(|p| !p.is_empty());
            crate::running::remember(crate::running::Record {
                game: id.key(),
                pid,
                started_at: started_at.clone(),
                process_start,
                folder,
                mods,
            });
        }
        // Recording starts before the status says "playing", so whatever
        // follows that status sees the replay buffer.
        // The game's own program names its sound for "game" audio.
        let sound_app = game
            .install
            .as_ref()
            .and_then(|i| crate::gpu_preference::game_program(&plan.command, &i.install_path))
            .and_then(|p| {
                p.rsplit(['/', '\\'])
                    .next()
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned)
            });
        self.start_replay(id, &game.title, &settings.replay, sound_app);
        let backups = (settings.ludusavi_interval > 0).then(|| {
            let stop = CancellationToken::new();
            let (b, id, title) = (self.clone(), id.clone(), game.title.clone());
            let every = crate::ludusavi::backup_interval(settings.ludusavi_interval);
            let until = stop.clone();
            let task =
                self.spawn(async move { b.back_up_while_playing(id, title, every, until).await });
            (stop, task)
        });
        // New achievements are announced as they unlock, not only after.
        let live_achievements = app.achievement_notices.then(|| {
            let stop = CancellationToken::new();
            let (b, id, title) = (self.clone(), id.clone(), game.title.clone());
            let until = stop.clone();
            self.spawn(async move { b.watch_achievements_while_playing(id, title, until).await });
            stop
        });
        // A hidden game behind the PIN isn't announced to friends either.
        let discord = app
            .discord_application()
            .filter(|_| settings.discord_presence && !self.concealed(id));
        let max_recent_games = app.max_recent_games as usize;
        let discord_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if !defer_playing {
            self.statuses.set(id, StatusKind::Playing);
            self.userdata.record_launch(id, max_recent_games);
            if let Some(application) = discord.clone() {
                let presence = self.presence.clone();
                let started_ms = (util::unix_now() as i64).saturating_mul(1000);
                let shown = crate::discord::Shown::new(application, id, &game, started_ms);
                let id = id.clone();
                discord_active.store(true, std::sync::atomic::Ordering::Relaxed);
                self.spawn(async move { presence.playing(id, shown) });
            }
        }

        // A third-party launcher's games are followed by their own processes;
        // a store whose client starts the game says how to follow it.
        let (probe, started_probe, wait): (
            Option<crate::follow::Probe>,
            Option<crate::follow::Probe>,
            Option<crate::follow::WaitFn>,
        ) = match &plan.watch {
            Some(watch) => {
                let w1 = watch.clone();
                let w2 = watch.clone();
                let w3 = watch.clone();
                (
                    Some(Arc::new(move || w1.running())),
                    Some(Arc::new(move || w2.started())),
                    Some(Arc::new(move |timeout| w3.wait_for_exit(timeout))),
                )
            }
            None => match (id.runner == irori_core::Runner::Launchers)
                .then(|| game.install.as_ref().map(|i| i.install_path.clone()))
                .flatten()
                .filter(|p| !p.is_empty())
            {
                Some(folder) => {
                    let (probe, wait) = crate::follow::folder_watch(folder);
                    (Some(probe), None, wait)
                }
                None => (None, None, None),
            },
        };
        let b = self.clone();
        let id = id.clone();
        self.spawn(async move {
            let _open = open;
            let started_timing = Arc::new(parking_lot::Mutex::new((started, started_at)));
            let mut launch_guard = launch_guard;
            let (status, record_session) = match (probe, &mut child) {
                (Some(probe), LaunchedChild::Regular(c)) => {
                    let on_started: Option<Box<dyn FnOnce() + Send>> = defer_playing.then(|| {
                        let b_start = b.clone();
                        let id_start = id.clone();
                        let game_start = game.clone();
                        let discord_start = discord.clone();
                        let discord_active_start = discord_active.clone();
                        let timing_start = started_timing.clone();
                        let mut guard_slot = launch_guard.take();
                        Box::new(move || {
                            let now = Instant::now();
                            let now_rfc3339 = util::now_rfc3339();
                            *timing_start.lock() = (now, now_rfc3339);
                            if let Some(running) = b_start.running.lock().get_mut(&id_start) {
                                running.started = now;
                            }
                            b_start.statuses.set(&id_start, StatusKind::Playing);
                            if let Some(guard) = guard_slot.take() {
                                guard.hand_off();
                            }
                            b_start.userdata.record_launch(&id_start, max_recent_games);
                            if let Some(application) = discord_start {
                                let presence = b_start.presence.clone();
                                let started_ms = (util::unix_now() as i64).saturating_mul(1000);
                                let shown = crate::discord::Shown::new(
                                    application,
                                    &id_start,
                                    &game_start,
                                    started_ms,
                                );
                                let presence_id = id_start.clone();
                                discord_active_start
                                    .store(true, std::sync::atomic::Ordering::Relaxed);
                                b_start.spawn(async move { presence.playing(presence_id, shown) });
                            }
                        }) as Box<dyn FnOnce() + Send>
                    });
                    let outcome = crate::follow::follow_with_start(
                        c,
                        probe,
                        started_probe,
                        wait,
                        defer_playing.then_some(cancel),
                        on_started,
                    )
                    .await;
                    (outcome.exit, !defer_playing || outcome.started)
                }
                _ => {
                    let status = child.wait().await;
                    // A launcher that handed over: the game it started is
                    // the session.
                    if let Some(handoff) = handoff {
                        let h = handoff.clone();
                        let left = irori_core::task::spawn_blocking(move || h.running())
                            .await
                            .unwrap_or(false);
                        if left {
                            append_log(
                                &log_file,
                                "\nThe started program exited and left the game running; following it.\n",
                            );
                            crate::follow::wait_while_with(handoff.probe(), handoff.wait_fn())
                                .await;
                        }
                    }
                    (status, true)
                }
            };
            drop(launch_guard);
            cleanup_firewall(windows_sandbox_firewall, &log_file).await;
            if let Some(hidden) = hidden_gpu {
                let ended = irori_core::task::spawn_blocking(move || hidden.end()).await;
                if let Ok(Err(e)) = ended {
                    tracing::warn!("hidden graphics card: {e:#}");
                    append_log(&log_file, &format!("\n{e:#}; Irori tries again at its next start.\n"));
                }
            }
            if let Some(bound) = bound {
                bound.abort();
                let _ = log_cap::cut_back(&log_file, header, log_cap::GAME_LOG_CAP);
            }
            if let Ok(Some(awake)) = awake.await {
                awake.release().await;
            }
            if discord_active.load(std::sync::atomic::Ordering::Relaxed) {
                b.presence.ended(&id);
            }
            let install_path = game
                .install_path()
                .map(|p| p.to_string_lossy().into_owned());
            // A sandbox ends with everything in it, its wineserver too.
            match crate::programs::prefix_wait(
                plan.track_wineserver && sandbox.is_none(),
                Self::target_platform(&game).needs_wine(),
                programs.as_ref().is_some_and(|p| p.running_in_prefix()),
                install_path.as_deref(),
            ) {
                crate::programs::PrefixWait::None => {}
                crate::programs::PrefixWait::Wineserver => {
                    let _ = irori_runtime::wait_prefix(&settings).await;
                }
                crate::programs::PrefixWait::Folder(folder) => {
                    let (probe, wait) = crate::follow::folder_watch(folder);
                    crate::follow::wait_while_with(probe, wait).await;
                }
            }
            if let Some(programs) = programs {
                programs.end().await;
            }
            if let Some(script) = alongside {
                script.end().await;
            }
            b.stop_replay(&id).await;
            if let Some(stop) = live_achievements {
                stop.cancel();
            }
            // A backup under way finishes before the saves sync below.
            if let Some((stop, task)) = backups {
                stop.cancel();
                let _ = task.await;
            }
            let (started, started_at) = started_timing.lock().clone();
            b.finish_session(SessionEnd {
                id,
                game: Some(game),
                settings,
                started,
                started_at,
                exit: Some(status),
                mods,
                record_session,
                log_file,
            })
            .await;
        });
        Ok(())
    }

    /// Everything after a session ended: record it and its playtime, the
    /// store's after-exit hook, the after-launch script, the saves' upload
    /// and backup, taking the mods out, then [`Event::GameExited`].
    pub(crate) async fn finish_session(&self, end: SessionEnd) {
        let SessionEnd {
            id,
            game,
            settings,
            started,
            started_at,
            exit,
            mods,
            record_session,
            log_file,
        } = end;
        crate::running::forget(&id);
        // MangoHud's file for the session; the next launch writes another.
        irori_runtime::mangohud::remove_session(&id);
        let removed = self.running.lock().remove(&id);
        let seconds = if record_session {
            removed
                .as_ref()
                .map(|r| r.active_elapsed().as_secs())
                .unwrap_or_else(|| started.elapsed().as_secs())
        } else {
            0
        };
        let stopped = removed.is_some_and(|r| r.stopping);
        // A session followed again after a restart has no exit status to
        // judge, and has run for longer than a failed start anyway.
        let status = exit.flatten();
        let crashed = record_session && exit.is_some() && failed_start(status, seconds, stopped);
        let exit_code = status.and_then(|s| s.code());
        if crashed {
            self.last_prepare_reports.lock().remove(&id);
        }
        self.troubleshoot
            .record_exit(&id, exit_code.filter(|_| crashed));
        self.statuses.clear(&id);
        if record_session {
            // Sync sees both or neither.
            let _playtime = self.sync.playtime_guard();
            let session = crate::sessions::Session {
                game: id.key(),
                started: started_at,
                seconds,
                crashed,
                exit_code: exit_code.filter(|_| crashed),
            };
            if let Err(e) = crate::sessions::append(&session) {
                tracing::warn!("recording the session of {id}: {e:#}");
            }
            // After the history, so screens redrawn for the new playtime
            // also count the new session.
            self.userdata.record_session(&id, seconds);
        }
        if let Some(store) = self.store(id.runner)
            && let Err(e) = store.after_exit(&id.app_name, seconds).await
        {
            tracing::warn!("after-exit hook of {id}: {e:#}");
        }
        let title = game
            .as_ref()
            .map_or_else(|| id.app_name.to_string(), |g| g.title.clone());
        if let Some(game) = &game {
            if !settings.after_launch_script_path.is_empty() {
                let _ = run_script(&settings.after_launch_script_path, game, &log_file, None).await;
            }
            if settings.auto_sync_saves && self.is_online() {
                self.upload_after_session(&id, game).await;
            }
        }
        // After the cloud upload, so Ludusavi copies the saves the
        // cloud now holds too.
        if settings.ludusavi_auto_backup {
            self.back_up_after_session(&id, &title).await;
        }
        // After the saves synced, which may live among the mods' files.
        if mods {
            self.restore_mods(&id, &title).await;
        }
        if self.is_online() {
            let (b, id, title) = (self.clone(), id.clone(), title.clone());
            irori_core::task::spawn(async move { b.after_session_achievements(&id, &title).await });
        }
        self.bus.emit(Event::GameExited {
            id,
            seconds,
            crashed,
            exit_code,
        });
    }

    /// Plan the game's programs alongside, if it has any. Steam games reach
    /// Steam's Proton prefix through `protontricks-launch`.
    fn plan_programs(
        &self,
        id: &GameId,
        game: &GameInfo,
        settings: &irori_core::GameSettings,
        environment: &irori_core::LaunchEnvironment,
    ) -> Option<crate::programs::Plan> {
        let programs = &settings.launch_programs;
        if !programs.iter().any(|p| p.enabled) {
            return None;
        }
        let steam_launch = (cfg!(target_os = "linux")
            && id.runner == irori_core::Runner::Steam
            && programs.iter().any(|p| p.enabled && p.in_prefix))
        .then(|| {
            let install = game.install_path()?;
            let prefix = irori_runtime::protontricks::prefix_of(&install, &id.app_name)?;
            if !prefix.is_dir() {
                return None;
            }
            let mut argv = irori_runtime::protontricks::launch_command()?;
            argv.extend(["--appid".to_string(), id.app_name.to_string()]);
            Some(argv)
        })
        .flatten();
        let plan = crate::programs::plan(&crate::programs::PlanInput {
            programs,
            environment,
            host: irori_core::HostPlatform::current(),
            identity: crate::programs::identity_env(game),
            steam_launch,
        });
        Some(plan)
    }
}

//! Game launch pipeline, session teardown, and launch logging helpers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use irori_core::log_cap;
use irori_core::process::{self, CancellationToken};
use irori_core::{
    Event, GameId, InstallPlatform, LaunchOption, LaunchRequest, Paths, SaveConflict,
    SaveDownloadFailed, SyncDirection, util,
};
use irori_runtime::Target;
use serde_json::Value;

use crate::Backend;
use crate::inhibit::Inhibitor;

use super::log::{append_log, run_script, write_log_header};
use super::sandbox_spawn::{SpawnedGame, cleanup_firewall, preflight_windows_sandbox, spawn_game};
use super::{
    LAUNCH_CANCEL_GRACE, LaunchParams, RunningGame, SessionEnd, check_launch, failed_start,
    launch_steam_runtime, launch_step, propagate_env_remove, restore_controllers,
    start_virtual_xbox_pad,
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
        if self.store_capabilities(&id.runner).read_only {
            bail!(
                "{} is a read-only library source; its games cannot be launched from Irori.",
                self.store_display_name(&id.runner)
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
            .store(&id.runner)
            .with_context(|| format!("{} is not available", id.runner))?;
        let store_caps = store.descriptor().capabilities;
        let irori_managed = store_caps.manages_installs && !store_caps.has_client;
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
        settings.sandbox =
            self.effective_launch_sandbox(id, &game, &settings, &app, sandbox_override);
        settings.steam_runtime = launch_steam_runtime(
            &id.runner,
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
            && let Err(skipped) = steam.apply(&id.runner, &mut settings)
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

        let offline = settings.offline_mode || !self.is_online();
        let delegated_launch = launch_step(&cancel, async {
            Ok(store
                .delegates_launch(&id.app_name, &settings, offline)
                .await)
        })
        .await?;

        if settings.auto_sync_saves
            && !delegated_launch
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
            && store_caps.manages_installs
            && app.steam_aurelia_launch;
        let mut environment = if irori_managed {
            let fut = irori_runtime::prepare_launch(&app, &settings, target, &ctx);
            Box::pin(launch_step(&cancel, fut)).await?
        } else if aurelia_direct {
            let native_target = irori_runtime::Target {
                platform: irori_core::HostPlatform::current().native(),
                ..target
            };
            let fut = irori_runtime::prepare_launch(&app, &settings, native_target, &ctx);
            Box::pin(launch_step(&cancel, fut)).await?
        } else {
            Default::default()
        };
        // A store's update may have deleted ReShade from the game folder.
        self.run_before_prepare_hooks(id).await;
        // Wine loads its own DLL unless told to prefer the game folder's.
        if environment.wine.is_some() {
            self.run_apply_wine_env_hooks(id, &game, &mut environment.env)
                .await;
        }
        if irori_managed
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
            && irori_runtime::sandbox::applies_to(&id.runner)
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
        let mut programs = self
            .plan_programs(id, &game, &settings, &environment)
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
        let running_wine_prefix = running_wine_prefix_from(&environment, &settings);
        let request = LaunchRequest {
            option,
            extra_args,
            offline,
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
        let mods = self
            .run_deploy_before_launch_hooks(id, &game, &log_file)
            .await?;
        let mut plan = match crate::downloads::stop_within(
            store.launch(&id.app_name, &request, ctx),
            &cancel,
            LAUNCH_CANCEL_GRACE,
        )
        .await
        {
            Some(Ok(plan)) if !cancel.is_cancelled() => plan,
            Some(Err(e)) if !cancel.is_cancelled() => {
                append_log(&log_file, &format!("Launch failed: {e:#}\n"));
                if mods {
                    self.run_restore_after_launch_hooks(id, &game.title).await;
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
                        self.run_restore_after_launch_hooks(id, &game.title).await;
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
        if irori_managed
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
        // Start RTSS (Windows) and optional Linux `/dev/uinput` virtual Xbox 360 pad
        // before spawning so Direct3D/Vulkan/input enumeration see them at startup.
        self.run_before_spawn_hooks(id, &game.title, &app, &settings, sandbox.is_some())
            .await;
        let virtual_xbox_pad = start_virtual_xbox_pad(self.isolated, &app.controller, &settings);
        let SpawnedGame {
            pid,
            mut child,
            sandbox_job,
            firewall: windows_sandbox_firewall,
            elevated,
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
                self.run_spawn_failed_hooks(id).await;
                if mods {
                    self.run_restore_after_launch_hooks(id, &game.title).await;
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
        let handoff = (pid != 0
            && plan.watch.is_none()
            && id.runner != irori_core::Runner::Launchers
            && target.platform != InstallPlatform::Browser)
            .then(|| crate::follow::Handoff::new(pid));
        let started = Instant::now();
        let started_at = util::now_rfc3339();
        let open = crate::power::OpenSession::new(self);
        let sc_controller = crate::sc_controller::ScControllerSession::apply_for(
            self.isolated,
            settings.sc_controller_profile.as_deref(),
        )
        .await;
        self.running.lock().insert(
            id.clone(),
            RunningGame {
                pid,
                started,
                stopping: false,
                watch: plan.watch.clone(),
                sandbox,
                sandbox_job,
                elevated,
                handoff: handoff.clone(),
                wine_prefix: running_wine_prefix,
                background: Default::default(),
                auto_play_revert: None,
            },
        );
        self.run_session_pid_hooks(id, pid);
        // For client-owned launches (such as Steam starting silently), keep
        // `Launching` until the game's watch observes an actual game process.
        let defer_playing = plan.watch.is_some() && child.is_watchable();
        let launch_guard = if defer_playing {
            Some(guard)
        } else {
            guard.hand_off();
            None
        };
        // Kept on disk, so an Irori that closes or crashes before the game
        // ends follows it again when it starts. A game another program owns
        // is that program's to follow, and a browser is no game's.
        if pid != 0 && plan.watch.is_none() && target.platform != InstallPlatform::Browser {
            let folder = (id.runner == irori_core::Runner::Launchers)
                .then(|| game.install.as_ref().map(|i| i.install_path.clone()))
                .flatten()
                .filter(|p| !p.is_empty());
            self.remember_running_game(id, pid, &started_at, folder, mods, elevated)
                .await;
        }
        // Recording starts before the status says "playing", so whatever
        // follows that status sees the replay buffer.
        // The game's own program names its sound for "game" audio.
        let sound_app = crate::gpu_preference::sound_app_name(&game, &plan.command);
        let session_handles = self.run_session_started_hooks(id, &game, &settings, pid, sound_app);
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
        let discord_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let started_timing = Arc::new(parking_lot::Mutex::new((started, started_at)));
        let play_start = super::watch_start::DeferredPlayStart {
            backend: self.clone(),
            id: id.clone(),
            game: game.clone(),
            discord,
            discord_active: discord_active.clone(),
            started_timing: started_timing.clone(),
            max_recent_games: app.max_recent_games as usize,
            guard: launch_guard,
        };
        let deferred_start = if defer_playing {
            Some(play_start)
        } else {
            play_start.activate(false);
            None
        };

        // A third-party launcher's games are followed by their own processes;
        // a store whose client starts the game says how to follow it.
        let (probe, started_probe, wait) =
            super::watch_start::session_watch_probes(plan.watch.as_ref(), id, &game);
        let b = self.clone();
        let id = id.clone();
        self.spawn(async move {
            let _open = open;
            let (status, record_session) =
                super::watch_start::wait_for_session(super::watch_start::SessionFollow {
                    child: &mut child,
                    probe,
                    started_probe,
                    wait,
                    handoff,
                    defer_playing,
                    cancel,
                    deferred_start,
                    log_file: &log_file,
                })
                .await;
            cleanup_firewall(windows_sandbox_firewall, &log_file).await;
            if let Some(hidden) = hidden_gpu {
                let ended = irori_core::task::spawn_blocking(move || hidden.end()).await;
                if let Ok(Err(e)) = ended {
                    tracing::warn!("hidden graphics card: {e:#}");
                    append_log(
                        &log_file,
                        &format!("\n{e:#}; Irori tries again at its next start.\n"),
                    );
                }
            }
            if let Some(bound) = bound {
                bound.abort();
                let _ = log_cap::cut_back(&log_file, header, log_cap::GAME_LOG_CAP);
            }
            if let Ok(Some(awake)) = awake.await {
                awake.release().await;
            }
            restore_controllers(sc_controller, virtual_xbox_pad).await;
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
            if let Some(stop) = live_achievements {
                stop.cancel();
            }
            // Stop per-session satellite guards (replay buffer, periodic Ludusavi
            // backup) before finishing the session and syncing saves.
            for handle in session_handles {
                handle.stop().await;
            }
            let (started, started_at) = started_timing.lock().clone();
            b.finish_session(SessionEnd {
                id,
                game: Some(game),
                store: Some(store),
                settings,
                started,
                started_at,
                exit: Some(status),
                mods,
                record_session,
                delegated_launch,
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
            store,
            settings,
            started,
            started_at,
            exit,
            mods,
            record_session,
            delegated_launch,
            log_file,
        } = end;
        crate::running::forget(&id);
        // MangoHud's file for the session; the next launch writes another.
        irori_runtime::mangohud::remove_session(&id);
        self.run_session_ending_hooks(&id).await;
        let removed = self.running.lock().remove(&id);
        let seconds = if record_session {
            removed
                .as_ref()
                .map(|r| r.active_elapsed().as_secs())
                .unwrap_or_else(|| started.elapsed().as_secs())
        } else {
            0
        };
        let stopped = removed.as_ref().is_some_and(|r| r.stopping);
        let auto_play_revert = removed.and_then(|r| r.auto_play_revert);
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
            let _playtime = self.lock_playtime_guards();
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
        if (crashed || !record_session)
            && let Some(revert) = auto_play_revert
        {
            self.userdata.revert_auto_playing(&id, &revert);
        }
        let retained_store = store.or_else(|| self.store(&id.runner));
        if let Some(store) = &retained_store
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
            if settings.auto_sync_saves && !delegated_launch && self.is_online() {
                self.upload_after_session(&id, game, retained_store.as_ref())
                    .await;
            }
        }
        // After the cloud upload, so post-session save backups copy the saves
        // the cloud now holds too, before mods are restored out of the game folder.
        self.run_session_finished_hooks(&id, &title, &settings, mods)
            .await;
        // After the saves synced and backed up, which may live among the mods' files.
        if mods {
            self.run_restore_after_launch_hooks(&id, &title).await;
        }
        if self.is_online() {
            let (b, id) = (self.clone(), id.clone());
            irori_core::task::spawn(async move { b.after_session_achievements(&id, &title).await });
        }
        self.bus.emit(Event::GameExited {
            id,
            seconds,
            crashed,
            exit_code,
        });
    }

    async fn remember_running_game(
        &self,
        id: &GameId,
        pid: u32,
        started_at: &str,
        folder: Option<String>,
        mods: bool,
        elevated: bool,
    ) {
        let process_start = self
            .spawn_blocking(move || crate::running::process_start(pid))
            .await
            .ok()
            .flatten();
        crate::running::remember(crate::running::Record {
            game: id.key(),
            pid,
            started_at: started_at.to_owned(),
            process_start,
            folder,
            mods,
            elevated,
        });
    }
}

pub(crate) fn running_wine_prefix_from(
    environment: &irori_core::LaunchEnvironment,
    settings: &irori_core::GameSettings,
) -> Option<(irori_core::WineInstallation, PathBuf)> {
    environment.wine.as_ref().map(|w| {
        (
            irori_core::WineInstallation {
                bin: w.build_bin.to_string_lossy().into_owned(),
                name: settings.wine_version.name.clone(),
                kind: w.kind,
                lib: settings.wine_version.lib.clone(),
                lib32: settings.wine_version.lib32.clone(),
                wineserver: settings.wine_version.wineserver.clone(),
            },
            w.prefix.clone(),
        )
    })
}

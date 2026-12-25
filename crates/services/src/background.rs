//! Startup background workers, event-bus library rebuild coalescing, and
//! periodic connectivity/update tasks for [`Backend`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::StreamExt as _;
use irori_core::{Event, Runner};
use tokio::sync::broadcast;

use crate::{Backend, CONNECTIVITY_INTERVAL, gpu_hide, gpu_preference, launchers_rescan_due};

/// Restore `StatusKind::Queued` for persisted downloads that are waiting,
/// leaving any download `download_worker` already started untouched.
fn apply_restored_queued_statuses(
    active: &[crate::DownloadItem],
    statuses: &crate::StatusRegistry,
) {
    for item in active {
        if item.state != crate::DownloadState::Running {
            statuses.set(&item.id, irori_core::StatusKind::Queued);
        }
    }
}

fn maybe_refresh_launchbox(b: &Backend, ev: &Event) {
    if matches!(ev, Event::LibraryChanged(Runner::Emulation)) {
        b.refresh_launchbox_ready_async();
    }
}

impl Backend {
    pub(crate) fn restore_queued_statuses(&self) {
        let active = self.downloads().active;
        apply_restored_queued_statuses(&active, &self.statuses);
    }

    pub(crate) fn spawn_background_tasks(&self, interactive: bool) {
        // Only the app: follow running games first so satellites (e.g. mod recovery)
        // can observe adopted sessions without racing.
        if interactive {
            let b = self.clone();
            self.spawn(async move {
                b.adopt_sessions().await;
                b.sessions_adopted_tx.send_replace(true);
            });
            self.spawn_blocking(|| {
                let removed =
                    irori_core::json_store::sweep_stale_temps_for_paths(irori_core::Paths::get());
                if removed > 0 {
                    tracing::debug!(removed, "removed orphaned json_store temp files");
                }
            });
        } else {
            self.sessions_adopted_tx.send_replace(true);
        }

        // Subscribe before spawning store init so early startup events are never missed.
        let library_rx = self.subscribe();
        self.init_in_progress.store(true, Ordering::SeqCst);

        // Initialise stores from disk, then build the library.
        let b = self.clone();
        self.spawn(async move {
            struct InitGuard<'a>(&'a AtomicBool);
            impl Drop for InitGuard<'_> {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::SeqCst);
                }
            }
            let init_guard = InitGuard(&b.init_in_progress);
            // Read beside the stores: sorting and smart categories count
            // plays from the first library on.
            let plays = b.spawn_blocking(crate::sessions::load_stats);
            async fn init_store(s: irori_core::DynStore) -> Option<(Runner, String)> {
                let runner = s.runner();
                match s.init().await {
                    Ok(()) => None,
                    Err(e) => {
                        let msg = format!("{e:#}");
                        tracing::warn!("initialising {}: {msg}", runner.store_name());
                        Some((runner, msg))
                    }
                }
            }
            let futs: Vec<_> = b.stores.values().cloned().map(init_store).collect();
            let mut init_errors: Vec<(Runner, String)> = futures::stream::iter(futs)
                .buffer_unordered(4)
                .collect::<Vec<_>>()
                .await
                .into_iter()
                .flatten()
                .collect();
            irori_core::util::sort_by_key(&mut init_errors, |(runner, _)| *runner);
            if !init_errors.is_empty() {
                *b.store_init_errors.lock() = init_errors;
            }
            if let Err(e) = plays.await {
                tracing::warn!("loading session stats: {e}");
            }
            // Before anything that may wait on the network: the first screen
            // depends on this. Build the initial library, mark stores ready,
            // and emit a single `LibraryUpdated` broadcast.
            b.restore_queued_statuses();
            b.finish_startup_library();
            drop(init_guard);
            if !b.isolated {
                let was_online = b.is_online();
                b.check_connectivity().await;
                if b.is_online() != was_online {
                    b.rebuild_library();
                }
            }
            b.downloads_wake.notify_one();
            if !interactive || b.isolated {
                return;
            }
            // Repair stale Linux `.desktop` handler entries (for example old
            // `/nix/store/` paths) without creating entries the user never enabled.
            #[cfg(target_os = "linux")]
            if !irori_core::paths::is_portable()
                && std::env::var_os("IRORI_HOME").is_none_or(|v| v.is_empty())
            {
                b.spawn(async move {
                    let launcher = irori_extras::shortcuts::LauncherCommand::detect();
                    let updated =
                        irori_extras::shortcuts::desktop::refresh_handler_entries(&launcher).await;
                    if updated > 0 {
                        tracing::info!("refreshed {updated} desktop handler entries");
                    }
                });
            }
            // Finish preloading optional secret-backed keys before checking
            // unreadable logins so startup notices are deterministic.
            b.preload_optional_secrets().await;
            b.web_downloads_wake.notify_one();
            if let Some(notice) = crate::keyring_unlock::current_unreadable_notice() {
                b.bus.startup_notice(notice);
            }
            b.sync_steam_tools().await;
            if b.app_update.refine_environment().await {
                b.bus.emit(Event::AppUpdateChanged);
            }
            b.check_app_update_when_due().await;
            // Defer unsolicited startup store, compat, and component checks
            // until onboarding finishes, an account is signed in, or games exist.
            let onboarding_done = irori_core::Paths::get()
                .state_dir()
                .join("onboarding-done")
                .exists();
            let any_account_signed_in = b
                .stores
                .values()
                .any(|s| s.runner().has_account() && s.is_logged_in());
            let has_active_profile =
                onboarding_done || any_account_signed_in || !b.library().is_empty();
            if has_active_profile {
                b.refresh_compat_data().await;
            }
            if b.settings.app().check_for_updates_on_startup && has_active_profile {
                b.refresh_all(false).await;
            }
            if has_active_profile {
                b.check_components_when_due().await;
            }
            b.run_automatic_updates().await;
        });

        // Rebuild the aggregated library when stores or user data change, an
        // opt-in store or local Steam integration is toggled, or grouping
        // copies / program icons change. Snapshot initial settings before
        // spawning so an immediate `update_app` after startup cannot race ahead
        // of the watcher's baseline.
        let initial_app = self.settings.app();
        let mut steam_local = initial_app.steam_local;
        let mut default_steam_path = initial_app.default_steam_path.clone();
        // Opt-in stores show their account and games only while on.
        let switches =
            |a: &irori_core::AppSettings| [a.zoom_platform, a.itch_io, a.game_jolt, a.xbox];
        let mut on = switches(&initial_app);
        let mut game_jolt_browser_only = initial_app.game_jolt_show_browser_only;
        let mut copies = initial_app.ui.group_copies;
        let mut store_priority = initial_app.ui.effective_store_priority();
        let mut icons = initial_app.ui.program_icon_art;
        let mut tag_limit = initial_app.steam_tag_limit;
        let mut proton_to_steam = initial_app.download_proton_to_steam;
        let mut network_mode = initial_app.network_mode;
        let mut max_download_speed = initial_app.max_download_speed;
        let mut web_bittorrent = initial_app.web_downloads.bittorrent;
        let b = self.clone();
        self.spawn(async move {
            let mut rx = library_rx;
            let mut pending = std::collections::VecDeque::new();
            loop {
                let next = match pending.pop_front() {
                    Some(event) => Ok(event),
                    None => rx.recv().await,
                };
                match next {
                    Ok(ev @ (Event::LibraryChanged(_) | Event::GameChanged(_))) => {
                        maybe_refresh_launchbox(&b, &ev);
                        if b.init_in_progress.load(Ordering::SeqCst) || b.defer_rebuild_to_refresh()
                        {
                            continue;
                        }
                        // Coalesce bursts of library/game changes while keeping all
                        // unrelated events (SettingsChanged, WineVersionsChanged, …).
                        tokio::time::sleep(Duration::from_millis(30)).await;
                        let (should_rebuild, closed) = drain_library_burst(
                            &mut rx,
                            &mut pending,
                            b.last_refresh_rev.load(Ordering::Acquire),
                        );
                        if should_rebuild
                            && !b.init_in_progress.load(Ordering::SeqCst)
                            && !b.defer_rebuild_to_refresh()
                        {
                            b.rebuild_library();
                        }
                        if closed && pending.is_empty() {
                            break;
                        }
                    }
                    Ok(Event::GameSettingsChanged(id)) => b.follow_steam_link_setting(&id),
                    Ok(Event::WineVersionsChanged) => {
                        let b = b.clone();
                        b.clone().spawn(async move {
                            b.forget_present_wine_updates().await;
                            // A build's registration with Steam comes and
                            // goes with it.
                            b.sync_steam_tools().await;
                        });
                    }
                    Ok(Event::SettingsChanged) => {
                        b.refresh_launchbox_ready_async();
                        b.sync_dsu_server();
                        let app = b.settings.app();
                        if app.download_proton_to_steam != proton_to_steam {
                            proton_to_steam = app.download_proton_to_steam;
                            let b = b.clone();
                            b.clone().spawn(async move { b.sync_steam_tools().await });
                        }
                        if app.network_mode != network_mode {
                            network_mode = app.network_mode;
                            let b = b.clone();
                            b.clone()
                                .spawn(async move { b.follow_network_mode().await });
                        }
                        if app.max_download_speed != max_download_speed {
                            max_download_speed = app.max_download_speed;
                            b.reconcile_bandwidth_limits();
                        }
                        if app.web_downloads.bittorrent != web_bittorrent {
                            let was_bt = web_bittorrent;
                            web_bittorrent = app.web_downloads.bittorrent;
                            if was_bt && !web_bittorrent {
                                b.on_bittorrent_disabled();
                            } else if web_bittorrent {
                                b.web_downloads_wake.notify_one();
                            }
                        }
                        let now = switches(&app);
                        for (runner, (was, is)) in
                            [Runner::Zoom, Runner::Itch, Runner::GameJolt, Runner::Xbox]
                                .into_iter()
                                .zip(on.iter().zip(now))
                        {
                            if *was != is {
                                b.bus.emit(Event::AccountChanged(runner));
                            }
                        }
                        let steam_local_changed = app.steam_local != steam_local;
                        let steam_path_changed = app.default_steam_path != default_steam_path;
                        if steam_local_changed {
                            steam_local = app.steam_local;
                        }
                        if steam_path_changed {
                            default_steam_path = app.default_steam_path.clone();
                        }
                        if (steam_local_changed || steam_path_changed)
                            && let Some(steam) = b.store(Runner::Steam)
                        {
                            let b = b.clone();
                            b.clone().spawn(async move {
                                let res = if steam_local_changed {
                                    steam.set_active(steam_local).await
                                } else {
                                    steam.rescan_local().await.map(|_| ())
                                };
                                if let Err(e) = res {
                                    tracing::warn!("updating Steam local state: {e:#}");
                                }
                                b.rebuild_library();
                            });
                        }
                        let next_store_priority = app.ui.effective_store_priority();
                        if now != on
                            || app.game_jolt_show_browser_only != game_jolt_browser_only
                            || app.ui.group_copies != copies
                            || next_store_priority != store_priority
                            || app.ui.program_icon_art != icons
                            || app.steam_tag_limit != tag_limit
                        {
                            on = now;
                            game_jolt_browser_only = app.game_jolt_show_browser_only;
                            copies = app.ui.group_copies;
                            store_priority = next_store_priority;
                            icons = app.ui.program_icon_art;
                            tag_limit = app.steam_tag_limit;
                            b.rebuild_library();
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => b.rebuild_library(),
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        if interactive && !self.isolated && gpu_hide::system_devices().is_some() {
            let b = self.clone();
            self.spawn(async move { b.recover_windows_startup().await });
        }

        // Windows' graphics preference follows a changed or cleared setting
        // at once, not only at the game's next launch (`gpu_preference`).
        if interactive && !self.isolated && gpu_preference::system_registry().is_some() {
            let b = self.clone();
            self.spawn(async move {
                let mut rx = b.subscribe();
                b.reconcile_gpu_preferences().await;
                loop {
                    match rx.recv().await {
                        Ok(Event::SettingsChanged | Event::GameSettingsChanged(_))
                        | Err(broadcast::error::RecvError::Lagged(_)) => {
                            // Coalesce a burst (a preset applied to many games).
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            while rx.try_recv().is_ok() {}
                            b.reconcile_gpu_preferences().await;
                        }
                        Ok(_) => {}
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
        }

        // File downloads (offline installers, goodies).
        let b = self.clone();
        self.spawn(async move { b.file_worker().await });

        // Download queue worker.
        let b = self.clone();
        self.spawn(async move { b.download_worker().await });

        // Web & BitTorrent download worker pool + 500ms coalesced progress emitter.
        let b = self.clone();
        self.spawn(async move { b.web_download_worker().await });
        let b = self.clone();
        self.spawn(async move { b.web_progress_emitter().await });

        // Periodic update checks, connectivity, and event-driven missing-artwork fill.
        if interactive && !self.isolated {
            self.spawn_interactive_tasks();
        }
    }

    fn spawn_interactive_tasks(&self) {
        self.spawn_auto_artwork_worker();
        let b = self.clone();
        self.spawn(async move {
            b.load_steam_shortcut_queue().await;
            b.note_other_launchers().await;
            b.periodic_tasks().await
        });
    }

    async fn periodic_tasks(&self) {
        let mut since_refresh = Duration::ZERO;
        let mut since_launchers = Duration::ZERO;
        loop {
            // Connectivity is cheap to probe; library refreshes follow the
            // user's interval.
            tokio::time::sleep(CONNECTIVITY_INTERVAL).await;
            since_refresh += CONNECTIVITY_INTERVAL;
            since_launchers += CONNECTIVITY_INTERVAL;
            let was_online = self.is_online_now();
            let online = self.check_connectivity().await;
            self.pause_downloads_while_offline(was_online, online);
            for task in self.extensions.periodic_tasks() {
                task.run_periodic(self).await;
            }
            self.steam_shortcuts_when_due().await;
            self.check_app_update_when_due().await;
            self.check_components_when_due().await;
            self.trim_art_cache_when_due().await;
            const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(30 * 60);
            let interval = UPDATE_CHECK_INTERVAL;
            let reconnected = online && !was_online;
            if online && (since_refresh >= interval || reconnected) {
                since_refresh = Duration::ZERO;
                since_launchers = Duration::ZERO;
                self.refresh_all(false).await;
                self.run_automatic_updates().await;
            } else if launchers_rescan_due(&self.settings.app(), since_launchers) {
                // The launchers' games are read from local files, so this
                // runs offline too.
                since_launchers = Duration::ZERO;
                if let Err(e) = self.refresh_store(Runner::Launchers, false).await {
                    tracing::info!("rescanning third-party launchers: {e:#}");
                }
            }
        }
    }
}

/// Drain queued events after a `LibraryChanged` / `GameChanged` burst.
///
/// Duplicate `LibraryChanged` and `GameChanged` events are coalesced; all other
/// events (`SettingsChanged`, `WineVersionsChanged`, `GameSettingsChanged`, …)
/// are preserved in `pending` in arrival order. Returns `(should_rebuild, closed)`:
/// if the `LibraryUpdated(rev)` emitted by `refresh_all` (`rev == last_refresh_rev`)
/// already arrived with no subsequent `LibraryChanged` / `GameChanged`,
/// `should_rebuild` is `false` so a `refresh_all` rebuild is not duplicated.
pub(crate) fn drain_library_burst(
    rx: &mut broadcast::Receiver<Event>,
    pending: &mut std::collections::VecDeque<Event>,
    last_refresh_rev: u64,
) -> (bool, bool) {
    let mut should_rebuild = true;
    let mut closed = false;
    loop {
        match rx.try_recv() {
            Ok(Event::LibraryChanged(_) | Event::GameChanged(_)) => {
                should_rebuild = true;
            }
            Ok(Event::LibraryUpdated(rev)) if rev != 0 && rev == last_refresh_rev => {
                should_rebuild = false;
            }
            Ok(Event::LibraryUpdated(_)) => {}
            Ok(other) => {
                pending.push_back(other);
            }
            Err(broadcast::error::TryRecvError::Lagged(_)) => {
                should_rebuild = true;
            }
            Err(broadcast::error::TryRecvError::Empty) => break,
            Err(broadcast::error::TryRecvError::Closed) => {
                closed = true;
                break;
            }
        }
    }
    (should_rebuild, closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DownloadItem, DownloadKind, DownloadState};

    #[test]
    fn restore_queued_statuses_skips_running_downloads() {
        let statuses = crate::StatusRegistry::new(irori_core::EventBus::new());
        let running_id = irori_core::GameId::new(Runner::Gog, "running-game");
        let queued_id = irori_core::GameId::new(Runner::Gog, "queued-game");
        let paused_id = irori_core::GameId::new(Runner::Gog, "paused-game");
        let active = vec![
            DownloadItem {
                id: running_id.clone(),
                title: "Running".into(),
                kind: DownloadKind::Install(Default::default()),
                state: DownloadState::Running,
                added_at: 0,
                started_at: Some(1),
                finished_at: None,
                download_size: 100,
                error: None,
                progress: None,
            },
            DownloadItem {
                id: queued_id.clone(),
                title: "Queued".into(),
                kind: DownloadKind::Install(Default::default()),
                state: DownloadState::Queued,
                added_at: 0,
                started_at: None,
                finished_at: None,
                download_size: 100,
                error: None,
                progress: None,
            },
            DownloadItem {
                id: paused_id.clone(),
                title: "Paused".into(),
                kind: DownloadKind::Install(Default::default()),
                state: DownloadState::Paused,
                added_at: 0,
                started_at: None,
                finished_at: None,
                download_size: 100,
                error: None,
                progress: None,
            },
        ];
        statuses.set(&running_id, irori_core::StatusKind::Installing);

        apply_restored_queued_statuses(&active, &statuses);

        assert_eq!(
            statuses.get(&running_id).map(|s| s.kind),
            Some(irori_core::StatusKind::Installing),
            "running download must not be reset to Queued"
        );
        assert_eq!(
            statuses.get(&queued_id).map(|s| s.kind),
            Some(irori_core::StatusKind::Queued)
        );
        assert_eq!(
            statuses.get(&paused_id).map(|s| s.kind),
            Some(irori_core::StatusKind::Queued)
        );
    }

    #[test]
    fn preload_optional_secrets_populates_unreadable_notice_deterministically() {
        let _guard = crate::keyring_unlock::KEYRING_SECRET_TEST_LOCK
            .lock()
            .unwrap();
        crate::tests::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        let sgdb_path = irori_core::Paths::get().config.join("steamgriddb.json");
        let sealed_dummy =
            r#"{"irori_sealed":1,"nonce":"AAAAAAAAAAAAAAAA","data":"AAAAAAAAAAAAAAAAAAAAAA=="}"#;
        std::fs::write(&sgdb_path, sealed_dummy).unwrap();

        backend.rt.block_on(async {
            while !backend.stores_ready() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            let _ = irori_secrets::retry_unlock();
            backend.preload_optional_secrets().await;
            let notice = crate::keyring_unlock::current_unreadable_notice()
                .expect("unreadable steamgriddb.json must surface a notice after preload");
            assert_eq!(notice.title_key, Some(crate::LOGINS_LOCKED_NOTICE));
            assert_eq!(
                notice.message_key,
                Some("shell.notice.logins_locked_message")
            );
            let _ = std::fs::remove_file(&sgdb_path);
            let _ = irori_secrets::retry_unlock();
        });
    }
}

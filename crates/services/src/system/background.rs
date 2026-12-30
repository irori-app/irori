//! Startup background workers, event-bus library rebuild coalescing, and
//! periodic connectivity/update tasks for [`Backend`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::StreamExt as _;
use irori_core::{Event, Paths, Runner};
use irori_core_io::json_store;
use tokio::sync::broadcast;

use crate::{
    Backend, CONNECTIVITY_INTERVAL, DownloadItem, StatusRegistry, gpu_hide, gpu_preference,
    launchers_rescan_due,
};

/// Restore `StatusKind::Queued` for persisted downloads that are waiting,
/// leaving any download `download_worker` already started untouched.
fn apply_restored_queued_statuses(active: &[DownloadItem], statuses: &StatusRegistry) {
    for item in active {
        if item.state != crate::DownloadState::Running {
            statuses.set(&item.id, irori_core::StatusKind::Queued);
        }
    }
}

fn opt_in_switches(a: &irori_settings_schema::AppSettings) -> [(Runner, bool); 5] {
    [
        (Runner::Zoom, a.zoom_platform),
        (Runner::Itch, a.itch_io),
        (Runner::GameJolt, a.game_jolt),
        (Runner::Xbox, a.xbox),
        (Runner::BattleNet, a.battlenet),
    ]
}

fn maybe_refresh_launchbox(b: &Backend, ev: &Event) {
    if matches!(ev, Event::LibraryChanged(Runner::Emulation)) {
        b.metadata.refresh_launchbox_ready_async();
    }
}

impl Backend {
    pub(crate) fn restore_queued_statuses(&self) {
        apply_restored_queued_statuses(&self.downloads().active, &self.statuses);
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
                let removed = json_store::sweep_stale_temps_for_paths(Paths::get());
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
            async fn init_store(s: irori_settings_schema::DynStore) -> Option<(Runner, String)> {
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
            let futs: Vec<_> = b.stores().into_iter().map(init_store).collect();
            let mut init_errors: Vec<(Runner, String)> = futures::stream::iter(futs)
                .buffer_unordered(4)
                .collect::<Vec<_>>()
                .await
                .into_iter()
                .flatten()
                .collect();
            irori_core::util::sort_by(&mut init_errors, |(a, _), (b, _)| a.cmp(b));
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
            b.maybe_spawn_battlenet_local_sync();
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
            b.web.notify_wake();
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
                .stores()
                .into_iter()
                .any(|s| s.descriptor().capabilities.has_account && s.is_logged_in());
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
        let mut on = opt_in_switches(&initial_app);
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
                    Ok(Event::GameSettingsChanged(id)) => b.metadata.follow_steam_link_setting(&id),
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
                        b.metadata.refresh_launchbox_ready_async();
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
                                b.web.on_bittorrent_disabled();
                            } else if web_bittorrent {
                                b.web.notify_wake();
                            }
                        }
                        let now = opt_in_switches(&app);
                        b.handle_opt_in_switches(&on, &now);
                        let steam_local_changed = app.steam_local != steam_local;
                        let steam_path_changed = app.default_steam_path != default_steam_path;
                        if steam_local_changed || steam_path_changed {
                            steam_local = app.steam_local;
                            default_steam_path = app.default_steam_path.clone();
                        }
                        if (steam_local_changed || steam_path_changed)
                            && let Some(steam) = b.store(&Runner::Steam)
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
            self.spawn(async move { b.hw.recover_windows_startup().await });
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
        self.spawn(async move { b.web.web_download_worker().await });
        let b = self.clone();
        self.spawn(async move { b.web.web_progress_emitter().await });

        // Periodic update checks, connectivity, and event-driven missing-artwork fill.
        if interactive && !self.isolated {
            self.spawn_interactive_tasks();
        }
    }

    pub(crate) fn should_refresh_store(&self, s: &irori_settings_schema::DynStore) -> bool {
        s.is_logged_in()
            || s.runner() == Runner::Sideload
            || (s.runner() == Runner::BattleNet && self.settings.app().battlenet)
    }

    fn maybe_spawn_battlenet_local_sync(&self) {
        if !self.isolated && self.settings.app().battlenet {
            self.spawn_battlenet_local_sync();
        }
    }

    fn handle_opt_in_switches(&self, prev: &[(Runner, bool); 5], now: &[(Runner, bool); 5]) {
        for ((runner, was), (_, is)) in prev.iter().zip(now) {
            if *was != *is {
                self.bus.emit(Event::AccountChanged(runner.clone()));
                if *runner == Runner::BattleNet && *is && !self.isolated {
                    self.spawn_battlenet_local_sync();
                }
            }
        }
    }

    fn spawn_battlenet_local_sync(&self) {
        let Some(bnet) = self.store(&Runner::BattleNet) else {
            return;
        };
        let b = self.clone();
        self.spawn(async move {
            let changed = match bnet.rescan_local().await {
                Ok(changed) => changed,
                Err(e) => {
                    tracing::warn!("scanning local Battle.net installs: {e:#}");
                    false
                }
            };
            let migrated = b
                .spawn_blocking({
                    let b = b.clone();
                    move || b.migrate_legacy_battlenet_userdata()
                })
                .await
                .unwrap_or(false);
            if changed || migrated {
                b.rebuild_library();
            }
        });
    }

    /// Carry over playtime, favourites, categories, sessions, and per-game
    /// overrides from legacy `launchers/battlenet:<code>` entries to native
    /// `battlenet/<code>` entries. Idempotent: once carried over, subsequent
    /// startups perform no writes.
    pub(crate) fn migrate_legacy_battlenet_userdata(&self) -> bool {
        if !self.settings.app().battlenet {
            return false;
        }
        let Some(bnet) = self.store(&Runner::BattleNet) else {
            return false;
        };
        let games = bnet.games();
        if games.is_empty() {
            return false;
        }
        let ud = self.userdata.snapshot();
        let session_keys: std::collections::HashSet<String> = crate::sessions::read_all()
            .into_iter()
            .filter(|s| s.game.starts_with("launchers/battlenet:"))
            .map(|s| s.game)
            .collect();
        let legacy_wine =
            read_launchers_bnet_wine(&Paths::get().store_config_dir(Runner::Launchers));
        let mut migrated = false;
        for game in &games {
            let native_id = irori_core::GameId::new(Runner::BattleNet, game.app_name.as_str());
            for code in legacy_battlenet_codes(&game.app_name) {
                let legacy_id =
                    irori_core::GameId::new(Runner::Launchers, format!("battlenet:{code}"));
                let legacy_key = legacy_id.key();
                if userdata_has_key(&ud, &legacy_key) || session_keys.contains(&legacy_key) {
                    match self.carry_over_game(&legacy_id, &native_id) {
                        Ok(()) => migrated = true,
                        Err(e) => {
                            tracing::warn!(
                                "migrating legacy Battle.net userdata from {legacy_key}: {e:#}"
                            );
                        }
                    }
                }
                let legacy_overrides = self.settings.overrides(&legacy_id);
                if !legacy_overrides.0.is_empty() {
                    let mut native_overrides = self.settings.overrides(&native_id);
                    let mut changed = false;
                    for (key, value) in legacy_overrides.0 {
                        if !native_overrides.is_overridden(&key) {
                            native_overrides.set(&key, value);
                            changed = true;
                        }
                    }
                    if changed {
                        self.settings
                            .replace_overrides_silent(&native_id, native_overrides);
                        migrated = true;
                    }
                }
            }
            if game.is_installed
                && let Some(wine) = legacy_wine.as_ref()
                && !self
                    .settings
                    .overrides(&native_id)
                    .is_overridden("wineVersion")
            {
                self.settings
                    .set_game_value(&native_id, "wineVersion", Some(wine.clone()));
                migrated = true;
            }
        }
        migrated
    }

    fn spawn_interactive_tasks(&self) {
        self.metadata.spawn_auto_artwork_worker();
        self.metadata.spawn_score_worker();
        let b = self.clone();
        self.spawn(async move {
            b.load_steam_shortcut_queue().await;
            b.metadata.note_other_launchers().await;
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
            self.metadata.trim_art_cache_when_due().await;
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
                if let Err(e) = self.refresh_store(&Runner::Launchers, false).await {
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

fn legacy_battlenet_codes(app_name: &str) -> Vec<&str> {
    match app_name.to_ascii_lowercase().as_str() {
        "lazr" => vec!["lazr", "lazarus"],
        "pro" => vec!["pro", "prometheus"],
        "d3" => vec!["d3", "diablo3"],
        "hsb" => vec!["hsb", "hs_beta"],
        "hero" => vec!["hero", "heroes"],
        _ => vec![app_name],
    }
}

fn userdata_has_key(data: &irori_services_userdata::UserData, key: &str) -> bool {
    data.favourites.contains(key)
        || data.hidden.contains(key)
        || data.recent_dismissed.contains(key)
        || data.news_followed.contains(key)
        || data.news_muted.contains(key)
        || data.recent.iter().any(|k| k == key)
        || data.pinned_games.iter().any(|k| k == key)
        || data.playtime.contains_key(key)
        || data.playtime_adjust.contains_key(key)
        || data.overrides.contains_key(key)
        || data.first_seen.contains_key(key)
        || data.play_status.contains_key(key)
        || data.status_history.contains_key(key)
        || data.ratings.contains_key(key)
        || data.left_off.contains_key(key)
        || data.journal.contains_key(key)
        || data.categories.values().any(|games| games.contains(key))
}

fn read_launchers_bnet_wine(launchers_dir: &std::path::Path) -> Option<serde_json::Value> {
    let raw: serde_json::Value = json_store::read(&launchers_dir.join("launchers.json"))
        .ok()
        .flatten()?;
    let wine = raw.get("setups")?.get("battlenet")?.get("wine")?;
    wine.get("bin")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())?;
    Some(wine.clone())
}

#[cfg(test)]
#[path = "background_tests.rs"]
mod tests;

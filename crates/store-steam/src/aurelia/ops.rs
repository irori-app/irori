//! `SteamStore` operations powered by the optional external Aurelia backend,
//! plus the automatic 0-click anti-VAC / anti-cheat launch safety guardrail.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    AureliaAuthRequired, Event, GameInfo, HostPlatform, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LaunchPlan, Outcome, RemoveArgs, Runner, SaveConflict,
    Store as _, SyncDirection, UpdateRequest,
};
use irori_extras::anticheat::{self, AntiCheatDb, AntiCheatQuery};
use irori_settings_schema::{LaunchRequest, OpContext};

use crate::SteamStore;

use super::client::AureliaClient;

/// Steam store category ID for "Valve Anti-Cheat enabled".
pub const STEAM_VAC_CATEGORY_ID: u64 = 8;

/// Steam store category ID for "Steam Workshop".
pub const STEAM_WORKSHOP_CATEGORY_ID: u64 = 30;

/// Cached authentication status of the optional external Aurelia CLI session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AureliaSessionState {
    /// Not yet checked, or Aurelia is disabled / missing a binary.
    #[default]
    Unknown,
    /// Aurelia reported `logged_in: false` or returned `auth_required` (exit 77).
    LoggedOut,
    /// Aurelia has an authenticated Steam session.
    LoggedIn {
        account: Option<String>,
        steam_id: Option<u64>,
    },
    /// Session health could not be verified because the network/Steam was unreachable.
    Offline,
}

impl AureliaSessionState {
    pub fn is_logged_in(&self) -> bool {
        matches!(self, Self::LoggedIn { .. })
    }
}

/// Why a Steam game launch automatically falls back to the official Steam
/// client instead of Aurelia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VacFallbackReason {
    /// Steam store metadata lists Valve Anti-Cheat (category 8).
    VacProtected,
    /// AreWeAntiCheatYet or local install-folder markers list active anti-cheat product(s).
    AntiCheat(Vec<String>),
}

/// Result of checking whether Aurelia is allowed to launch a Steam game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AureliaLaunchGuard {
    /// Safe to launch with Aurelia.
    AllowAurelia,
    /// Automatically fall back to the official Steam client (0 clicks).
    FallbackToOfficialSteam(VacFallbackReason),
}

/// Pure, testable safety check combining Steam VAC status and AreWeAntiCheatYet
/// data. Any VAC flag (category 8) or active anti-cheat entry triggers an
/// automatic fallback to the official Steam client.
pub fn evaluate_launch_safety(
    has_vac: bool,
    title: &str,
    steam_app_id: &str,
    anticheat_db: Option<&AntiCheatDb>,
) -> AureliaLaunchGuard {
    if has_vac {
        return AureliaLaunchGuard::FallbackToOfficialSteam(VacFallbackReason::VacProtected);
    }
    let query = AntiCheatQuery {
        title,
        epic_namespace: None,
        steam_app_id: Some(steam_app_id),
    };
    if let Some(info) = anticheat::resolve(anticheat_db, &query)
        && !info.anticheats.is_empty()
    {
        return AureliaLaunchGuard::FallbackToOfficialSteam(VacFallbackReason::AntiCheat(
            info.anticheats,
        ));
    }
    AureliaLaunchGuard::AllowAurelia
}

fn parse_app_id(app_name: &str) -> Result<u32> {
    app_name
        .parse::<u32>()
        .with_context(|| format!("Invalid Steam app ID: {app_name}"))
}

fn aurelia_platform(platform: InstallPlatform) -> Option<&'static str> {
    match platform {
        InstallPlatform::Windows => Some("windows"),
        InstallPlatform::Linux => Some("linux"),
        InstallPlatform::Mac | InstallPlatform::Browser => None,
    }
}

impl SteamStore {
    /// Whether Aurelia is opted in (`iroriSteamUseAurelia`) AND a usable
    /// `aurelia` binary has been discovered. Never blocks on disk I/O.
    pub fn aurelia_enabled_and_available(&self) -> bool {
        (self.settings)().steam_use_aurelia && self.aurelia_binary.read().is_some()
    }

    /// Cached Aurelia CLI session state (memory-only, safe on the UI thread).
    pub fn aurelia_session(&self) -> AureliaSessionState {
        self.aurelia_session.read().clone()
    }

    /// Whether Aurelia is enabled, has a located binary, and holds a verified
    /// authenticated Steam session. Gates `manages_installs()` and
    /// `supports_cloud_saves()` so Steam installs aren't sent to an unauthenticated
    /// Aurelia binary.
    pub fn aurelia_ready(&self) -> bool {
        self.aurelia_enabled_and_available() && self.aurelia_session.read().is_logged_in()
    }

    /// Update the cached Aurelia session state and notify listeners when it changed.
    pub fn set_aurelia_session(&self, state: AureliaSessionState) {
        let changed = {
            let mut slot = self.aurelia_session.write();
            if *slot == state {
                false
            } else {
                *slot = state;
                true
            }
        };
        if changed {
            self.bus.emit(Event::AccountChanged(Runner::Steam));
        }
    }

    /// Mark the Aurelia session as logged out (e.g. after receiving exit 77 /
    /// `auth_required` from any command).
    pub fn mark_aurelia_logged_out(&self) {
        self.set_aurelia_session(AureliaSessionState::LoggedOut);
    }

    /// Probe `aurelia --json login --health` off the UI thread and update the
    /// cached session state.
    pub async fn refresh_aurelia_session(&self) -> AureliaSessionState {
        let Some(client) = self.aurelia_client() else {
            self.set_aurelia_session(AureliaSessionState::Unknown);
            return AureliaSessionState::Unknown;
        };
        if irori_core_io::net::working_offline() {
            let current = self.aurelia_session();
            if !current.is_logged_in() {
                self.set_aurelia_session(AureliaSessionState::Offline);
                return AureliaSessionState::Offline;
            }
            return current;
        }
        let next = match client.login_health().await {
            Ok(health) if health.logged_in => AureliaSessionState::LoggedIn {
                account: health
                    .account
                    .map(|a| a.trim().to_string())
                    .filter(|a| !a.is_empty()),
                steam_id: health.steam_id,
            },
            Ok(_) => AureliaSessionState::LoggedOut,
            Err(e) if AureliaAuthRequired::of(&e).is_some() => AureliaSessionState::LoggedOut,
            Err(e) => {
                tracing::debug!("Aurelia login --health check failed: {e:#}");
                let current = self.aurelia_session();
                if current.is_logged_in() {
                    current
                } else {
                    AureliaSessionState::Offline
                }
            }
        };
        self.set_aurelia_session(next.clone());
        next
    }

    /// Currently cached located Aurelia binary, if any.
    pub fn located_aurelia(&self) -> Option<super::LocatedAurelia> {
        self.aurelia_binary.read().clone()
    }

    /// Re-run Aurelia binary discovery off the UI thread and cache the result.
    pub async fn refresh_aurelia_binary(&self) -> Option<super::LocatedAurelia> {
        self.refresh_aurelia_binary_with(super::download::managed_binary(), |name| {
            which::which(name).ok()
        })
        .await
    }

    pub(super) async fn refresh_aurelia_binary_with<F>(
        &self,
        managed: PathBuf,
        on_path: F,
    ) -> Option<super::LocatedAurelia>
    where
        F: Fn(&str) -> Option<PathBuf> + Send + 'static,
    {
        let app = (self.settings)();
        let custom = app.aurelia_path.clone();
        let found = if !app.steam_use_aurelia {
            // Even when disabled, look for a custom, managed, or `PATH` binary
            // without spawning anything so enabling reuses it instead of downloading.
            irori_core::task::spawn_blocking(move || {
                super::download::locate_from(custom.as_deref(), Some(&managed), &on_path)
            })
            .await
            .ok()
            .flatten()
        } else {
            super::download::locate(custom.as_deref()).await
        };
        *self.aurelia_binary.write() = found.clone();
        if !app.steam_use_aurelia || found.is_none() {
            self.set_aurelia_session(AureliaSessionState::Unknown);
        }
        found
    }

    /// Explicitly update the cached Aurelia binary (used after download/browse
    /// and in offline unit tests).
    pub fn set_located_aurelia(&self, located: Option<super::LocatedAurelia>) {
        if located.is_none() {
            self.set_aurelia_session(AureliaSessionState::Unknown);
        }
        *self.aurelia_binary.write() = located;
    }

    #[cfg(test)]
    pub(crate) fn set_aurelia_in_flatpak(&self, in_flatpak: bool) {
        self.aurelia_in_flatpak
            .store(in_flatpak, std::sync::atomic::Ordering::Relaxed);
    }

    /// Active [`AureliaClient`] when `iroriSteamUseAurelia` is enabled and a
    /// binary is available.
    pub fn aurelia_client(&self) -> Option<AureliaClient> {
        if !(self.settings)().steam_use_aurelia {
            return None;
        }
        self.aurelia_binary
            .read()
            .as_ref()
            .map(AureliaClient::from_located)
    }

    pub(crate) fn inspect_aurelia_result<T>(&self, result: Result<T>) -> Result<T> {
        if let Err(ref e) = result
            && AureliaAuthRequired::of(e).is_some()
        {
            self.mark_aurelia_logged_out();
        }
        result
    }

    /// Check whether a Steam game triggers the automatic anti-VAC / anti-cheat
    /// fallback to official Steam. Checks cached store details (category 8) and
    /// AreWeAntiCheatYet data; fetches Steam store `app_details` if VAC status
    /// is not yet cached and Irori is online.
    pub(crate) async fn check_aurelia_launch_safety(&self, game: &GameInfo) -> AureliaLaunchGuard {
        let cached = self.details.lock().get(&game.app_name);
        let mut has_vac = game.has_vac || cached.as_ref().is_some_and(|e| e.has_vac);

        if !has_vac
            && cached.is_none()
            && !irori_core_io::net::working_offline()
            && let Ok(extra) = self.extra_info(&game.app_name).await
        {
            has_vac = extra.has_vac;
        }

        let db = anticheat::database().await;
        let guard = evaluate_launch_safety(has_vac, &game.title, &game.app_name, db.as_deref());
        if guard != AureliaLaunchGuard::AllowAurelia {
            return guard;
        }
        if let Some(install_path) = game
            .install
            .as_ref()
            .map(|i| PathBuf::from(i.install_path.trim()))
            .filter(|p| !p.as_os_str().is_empty())
            && let Ok(Some(product)) = irori_core::task::spawn_blocking(move || {
                super::safety::detect_install_dir_anticheat(&install_path)
            })
            .await
        {
            return AureliaLaunchGuard::FallbackToOfficialSteam(VacFallbackReason::AntiCheat(
                vec![product.to_string()],
            ));
        }
        AureliaLaunchGuard::AllowAurelia
    }

    /// Cached Steam library folders from `libraryfolders.vdf` (memory-only, safe
    /// on the UI thread). Falls back to the cached Steam directory before the
    /// first scan or when no Steam `steamapps/` directory exists yet; never
    /// performs disk or registry I/O.
    pub fn steam_library_folders(&self) -> Vec<PathBuf> {
        let libs = self.library.read().libraries.clone();
        if !libs.is_empty() {
            return libs;
        }
        self.cached_steam_dir
            .read()
            .clone()
            .or_else(|| self.steam_dir.clone())
            .into_iter()
            .collect()
    }

    /// Preferred Steam library root for new Aurelia installs. Reads cached
    /// libraries first, resolving Steam's directory off the async worker thread
    /// only if the cache has not been populated yet.
    pub(crate) async fn default_aurelia_library(&self) -> PathBuf {
        if let Some(first) = self.steam_library_folders().into_iter().next() {
            return first;
        }
        let settings = (self.settings)();
        let dir = irori_core::task::spawn_blocking(move || {
            irori_runtime::locations::steam_path(&settings)
        })
        .await
        .unwrap_or_else(|_| self.steam_dir());
        *self.cached_steam_dir.write() = Some(dir.clone());
        dir
    }

    pub(crate) async fn aurelia_install_info(
        &self,
        client: &AureliaClient,
        app_name: &str,
        platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let app_id = parse_app_id(app_name)?;
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| format!("Steam App {app_id}"));
        let est = self.inspect_aurelia_result(
            client
                .install_dry_run(app_id, aurelia_platform(platform))
                .await,
        )?;
        let host = HostPlatform::current().native();
        let default_install_dir = Some(self.default_aurelia_library().await);
        Ok(InstallInfo {
            app_name: app_name.to_string(),
            title,
            platform,
            download_size: est.download_size,
            disk_size: est.disk_size,
            languages: est.languages,
            is_native: platform == host,
            default_install_dir,
            ..Default::default()
        })
    }

    pub(crate) async fn aurelia_updatable_games(
        &self,
        client: &AureliaClient,
    ) -> Result<Vec<String>> {
        if irori_core_io::net::working_offline() {
            return Ok(Vec::new());
        }
        if matches!(self.aurelia_session(), AureliaSessionState::LoggedOut) {
            return Err(AureliaAuthRequired::new(
                "Aurelia: not logged in",
                Some("run `aurelia login`".into()),
            )
            .into());
        }
        let updates = self.inspect_aurelia_result(client.updatable_games().await)?;
        Ok(updates.into_iter().map(|u| u.app_id.to_string()).collect())
    }

    pub(crate) async fn aurelia_install(
        &self,
        client: &AureliaClient,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let app_id = parse_app_id(app_name)?;
        let library = (!request.path.as_os_str().is_empty()).then_some(request.path.as_path());
        match client
            .install(
                app_id,
                library,
                aurelia_platform(request.platform),
                request.language.as_deref(),
                &ctx,
            )
            .await
        {
            Ok(()) => {
                if !request.path.as_os_str().is_empty() {
                    self.record_aurelia_library(request.path.clone()).await;
                }
                if let Err(e) = self.scan().await {
                    tracing::warn!("scanning Steam library after Aurelia install: {e:#}");
                }
                self.watch_libraries();
                self.bus
                    .emit(irori_core::Event::LibraryChanged(irori_core::Runner::Steam));
                if self.game(app_name).is_some_and(|g| g.is_installed) {
                    Ok(Outcome::Done)
                } else {
                    let target = if request.path.as_os_str().is_empty() {
                        self.default_aurelia_library().await
                    } else {
                        request.path.clone()
                    };
                    tracing::warn!(
                        app_id,
                        path = %target.display(),
                        "Aurelia install exited 0 but app manifest was missing or incomplete"
                    );
                    Ok(Outcome::Error(format!(
                        "Aurelia finished without a valid installed Steam manifest for app {app_id} in {}",
                        target.display()
                    )))
                }
            }
            Err(e) if ctx.cancel.is_cancelled() => {
                tracing::info!("Aurelia install of {app_name} cancelled: {e:#}");
                Ok(Outcome::Abort)
            }
            Err(e) => {
                if AureliaAuthRequired::of(&e).is_some() {
                    self.mark_aurelia_logged_out();
                }
                Ok(Outcome::Error(format!("{e:#}")))
            }
        }
    }

    pub(crate) async fn aurelia_update(
        &self,
        client: &AureliaClient,
        app_name: &str,
        _request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let app_id = parse_app_id(app_name)?;
        match client.update(app_id, &ctx).await {
            Ok(()) => {
                if let Err(e) = self.scan().await {
                    tracing::warn!("scanning Steam library after Aurelia update: {e:#}");
                }
                self.bus
                    .emit(irori_core::Event::LibraryChanged(irori_core::Runner::Steam));
                Ok(Outcome::Done)
            }
            Err(e) if ctx.cancel.is_cancelled() => {
                tracing::info!("Aurelia update of {app_name} cancelled: {e:#}");
                Ok(Outcome::Abort)
            }
            Err(e) => {
                if AureliaAuthRequired::of(&e).is_some() {
                    self.mark_aurelia_logged_out();
                }
                Ok(Outcome::Error(format!("{e:#}")))
            }
        }
    }

    pub(crate) async fn aurelia_repair(
        &self,
        client: &AureliaClient,
        app_name: &str,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let app_id = parse_app_id(app_name)?;
        match client.verify(app_id, &ctx).await {
            Ok(()) => Ok(Outcome::Done),
            Err(e) if ctx.cancel.is_cancelled() => {
                tracing::info!("Aurelia verify of {app_name} cancelled: {e:#}");
                Ok(Outcome::Abort)
            }
            Err(e) => {
                if AureliaAuthRequired::of(&e).is_some() {
                    self.mark_aurelia_logged_out();
                }
                Ok(Outcome::Error(format!("{e:#}")))
            }
        }
    }

    pub(crate) async fn aurelia_uninstall(
        &self,
        client: &AureliaClient,
        app_name: &str,
        args: RemoveArgs,
    ) -> Result<()> {
        let app_id = parse_app_id(app_name)?;
        self.inspect_aurelia_result(client.uninstall(app_id, args.remove_prefix).await)?;
        let _ = self.scan().await;
        self.bus
            .emit(irori_core::Event::LibraryChanged(irori_core::Runner::Steam));
        Ok(())
    }

    pub(crate) async fn aurelia_sync_saves(
        &self,
        client: &AureliaClient,
        app_name: &str,
        direction: SyncDirection,
        save_path: &str,
        ctx: OpContext,
    ) -> Result<String> {
        let app_id = parse_app_id(app_name)?;
        let path = (!save_path.trim().is_empty()).then(|| Path::new(save_path));
        let res =
            self.inspect_aurelia_result(client.cloud_sync(app_id, direction, path, &ctx).await)?;
        if res.status == "conflicts" || !res.conflicts.is_empty() {
            let local = res.conflicts.iter().map(|c| c.local_timestamp).max();
            let cloud = res.conflicts.iter().map(|c| c.cloud_timestamp).max();
            return Err(SaveConflict { local, cloud }.into());
        }
        if res.status == "failed" {
            bail!(
                "Steam Cloud sync via Aurelia failed: {}",
                res.failed.join(", ")
            );
        }
        Ok(format!(
            "Synced {} down, {} up via Aurelia",
            res.downloaded.len(),
            res.uploaded.len()
        ))
    }

    /// Build a [`LaunchPlan`] via `aurelia play` when Aurelia launch is enabled
    /// and the game passes the anti-VAC / anti-cheat safety guardrail. Returns
    /// `Ok(None)` when the game should launch through the official Steam client
    /// instead.
    pub(crate) async fn try_aurelia_launch(
        &self,
        game: &GameInfo,
        request: &LaunchRequest,
        ctx: &OpContext,
    ) -> Result<Option<LaunchPlan>> {
        let app = (self.settings)();
        if !app.steam_use_aurelia || !app.steam_aurelia_launch {
            return Ok(None);
        }
        let Some(client) = self.aurelia_client() else {
            return Ok(None);
        };
        match self.check_aurelia_launch_safety(game).await {
            AureliaLaunchGuard::AllowAurelia => {}
            AureliaLaunchGuard::FallbackToOfficialSteam(reason) => {
                tracing::info!(
                    app_id = %game.app_name,
                    title = %game.title,
                    ?reason,
                    "VAC or anti-cheat detected; falling back to official Steam client for launch"
                );
                let label = match &reason {
                    VacFallbackReason::VacProtected => "VAC".to_string(),
                    VacFallbackReason::AntiCheat(items) => items.join(", "),
                };
                append_launch_log(
                    &request.log_file,
                    &format!(
                        "Aurelia: {label} detected; falling back to the official Steam client\n"
                    ),
                );
                return Ok(None);
            }
        }
        let app_id = parse_app_id(&game.app_name)?;

        let targets = match client
            .launch_targets(app_id, Some(ctx.cancel.clone()))
            .await
        {
            Ok(targets) => targets,
            Err(e) if ctx.cancel.is_cancelled() => return Err(e),
            Err(e) => {
                if AureliaAuthRequired::of(&e).is_some() {
                    self.mark_aurelia_logged_out();
                }
                tracing::warn!(
                    app_id,
                    "Aurelia launch-targets failed; falling back to mode defaults: {e:#}"
                );
                Vec::new()
            }
        };

        let resolved = super::launch::resolve_launch_target(
            request.settings.aurelia_steam_mode,
            &targets,
            game.installed_platform(),
        );
        let is_flatpak = self
            .aurelia_in_flatpak
            .load(std::sync::atomic::Ordering::Relaxed);
        if super::launch::host_steam_blocked_in_sandbox(
            request.settings.aurelia_steam_mode,
            &resolved,
            is_flatpak,
            client.runs_on_host(),
        ) {
            let msg = "Aurelia: host Steam mode cannot reach the host Steam client from inside the Flatpak sandbox; falling back to the official Steam client\n";
            tracing::info!(
                app_id,
                title = %game.title,
                "Aurelia host Steam mode unavailable in sandboxed Flatpak; falling back to official Steam client"
            );
            append_launch_log(&request.log_file, msg);
            return Ok(None);
        }

        let host = super::launch::AureliaLaunchHost::detect(&request.settings).await;
        let built = super::launch::build_aurelia_launch_options(
            &app,
            game,
            request,
            resolved.is_windows,
            &host,
        );
        if !built.skipped_env.is_empty() {
            let msg = format!(
                "Aurelia: ignored environment variables with invalid names: {}\n",
                built.skipped_env.join(", ")
            );
            tracing::warn!(app_id, "{msg}");
            append_launch_log(&request.log_file, &msg);
        }

        match client
            .set_game_launch_options(app_id, built.line.as_deref(), Some(ctx.cancel.clone()))
            .await
        {
            Ok(()) => {
                if let Some(redacted) = &built.redacted_line {
                    append_launch_log(
                        &request.log_file,
                        &format!("Aurelia launch options: {redacted}\n"),
                    );
                }
            }
            Err(e) if ctx.cancel.is_cancelled() => return Err(e),
            Err(e) => {
                if AureliaAuthRequired::of(&e).is_some() {
                    self.mark_aurelia_logged_out();
                }
                tracing::warn!(app_id, "Could not apply Aurelia launch options: {e:#}");
                append_launch_log(
                    &request.log_file,
                    &format!("Warning: could not apply Aurelia launch options: {e:#}\n"),
                );
            }
        }

        let proton = if resolved.is_windows {
            let resolved_runner = super::launch::resolve_aurelia_runner(
                &request.settings.wine_version,
                cfg!(target_os = "linux"),
                client.runs_on_host(),
            );
            if resolved_runner.is_none()
                && cfg!(target_os = "linux")
                && !request.settings.wine_version.bin.trim().is_empty()
                && matches!(
                    request.settings.wine_version.kind,
                    irori_core::WineKind::Proton | irori_core::WineKind::Wine
                )
            {
                let msg = format!(
                    "Aurelia: configured compatibility layer '{}' ({}) was not found on disk; letting Aurelia pick its default runner\n",
                    request.settings.wine_version.name, request.settings.wine_version.bin,
                );
                tracing::warn!(app_id, "{msg}");
                append_launch_log(&request.log_file, &msg);
            }
            resolved_runner
        } else {
            None
        };
        let summary = super::launch::format_launch_summary(
            &resolved,
            proton.as_deref(),
            is_flatpak && !client.runs_on_host(),
        );
        append_launch_log(&request.log_file, &summary);
        let command = client.play_command_with_flags(app_id, &resolved.flags, proton.as_deref());
        Ok(Some(LaunchPlan {
            command,
            track_wineserver: false,
            watch: None,
        }))
    }
}

fn append_launch_log(path: &Path, text: &str) {
    if path.as_os_str().is_empty() || path == Path::new(irori_core::platform::null_device()) {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write as _;
        let _ = file.write_all(text.as_bytes());
    }
}

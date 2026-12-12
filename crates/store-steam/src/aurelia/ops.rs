//! `SteamStore` operations powered by the optional external Aurelia backend,
//! plus the automatic 0-click anti-VAC / anti-cheat launch safety guardrail.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    GameInfo, HostPlatform, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LaunchRequest, OpContext, Outcome, RemoveArgs, SaveConflict, Store as _,
    SyncDirection, UpdateRequest,
};
use irori_extras::anticheat::{self, AntiCheatDb, AntiCheatQuery};

use crate::SteamStore;

use super::client::AureliaClient;

/// Steam store category ID for "Valve Anti-Cheat enabled".
pub const STEAM_VAC_CATEGORY_ID: u64 = 8;

/// Steam store category ID for "Steam Workshop".
pub const STEAM_WORKSHOP_CATEGORY_ID: u64 = 30;

/// Why a Steam game launch automatically falls back to the official Steam
/// client instead of Aurelia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VacFallbackReason {
    /// Steam store metadata lists Valve Anti-Cheat (category 8).
    VacProtected,
    /// AreWeAntiCheatYet lists active anti-cheat product(s) for this game.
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
        found
    }

    /// Explicitly update the cached Aurelia binary (used after download/browse
    /// and in offline unit tests).
    pub fn set_located_aurelia(&self, located: Option<super::LocatedAurelia>) {
        *self.aurelia_binary.write() = located;
    }

    /// Active [`AureliaClient`] when `iroriSteamUseAurelia` is enabled and a
    /// binary is available.
    pub(crate) fn aurelia_client(&self) -> Option<AureliaClient> {
        if !(self.settings)().steam_use_aurelia {
            return None;
        }
        self.aurelia_binary
            .read()
            .as_ref()
            .map(AureliaClient::from_located)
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
            && !irori_core::net::working_offline()
            && let Ok(extra) = self.extra_info(&game.app_name).await
        {
            has_vac = extra.has_vac;
        }

        let db = anticheat::database().await;
        evaluate_launch_safety(has_vac, &game.title, &game.app_name, db.as_deref())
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
        let est = client
            .install_dry_run(app_id, aurelia_platform(platform))
            .await?;
        let host = HostPlatform::current().native();
        Ok(InstallInfo {
            app_name: app_name.to_string(),
            title,
            platform,
            download_size: est.download_size,
            disk_size: est.disk_size,
            languages: est.languages,
            is_native: platform == host,
            ..Default::default()
        })
    }

    pub(crate) async fn aurelia_updatable_games(
        &self,
        client: &AureliaClient,
    ) -> Result<Vec<String>> {
        if irori_core::net::working_offline() {
            return Ok(Vec::new());
        }
        let updates = client.updatable_games().await?;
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
                let _ = self.scan().await;
                self.bus
                    .emit(irori_core::Event::LibraryChanged(irori_core::Runner::Steam));
                Ok(Outcome::Done)
            }
            Err(e) if ctx.cancel.is_cancelled() => {
                tracing::info!("Aurelia install of {app_name} cancelled: {e:#}");
                Ok(Outcome::Abort)
            }
            Err(e) => Ok(Outcome::Error(format!("{e:#}"))),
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
                let _ = self.scan().await;
                self.bus
                    .emit(irori_core::Event::LibraryChanged(irori_core::Runner::Steam));
                Ok(Outcome::Done)
            }
            Err(e) if ctx.cancel.is_cancelled() => {
                tracing::info!("Aurelia update of {app_name} cancelled: {e:#}");
                Ok(Outcome::Abort)
            }
            Err(e) => Ok(Outcome::Error(format!("{e:#}"))),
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
            Err(e) => Ok(Outcome::Error(format!("{e:#}"))),
        }
    }

    pub(crate) async fn aurelia_uninstall(
        &self,
        client: &AureliaClient,
        app_name: &str,
        args: RemoveArgs,
    ) -> Result<()> {
        let app_id = parse_app_id(app_name)?;
        client.uninstall(app_id, args.remove_prefix).await?;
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
        let res = client.cloud_sync(app_id, direction, path, &ctx).await?;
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
                return Ok(None);
            }
        }
        let app_id = parse_app_id(&game.app_name)?;
        let proton = {
            let name = request.settings.wine_version.name.as_str();
            (!name.trim().is_empty()).then_some(name)
        };
        let command = client.play_command(app_id, proton, false);
        Ok(Some(LaunchPlan {
            command,
            track_wineserver: false,
            watch: None,
        }))
    }
}

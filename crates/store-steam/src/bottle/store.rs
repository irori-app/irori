//! `SteamStore` integration for macOS Windows Steam bottles: public control
//! methods (detect, open, shut down, create managed prefix) and launch/link
//! routing helpers.

use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result};
use irori_core::{ClientAction, InstallPlatform, Store as _};
use irori_settings_schema::{MacSteamBottleConfig, OpContext, WineInstallation};

use super::DetectedBottle;
use crate::{SteamStore, client};

/// Result of a single off-thread local Steam scan.
#[derive(Default)]
pub(crate) struct LocalScanResult {
    pub found: bool,
    pub libraries: Vec<std::path::PathBuf>,
    pub apps: Vec<crate::scan::InstalledApp>,
    pub art: std::collections::HashMap<String, crate::scan::LocalArt>,
    pub collections: Option<crate::hidden::LocalCollections>,
    pub local_users: std::collections::HashMap<String, crate::compat::login_switch::LocalSteamUser>,
    pub local_config: std::sync::Arc<crate::scan::LocalConfigData>,
}

impl SteamStore {
    /// Configured and enabled macOS Windows Steam bottle (active on macOS, or
    /// in offline unit tests that explicitly configure one).
    pub fn active_mac_bottle_config(&self) -> Option<MacSteamBottleConfig> {
        if !(cfg!(target_os = "macos") || cfg!(test)) {
            return None;
        }
        super::active_bottle_config(&(self.settings)())
    }

    /// Auto-detect existing macOS Windows Steam bottles (CrossOver, Whisky,
    /// and Irori-managed `<prefixes>/Steam`) off the UI/async worker thread.
    pub async fn detect_mac_bottles(&self) -> Vec<DetectedBottle> {
        let app = (self.settings)();
        irori_core::task::spawn_blocking(move || super::detect_bottles(&app))
            .await
            .unwrap_or_default()
    }

    /// Open the Windows Steam client inside the configured macOS Steam bottle.
    pub async fn open_mac_bottle_steam(&self) -> Result<()> {
        let app = (self.settings)();
        let cfg = self
            .active_mac_bottle_config()
            .context("No Windows Steam bottle is configured")?;
        let runtime = super::ops::select_runtime_for_bottle_async(&app, &cfg).await?;
        super::ops::validate_bottle_runtime(&cfg, &runtime).await?;
        let cmd = super::open_steam_command(&cfg, &app, &runtime)?;
        self.opener
            .open(&cmd)
            .await
            .context("Windows Steam in the bottle did not open")
    }

    /// Politely shut down ONLY the Windows Steam instance inside the configured
    /// macOS bottle without affecting native macOS Steam.
    pub async fn shutdown_mac_bottle_steam(&self) -> Result<()> {
        let app = (self.settings)();
        let cfg = self
            .active_mac_bottle_config()
            .context("No Windows Steam bottle is configured")?;
        super::shutdown_bottle_steam(&cfg, &app).await
    }

    /// Force-stop every Wine process inside the configured macOS Steam bottle
    /// (`wineserver -k`), never affecting native macOS Steam.
    pub async fn kill_mac_bottle(&self) -> Result<()> {
        let app = (self.settings)();
        let cfg = self
            .active_mac_bottle_config()
            .context("No Windows Steam bottle is configured")?;
        super::kill_bottle(&cfg, &app).await
    }

    /// List compatible macOS Wine/Sikarugir runtimes for creating managed Steam
    /// prefixes, ordered from best to fallback, off the UI/async worker thread.
    pub async fn list_mac_bottle_runtimes(&self) -> Vec<WineInstallation> {
        let app = (self.settings)();
        irori_core::task::spawn_blocking(move || super::list_mac_bottle_runtimes(&app))
            .await
            .unwrap_or_default()
    }

    /// Explicitly download `SteamSetup.exe` and install Windows Steam into a
    /// managed `<prefixes>/Steam` prefix using the best available macOS runtime.
    pub async fn create_managed_mac_bottle(&self, ctx: &OpContext) -> Result<MacSteamBottleConfig> {
        Box::pin(self.create_managed_mac_bottle_with(None, None, ctx)).await
    }

    /// Explicitly download `SteamSetup.exe` and install Windows Steam into an
    /// Irori-managed prefix using an optional chosen Wine runtime and prefix name.
    pub async fn create_managed_mac_bottle_with(
        &self,
        custom_wine: Option<WineInstallation>,
        prefix_name: Option<String>,
        ctx: &OpContext,
    ) -> Result<MacSteamBottleConfig> {
        let app = (self.settings)();
        Box::pin(super::create_managed_bottle_named(
            &app,
            custom_wine,
            prefix_name.as_deref(),
            ctx,
        ))
        .await
    }

    async fn prepare_bottle_for_action(
        &self,
        cfg: &MacSteamBottleConfig,
        app_settings: &irori_settings_schema::AppSettings,
        app_name: &str,
    ) -> Result<()> {
        if self.account_slots.read().len() > 1
            && matches!(self.opener, client::Opener::System)
            && let Some(target_slot) = self.resolve_launch_account(app_name)
        {
            let other_running = self.active_watches.load(Ordering::SeqCst) > 0;
            super::prepare_bottle_account_for_launch(
                cfg,
                app_settings,
                &target_slot.session.steamid,
                other_running,
            )
            .await?;
        }
        Ok(())
    }

    pub(crate) async fn prepare_native_for_action(
        &self,
        app_name: &str,
        action: ClientAction,
    ) -> Result<()> {
        if matches!(
            action,
            ClientAction::Install | ClientAction::Verify | ClientAction::Uninstall
        ) && self.account_slots.read().len() > 1
            && matches!(self.opener, client::Opener::System)
            && let Some(target_slot) = self.resolve_launch_account(app_name)
        {
            let other_running = self.active_watches.load(Ordering::SeqCst) > 0;
            crate::compat::prepare_account_for_launch(
                &self.steam_dir(),
                &target_slot.session.steamid,
                other_running,
            )
            .await?;
        }
        Ok(())
    }

    /// Prepare the active bottle account (when needed) and build the launch
    /// commands for a game installed inside the configured Windows Steam bottle.
    pub(crate) async fn prepare_bottle_launch_commands(
        &self,
        app_name: &str,
        args: &[String],
    ) -> Result<Vec<client::HandoverCommand>> {
        let app_settings = (self.settings)();
        let cfg = self.active_mac_bottle_config().context(
            "This game is installed in a Windows Steam bottle that is no longer configured.",
        )?;
        self.prepare_bottle_for_action(&cfg, &app_settings, app_name)
            .await?;
        let runtime = super::ops::select_runtime_for_bottle_async(&app_settings, &cfg).await?;
        super::ops::validate_bottle_runtime(&cfg, &runtime).await?;
        client::bottle_launch_commands(&cfg, &app_settings, &runtime, app_name, args)
    }

    fn cached_os_playtime(&self, app_name: &str) -> Option<(u64, u64)> {
        let slots = self.account_slots.read();
        let mut found = false;
        let mut win = 0u64;
        let mut mac = 0u64;
        for slot in slots.iter() {
            if let Some(g) = slot.library.games.iter().find(|g| g.app_id == app_name) {
                found = true;
                win = win.max(g.playtime_windows_forever);
                mac = mac.max(g.playtime_mac_forever);
            }
        }
        found.then_some((win, mac))
    }

    async fn should_route_install_to_bottle(
        &self,
        cfg: &MacSteamBottleConfig,
        app_name: &str,
    ) -> bool {
        // 1. Check cached ExtraInfo, or fetch store appdetails on demand once.
        let cached = self.details.lock().get(app_name);
        let details = match cached {
            Some(info) => Some(info),
            None => self.extra_info(app_name).await.ok(),
        };
        if let Some(info) = details
            && !info.supported_platforms.is_empty()
        {
            return info.supported_platforms.contains(&InstallPlatform::Windows)
                && !info.supported_platforms.contains(&InstallPlatform::Mac);
        }

        // 2. Fallback 1: local appinfo.vdf common.oslist.
        if let Ok(app_id) = app_name.parse::<u32>() {
            let mut dirs = vec![self.steam_dir()];
            if let Some(bdir) = super::steam_dir_in_bottle(&cfg.expanded_prefix_path()) {
                dirs.push(bdir);
            }
            if let Ok(Some(platforms)) = irori_core::task::spawn_blocking(move || {
                super::appinfo::read_platforms_from_steam_dirs(&dirs, app_id)
            })
            .await
            {
                return platforms.contains(&InstallPlatform::Windows)
                    && !platforms.contains(&InstallPlatform::Mac);
            }
        }

        // 3. Fallback 2: cached OwnedGame per-OS playtime.
        if let Some((win, mac)) = self.cached_os_playtime(app_name) {
            if win > 0 && mac == 0 {
                return true;
            }
            if mac > 0 {
                return false;
            }
        }

        // 4. Fallback 3: platform still unknown on macOS with active bottle -> bottle.
        true
    }

    /// Route a `steam://` client action through the configured Windows Steam
    /// bottle when the game is installed there or is a Windows-only / unknown
    /// install on macOS. Returns `Ok(true)` if handled by the bottle.
    pub(crate) async fn try_bottle_client_action(
        &self,
        app_name: &str,
        action: ClientAction,
        url: &str,
    ) -> Result<bool> {
        let Some(cfg) = self.active_mac_bottle_config() else {
            return Ok(false);
        };
        let (in_bottle, installed_natively) = {
            let lib = self.library.read();
            let in_bottle = lib.bottle_apps.contains(app_name);
            let installed_natively = !in_bottle && lib.manifests.contains_key(app_name);
            (in_bottle, installed_natively)
        };
        let should_route = in_bottle
            || (action == ClientAction::Install
                && !installed_natively
                && self.should_route_install_to_bottle(&cfg, app_name).await);
        if !should_route {
            return Ok(false);
        }

        let app_settings = (self.settings)();
        if matches!(
            action,
            ClientAction::Install | ClientAction::Verify | ClientAction::Uninstall
        ) {
            self.prepare_bottle_for_action(&cfg, &app_settings, app_name)
                .await?;
        }
        let runtime = super::ops::select_runtime_for_bottle_async(&app_settings, &cfg).await?;
        super::ops::validate_bottle_runtime(&cfg, &runtime).await?;
        let commands = client::bottle_link_commands(&cfg, &app_settings, &runtime, url)?;
        self.opener
            .hand_over(commands)
            .await
            .context("Windows Steam in the bottle didn't open")?;
        Ok(true)
    }

    /// Explicitly ask Windows Steam inside the active macOS bottle to install
    /// `app_name`, regardless of native macOS support.
    pub(crate) async fn install_in_mac_bottle(&self, app_name: &str) -> Result<()> {
        let cfg = self
            .active_mac_bottle_config()
            .context("No Windows Steam bottle is configured")?;
        let app_settings = (self.settings)();
        self.prepare_bottle_for_action(&cfg, &app_settings, app_name)
            .await?;
        let runtime = super::ops::select_runtime_for_bottle_async(&app_settings, &cfg).await?;
        super::ops::validate_bottle_runtime(&cfg, &runtime).await?;
        let url = client::ClientLink::Install.url(app_name);
        let commands = client::bottle_link_commands(&cfg, &app_settings, &runtime, &url)?;
        self.opener
            .hand_over(commands)
            .await
            .context("Windows Steam in the bottle didn't open")?;
        Ok(())
    }

    /// Re-read Steam's files and publish the installed games together with
    /// the accounts'. Reports whether the library changed.
    pub(crate) async fn scan(&self) -> Result<bool> {
        if !self.scans_local() {
            return Ok(self.publish(LocalScanResult::default()));
        }
        let (dir, installs) = (self.steam_dir(), self.steam_installs());
        *self.cached_steam_dir.write() = Some(dir.clone());
        let bottle_prefix = self
            .active_mac_bottle_config()
            .map(|c| c.expanded_prefix_path());
        let account_games = self.merged_account_games();
        let client = self.client_games();
        let extra_ids: Vec<String> = account_games
            .iter()
            .map(|g| g.app_id.clone())
            .chain(client.games.iter().map(|g| g.app_id.clone()))
            .collect();
        let mut scanned = self
            .scan_local_blocking(dir, installs, bottle_prefix, extra_ids)
            .await?;
        *self.local_users.write() = std::mem::take(&mut scanned.local_users);
        Ok(self.publish(scanned))
    }

    pub(crate) async fn scan_local_blocking(
        &self,
        dir: std::path::PathBuf,
        installs: Vec<std::path::PathBuf>,
        bottle_prefix: Option<std::path::PathBuf>,
        extra_ids: Vec<String>,
    ) -> Result<LocalScanResult> {
        let steamids = self.steamids();
        let local_config_cache = self.local_config_cache.clone();
        let config_root = self.files.config_root.clone();
        let aurelia_libraries = self.aurelia_libraries.clone();
        let app_settings = (self.settings)();
        Ok(irori_core::task::spawn_blocking(move || {
            let bottle_steam_dir = bottle_prefix
                .as_deref()
                .and_then(super::steam_dir_in_bottle);
            let mut local_users: std::collections::HashMap<
                String,
                crate::compat::login_switch::LocalSteamUser,
            > = crate::compat::login_switch::local_users(&dir)
                .into_iter()
                .map(|u| (u.steamid.clone(), u))
                .collect();
            if let Some(bdir) = &bottle_steam_dir {
                for u in crate::compat::login_switch::local_users(bdir) {
                    local_users.entry(u.steamid.clone()).or_insert(u);
                }
            }
            let local_config =
                crate::scan::read_cached_for_accounts(&local_config_cache, &dir, &steamids);
            let native_found = installs.iter().any(|d| {
                d.join("steamapps").is_dir()
                    || d.join("config").join("libraryfolders.vdf").is_file()
            });
            let bottle_found = bottle_steam_dir
                .as_deref()
                .is_some_and(|d| super::resolve_case_insensitive(d, &["steamapps"]).is_dir());
            let found = native_found || bottle_found;
            let collections = crate::hidden::read_collections_for_accounts(
                &dir,
                bottle_steam_dir.as_deref(),
                &steamids,
            );
            let libraries = crate::scan::libraries(&installs);
            let custom_libraries = aurelia_libraries.prune_and_save(&config_root, &libraries);
            let recovery = crate::aurelia::libraries::recovery_library(&app_settings);
            let scan_libs = crate::aurelia::libraries::merge_scan_libraries(
                &libraries,
                &custom_libraries,
                recovery,
            );
            let native_apps = crate::scan::installed_apps_in(&installs, &scan_libs);
            let bottle_apps = bottle_prefix
                .as_deref()
                .map(crate::scan::installed_apps_in_bottle)
                .unwrap_or_default();
            let apps = crate::scan::merge_installed_apps(native_apps, bottle_apps);
            let ids = apps
                .iter()
                .map(|a| a.app_id.as_str())
                .chain(extra_ids.iter().map(String::as_str));
            let art: std::collections::HashMap<String, crate::scan::LocalArt> = ids
                .map(|id| {
                    let mut local = crate::scan::local_art(&dir, id);
                    if let Some(bdir) = &bottle_steam_dir
                        && local.cover.is_none()
                    {
                        let b_art = crate::scan::local_art(bdir, id);
                        local.cover = local.cover.or(b_art.cover);
                        local.hero = local.hero.or(b_art.hero);
                        local.logo = local.logo.or(b_art.logo);
                        local.header = local.header.or(b_art.header);
                        local.icon = local.icon.or(b_art.icon);
                    }
                    (id.to_string(), local)
                })
                .collect();
            LocalScanResult {
                found,
                libraries,
                apps,
                art,
                collections,
                local_users,
                local_config,
            }
        })
        .await?)
    }

    pub(crate) async fn merge_bottle_playtime(
        &self,
        minutes: &mut std::collections::HashMap<String, u64>,
    ) -> Result<()> {
        let Some(bottle_prefix) = self
            .active_mac_bottle_config()
            .map(|c| c.expanded_prefix_path())
        else {
            return Ok(());
        };
        let cache = self.local_config_cache.clone();
        let steamids = self.steamids();
        let bottle_cfg = irori_core::task::spawn_blocking(move || {
            super::steam_dir_in_bottle(&bottle_prefix)
                .map(|bdir| crate::scan::read_cached_for_accounts(&cache, &bdir, &steamids))
        })
        .await?;
        if let Some(cfg) = bottle_cfg {
            for (app, mins) in &cfg.playtime_minutes {
                let entry = minutes.entry(app.clone()).or_default();
                *entry = (*entry).max(*mins);
            }
        }
        Ok(())
    }
}

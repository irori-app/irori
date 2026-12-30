// SPDX-License-Identifier: GPL-3.0-or-later
//! Battle.net store backend (opt-in through `iroriBattlenet`, off by default).
//!
//! * Login: session cookies captured via `irori-sign-in --battlenet-account`
//!   (or manual JSON/Cookie paste), verified against `account.battle.net/api/*`
//!   and saved exclusively via `irori-secrets` in `auth.json`. When opt-in
//!   Battle.net login services (`iroriBattlenetServices`, default `false`) is
//!   enabled, `irori-sign-in --battlenet-services` also captures an `ST` token
//!   stored exclusively in `irori-secrets` and cleared immediately on logout or
//!   whenever `iroriBattlenetServices` is turned off.
//! * Optional account: even when signed out (while `iroriBattlenet` is on),
//!   local Battle.net installations can be adopted (`rescan_local`, `import`)
//!   and public catalog/versions can be refreshed; signing in merges owned
//!   games and BattleTag.
//! * Install, update, and repair: TACT/BLTE/CASC downloads via
//!   `irori-battlenet-api` using `irori_core_io::http::download_client`, selecting
//!   native macOS (`OSX`) builds when available on macOS and Windows builds
//!   elsewhere, with deletions guarded by `store_helpers::remove_dir_protected`.
//! * Launch: direct native execution on Windows and macOS (`OSX` `.app` bundles),
//!   Wine/Proton/umu via `irori-runtime` for Windows builds on Linux/macOS
//!   (blocking Ricochet Anti-Cheat titles on Linux), opt-in on-demand BGS
//!   `GameToken` auto-login via `irori-bnet-gamelogin.exe` when
//!   `iroriBattlenetServices` is enabled, and delegated fallback to an existing
//!   official Battle.net client (or a clear actionable error when neither is
//!   available for mandatory auto-login titles).

#![forbid(unsafe_code)]

mod adoption;
mod autologin;
mod bgs_gate;
mod catalog;
mod classic;
mod credentials;
mod friends;
mod install;
mod launch;
mod ops;
mod prefixes;
mod records;
mod store_impl;
mod wow_licenses;

#[cfg(test)]
mod autologin_tests;
#[cfg(test)]
mod classic_tests;
#[cfg(test)]
mod friends_tests;
#[cfg(test)]
mod regression_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context as _, Result};
use irori_battlenet_api::account::AccountClient;
use irori_battlenet_api::catalog::CatalogClient;
use irori_battlenet_api::{Region, RibbitClient};
use irori_core::{Event, EventBus, HostPlatform, Paths, Runner, cmd_spec::CancellationToken};
use irori_core_io::store_helpers;
use irori_settings_schema::SettingsFn;
use parking_lot::RwLock;

use bgs_gate::BgsGate;
use catalog::State;
pub use friends::{BattleNetFriend, BattleNetFriends, BattleNetOnlineState};
pub use launch::AutoLoginRequired;
use records::InstalledRecord;
pub use records::Layout;

pub(crate) const TURNED_OFF: &str = "Battle.net support is turned off in the Stores Hub";

/// Optional endpoint and host overrides for offline tests.
#[derive(Debug, Clone, Default)]
pub struct Endpoints {
    pub ribbit_base: Option<String>,
    pub cdn_base: Option<String>,
    pub account_base: Option<String>,
    /// Override `https://downloader.battle.net` for offline classic installer tests.
    pub legacy_base: Option<String>,
    /// Override `wss://{region}.actual.battle.net:1119/` for offline BGS tests.
    pub bgs_ws_url: Option<String>,
    /// Override `irori-bnet-gamelogin.exe` source path for offline tests.
    pub gamelogin_helper_override: Option<PathBuf>,
    /// Override `<data_dir>` used for `<data_dir>/battlenet/launch/` in offline tests.
    pub data_dir_override: Option<PathBuf>,
    /// Additional game directories scanned during `rescan_local`.
    pub extra_scan_dirs: Vec<PathBuf>,
    /// Additional Wine prefixes scanned during `rescan_local` and delegated launch.
    pub extra_wine_prefixes: Vec<PathBuf>,
    /// Skip real host OS directories (`ProgramData`, `/Users/Shared`) during discovery.
    pub skip_host_scan: bool,
    /// Override official Battle.net client path for delegated launch tests.
    pub official_client_override: Option<PathBuf>,
    /// Override detected host platform for cross-platform launch/install tests.
    pub host_override: Option<HostPlatform>,
}

/// The native Battle.net store backend.
pub struct BattleNetStore {
    pub(crate) bus: EventBus,
    pub(crate) settings: SettingsFn,
    pub(crate) layout: Layout,
    pub(crate) data_dir: PathBuf,
    pub(crate) endpoints: Endpoints,
    pub(crate) state: Arc<RwLock<State>>,
    pub(crate) friends_cache: Arc<RwLock<Option<BattleNetFriends>>>,
    pub(crate) bgs_gate: Arc<RwLock<BgsGate>>,
    pub(crate) auth_generation: Arc<AtomicU64>,
    pub(crate) files_lock: Arc<tokio::sync::Mutex<()>>,
    pub(crate) settings_watcher_started: AtomicBool,
    pub(crate) shutdown: CancellationToken,
}

impl Drop for BattleNetStore {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

impl BattleNetStore {
    /// Create the default Battle.net store using Irori's process-wide paths.
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        Self::build(
            bus,
            settings,
            Layout {
                config: paths.store_config_dir(Runner::BattleNet),
                cache: paths.store_cache_dir(&Runner::BattleNet),
            },
            paths.data.clone(),
            Endpoints::default(),
        )
    }

    /// Create a Battle.net store slot for [`MultiAccountStore`](irori_core::Store<irori_settings_schema::GameSettings>).
    pub fn for_account(
        bus: EventBus,
        settings: SettingsFn,
        config_dir: PathBuf,
        cache_dir: PathBuf,
    ) -> Arc<Self> {
        let data_dir = Paths::try_get()
            .map(|p| p.data.clone())
            .unwrap_or_else(|| config_dir.clone());
        Self::build(
            bus,
            settings,
            Layout {
                config: config_dir,
                cache: cache_dir,
            },
            data_dir,
            Endpoints::default(),
        )
    }

    /// Create a Battle.net store with explicit config/cache directories (offline tests).
    pub fn with_layout(bus: EventBus, settings: SettingsFn, layout: Layout) -> Arc<Self> {
        Self::with_endpoints(bus, settings, layout, Endpoints::default())
    }

    /// Create a Battle.net store with explicit directories and endpoint overrides (offline tests).
    pub fn with_endpoints(
        bus: EventBus,
        settings: SettingsFn,
        layout: Layout,
        endpoints: Endpoints,
    ) -> Arc<Self> {
        let data_dir = endpoints.data_dir_override.clone().unwrap_or_else(|| {
            layout
                .cache
                .parent()
                .map(|p| p.join("data"))
                .unwrap_or_else(|| layout.cache.clone())
        });
        Self::build(bus, settings, layout, data_dir, endpoints)
    }

    fn build(
        bus: EventBus,
        settings: SettingsFn,
        layout: Layout,
        data_dir: PathBuf,
        endpoints: Endpoints,
    ) -> Arc<Self> {
        Arc::new(Self {
            bus,
            settings,
            layout,
            data_dir,
            endpoints,
            state: Arc::new(RwLock::new(State::default())),
            friends_cache: Arc::new(RwLock::new(None)),
            bgs_gate: Arc::new(RwLock::new(BgsGate::default())),
            auth_generation: Arc::new(AtomicU64::new(0)),
            files_lock: Arc::new(tokio::sync::Mutex::new(())),
            settings_watcher_started: AtomicBool::new(false),
            shutdown: CancellationToken::new(),
        })
    }

    pub(crate) fn enabled(&self) -> bool {
        (self.settings)().battlenet
    }

    pub(crate) fn services_enabled(&self) -> bool {
        (self.settings)().battlenet_services
    }

    pub(crate) fn has_st_token(&self) -> bool {
        self.state
            .read()
            .auth
            .as_ref()
            .is_some_and(credentials::AuthRecord::has_valid_st_token)
    }

    pub(crate) fn host(&self) -> HostPlatform {
        self.endpoints
            .host_override
            .unwrap_or_else(HostPlatform::current)
    }

    pub(crate) fn region(&self) -> Region {
        let configured = &(self.settings)().battlenet_region;
        Region::from_code(configured).unwrap_or(Region::Us)
    }

    pub(crate) fn api_http(&self) -> reqwest::Client {
        irori_core_io::http::client()
    }

    pub(crate) fn account_http(&self) -> reqwest::Client {
        irori_core_io::http::no_redirect_client()
    }

    pub(crate) fn download_http(&self) -> reqwest::Client {
        irori_core_io::http::download_client()
    }

    pub(crate) fn ribbit_client(&self) -> RibbitClient {
        let region = self.region();
        match &self.endpoints.ribbit_base {
            Some(base) => RibbitClient::with_base(self.api_http(), region, base.clone()),
            None => RibbitClient::new(self.api_http(), region),
        }
    }

    pub(crate) fn catalog_client(&self) -> CatalogClient {
        let region = self.region();
        match (&self.endpoints.ribbit_base, &self.endpoints.cdn_base) {
            (Some(ribbit), Some(cdn)) => CatalogClient::with_bases(
                self.api_http(),
                region,
                ribbit.clone(),
                vec![cdn.clone()],
            ),
            (Some(ribbit), None) => {
                CatalogClient::with_bases(self.api_http(), region, ribbit.clone(), Vec::new())
            }
            _ => CatalogClient::new(self.api_http(), region),
        }
    }

    pub(crate) fn account_client(&self) -> AccountClient {
        match &self.endpoints.account_base {
            Some(base) => AccountClient::with_base(self.account_http(), base.clone()),
            None => AccountClient::new(self.account_http()),
        }
    }

    pub(crate) fn record(&self, app_name: &str) -> Option<InstalledRecord> {
        let key = app_name.to_ascii_lowercase();
        let state = self.state.read();
        state
            .installed
            .get(&key)
            .or_else(|| state.installed.get(app_name))
            .cloned()
    }

    pub(crate) fn require_record(&self, app_name: &str) -> Result<InstalledRecord> {
        self.record(app_name)
            .with_context(|| format!("{app_name} is not installed"))
    }

    pub(crate) async fn update_installed(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, InstalledRecord>),
    ) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        let mut installed = self.state.read().installed.clone();
        change(&mut installed);
        let layout = self.layout.clone();
        let snapshot = installed.clone();
        store_helpers::blocking_try(move || records::save_installed(&layout, &snapshot)).await?;
        {
            let mut state = self.state.write();
            state.installed = installed;
            state.recompose();
        }
        self.bus.emit(Event::LibraryChanged(Runner::BattleNet));
        Ok(())
    }

    pub(crate) fn bump_auth_generation(&self) -> u64 {
        self.auth_generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) fn current_auth_generation(&self) -> u64 {
        self.auth_generation.load(Ordering::Acquire)
    }

    /// Adopt every installed Battle.net game recorded inside a Wine or Proton
    /// prefix (`drive_c/ProgramData/Battle.net/Agent/product.db` or classic
    /// Diablo II folders) and return how many entries were added or updated.
    pub async fn adopt_prefix(&self, prefix: &Path) -> Result<usize> {
        self.adopt_wine_prefix(prefix).await
    }

    pub(crate) fn wine_prefixes_to_scan(&self) -> Vec<PathBuf> {
        let mut prefixes = Vec::new();
        let mut push_unique = |path: PathBuf| {
            if !path.as_os_str().is_empty() && !prefixes.contains(&path) {
                prefixes.push(path);
            }
        };
        for p in &self.endpoints.extra_wine_prefixes {
            push_unique(p.clone());
        }
        for rec in self.state.read().installed.values() {
            if let Some(prefix) = rec.store_prefix.as_deref().map(str::trim)
                && !prefix.is_empty()
            {
                let path = PathBuf::from(prefix);
                if path.is_dir() {
                    push_unique(path);
                }
            }
        }
        if !self.endpoints.skip_host_scan {
            let bnet_prefix = (self.settings)().wine_prefixes_root().join("Battle.net");
            if bnet_prefix.is_dir() {
                push_unique(bnet_prefix);
            }
            if let Some(launcher_prefix) = self.configured_launchers_bnet_prefix()
                && launcher_prefix.is_dir()
            {
                push_unique(launcher_prefix);
            }
            if self.host() == HostPlatform::Linux
                && let Some(home) = std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            {
                for ext_prefix in prefixes::discover_external_wine_prefixes(&home) {
                    push_unique(ext_prefix);
                }
            }
        }
        prefixes
    }

    /// Read any Battle.net prefix configured in `store-launchers` (`launchers.json`)
    /// so enabling native Battle.net smoothly adopts prefixes previously set up
    /// there (including Heroic/Lutris/custom Wine prefixes).
    pub(crate) fn configured_launchers_bnet_prefix(&self) -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(parent) = self.layout.config.parent() {
            candidates.push(parent.join("launchers").join("launchers.json"));
        }
        if let Some(paths) = Paths::try_get() {
            let global = paths
                .store_config_dir(Runner::Launchers)
                .join("launchers.json");
            if !candidates.contains(&global) {
                candidates.push(global);
            }
        }
        candidates
            .iter()
            .find_map(|file| prefixes::read_launchers_bnet_prefix(file))
    }
}

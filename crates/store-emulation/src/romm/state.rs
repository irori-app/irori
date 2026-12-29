//! Sealed credential storage, persistent catalog state, and in-memory status
//! snapshots for RomM.
//!
//! Credentials live exclusively in `<config_dir>/romm-auth.json` via
//! `irori-secrets` and are never written to `<config_dir>/romm.json` or logs.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;
use irori_romm_api::{Client, ClientConfig, TlsMode, validate_server_url};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::RomEntry;
use crate::romm::save_state::RommSaveSyncFile;

/// Sealed RomM credentials stored via `irori_secrets` in `romm-auth.json`.
///
/// `Debug` always redacts `api_token`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RommAuth {
    pub server_url: String,
    pub api_token: String,
    #[serde(default)]
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_cert_sha256: Option<String>,
    #[serde(default)]
    pub allow_insecure_remote: bool,
}

impl fmt::Debug for RommAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RommAuth")
            .field("server_url", &self.server_url)
            .field("api_token", &"<redacted>")
            .field("username", &self.username)
            .field("pinned_cert_sha256", &self.pinned_cert_sha256)
            .field("allow_insecure_remote", &self.allow_insecure_remote)
            .finish()
    }
}

/// Parameters passed to [`crate::EmulationStore::connect_romm`].
///
/// `Debug` always redacts `api_token`.
#[derive(Clone, Default)]
pub struct RommConnectInput {
    pub server_url: String,
    pub api_token: String,
    pub pinned_cert_sha256: Option<String>,
    pub allow_insecure_remote: bool,
}

impl fmt::Debug for RommConnectInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RommConnectInput")
            .field("server_url", &self.server_url)
            .field("api_token", &"<redacted>")
            .field("pinned_cert_sha256", &self.pinned_cert_sha256)
            .field("allow_insecure_remote", &self.allow_insecure_remote)
            .finish()
    }
}

/// User-editable per-platform RomM sync and system mapping configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RommPlatformConfig {
    pub platform_id: u64,
    pub slug: String,
    pub name: String,
    pub rom_count: u64,
    pub enabled: bool,
    /// Mapped Irori `system.id` from `assets/engines/systems.json`, or `None`
    /// when unmapped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_id: Option<String>,
    /// Folder where this platform's downloads go as-is (no `<system>/`
    /// subfolder appended), or `None` to use the global RomM download folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_folder: Option<String>,
    /// Unpack single `.zip` downloads into a folder named after the game.
    /// Off by default: many emulators read `.zip` ROMs directly.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_extract: bool,
}

/// Non-secret RomM catalog and sync state persisted in `<config_dir>/romm.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct RommCatalogFile {
    pub platforms: Vec<RommPlatformConfig>,
    pub entries: Vec<RomEntry>,
    pub excluded_ids: BTreeSet<u64>,
    /// Entries the user removed from the library, kept so the removed-games
    /// list can show their title and platform. `excluded_ids` stays the
    /// source of truth: catalogs saved before this field only have the IDs,
    /// and a sync fills in the ones it can still find on the server.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub excluded_entries: Vec<RomEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// In-memory RomM status snapshot for UI views (zero blocking I/O).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommStatusSnapshot {
    pub connected: bool,
    pub server_url: String,
    pub username: String,
    pub pinned_cert_sha256: Option<String>,
    pub allow_insecure_remote: bool,
    pub platforms: Vec<RommPlatformConfig>,
    pub synced_games: usize,
    pub installed_games: usize,
    pub excluded_count: usize,
    pub last_synced_at: Option<String>,
    pub last_error: Option<String>,
    pub syncing: bool,
    pub device_id: Option<String>,
    pub device_name: String,
    pub pending_save_uploads: usize,
    pub save_sync_scope_error: bool,
}

/// One RomM game the user removed from the library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommExcludedGame {
    pub rom_id: u64,
    /// `None` when only the ID is known (removed before Irori kept the entry,
    /// and not seen by a sync since).
    pub title: Option<String>,
    pub platform_name: Option<String>,
}

/// Summary returned by [`crate::EmulationStore::sync_romm`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommSyncReport {
    pub platforms: usize,
    pub games: usize,
    pub added: usize,
    pub removed: usize,
}

/// Runtime RomM state held inside [`crate::EmulationStore`].
pub struct RommState {
    pub(crate) auth_file: PathBuf,
    pub(crate) catalog_file: PathBuf,
    pub(crate) save_sync_file: PathBuf,
    pub(crate) covers_dir: PathBuf,
    pub(crate) auth: RwLock<Option<RommAuth>>,
    pub(crate) catalog: RwLock<RommCatalogFile>,
    pub(crate) save_sync: RwLock<RommSaveSyncFile>,
    pub(crate) sync_lock: tokio::sync::Mutex<()>,
    pub(crate) save_sync_lock: tokio::sync::Mutex<()>,
    pub(crate) syncing: AtomicBool,
    pub(crate) epoch: AtomicU64,
}

impl RommState {
    pub(crate) fn new(config_dir: &Path, cache_dir: &Path) -> Self {
        Self {
            auth_file: config_dir.join("romm-auth.json"),
            catalog_file: config_dir.join("romm.json"),
            save_sync_file: config_dir.join("romm-save-sync.json"),
            covers_dir: cache_dir.join("romm").join("covers"),
            auth: RwLock::new(None),
            catalog: RwLock::new(RommCatalogFile::default()),
            save_sync: RwLock::new(RommSaveSyncFile::default()),
            sync_lock: tokio::sync::Mutex::new(()),
            save_sync_lock: tokio::sync::Mutex::new(()),
            syncing: AtomicBool::new(false),
            epoch: AtomicU64::new(0),
        }
    }

    /// Load sealed credentials, cached catalog, and save-sync state from disk
    /// without touching the network.
    pub(crate) async fn load_from_disk(&self) {
        let auth_path = self.auth_file.clone();
        let catalog_path = self.catalog_file.clone();
        let save_sync_path = self.save_sync_file.clone();
        let loaded = irori_core::task::spawn_blocking(move || {
            let auth = match irori_secrets::read_json::<RommAuth>(&auth_path) {
                Ok(auth) => auth,
                Err(err) => {
                    tracing::warn!("reading RomM credentials: {err:#}");
                    None
                }
            };
            let catalog: RommCatalogFile = json_store::read_or_default(&catalog_path);
            let save_sync: RommSaveSyncFile = json_store::read_or_default(&save_sync_path);
            (auth, catalog, save_sync)
        })
        .await;
        match loaded {
            Ok((auth, catalog, save_sync)) => {
                *self.auth.write() = auth;
                *self.catalog.write() = catalog;
                *self.save_sync.write() = save_sync;
            }
            Err(err) => tracing::warn!("loading RomM state stopped: {err:#}"),
        }
    }

    /// Expanded download folder configured for RomM platform `platform_id`.
    pub(crate) fn platform_download_folder(&self, platform_id: u64) -> Option<PathBuf> {
        let catalog = self.catalog.read();
        let folder = catalog
            .platforms
            .iter()
            .find(|p| p.platform_id == platform_id)?
            .download_folder
            .as_deref()?
            .trim();
        (!folder.is_empty()).then(|| irori_core::paths::expand_home(folder))
    }

    /// Whether RomM platform `platform_id` unpacks single `.zip` downloads.
    pub(crate) fn platform_auto_extract(&self, platform_id: u64) -> bool {
        self.catalog
            .read()
            .platforms
            .iter()
            .any(|p| p.platform_id == platform_id && p.auto_extract)
    }

    /// Whether RomM credentials are currently loaded in memory.
    pub(crate) fn is_connected(&self) -> bool {
        self.auth.read().is_some()
    }

    /// Build a pure in-memory status snapshot (never blocks on disk or network).
    pub(crate) fn status(&self) -> RommStatusSnapshot {
        let auth = self.auth.read().clone();
        let catalog = self.catalog.read();
        let save_sync = self.save_sync.read();
        let visible = filter_visible(&catalog);
        let installed_games = visible
            .iter()
            .filter(|e| e.romm.as_ref().is_some_and(|r| r.installed))
            .count();
        RommStatusSnapshot {
            connected: auth.is_some(),
            server_url: auth
                .as_ref()
                .map(|a| a.server_url.clone())
                .unwrap_or_default(),
            username: auth
                .as_ref()
                .map(|a| a.username.clone())
                .unwrap_or_default(),
            pinned_cert_sha256: auth.as_ref().and_then(|a| a.pinned_cert_sha256.clone()),
            allow_insecure_remote: auth.as_ref().is_some_and(|a| a.allow_insecure_remote),
            platforms: catalog.platforms.clone(),
            synced_games: visible.len(),
            installed_games,
            excluded_count: catalog.excluded_ids.len(),
            last_synced_at: catalog.last_synced_at.clone(),
            last_error: catalog.last_error.clone(),
            syncing: self.syncing.load(Ordering::Relaxed),
            device_id: save_sync.device_id.clone(),
            device_name: save_sync.device_name.clone(),
            pending_save_uploads: save_sync.pending_upload_count(),
            save_sync_scope_error: save_sync.scope_error,
        }
    }

    /// Entries currently visible in the library (excludes uninstalled entries
    /// whose platform was disabled or unmapped, while keeping installed entries
    /// accessible).
    pub(crate) fn visible_entries(&self) -> Vec<RomEntry> {
        let catalog = self.catalog.read();
        filter_visible(&catalog)
    }

    /// Removed games, identified ones first by platform then title, followed
    /// by the ones only known by ID.
    pub(crate) fn excluded_games(&self) -> Vec<RommExcludedGame> {
        let catalog = self.catalog.read();
        let known: HashMap<u64, &RomEntry> = catalog
            .excluded_entries
            .iter()
            .filter_map(|e| e.romm.as_ref().map(|m| (m.rom_id, e)))
            .collect();
        let mut games: Vec<RommExcludedGame> = catalog
            .excluded_ids
            .iter()
            .map(|&rom_id| match known.get(&rom_id) {
                Some(entry) => RommExcludedGame {
                    rom_id,
                    title: Some(entry.title.clone()),
                    platform_name: entry
                        .romm
                        .as_ref()
                        .map(|m| m.platform_name.clone())
                        .filter(|name| !name.trim().is_empty()),
                },
                None => RommExcludedGame {
                    rom_id,
                    ..Default::default()
                },
            })
            .collect();
        games.sort_by_cached_key(|g| {
            (
                g.title.is_none(),
                g.platform_name.is_none(),
                g.platform_name.as_deref().map(str::to_lowercase),
                g.title.as_deref().map(str::to_lowercase),
                g.rom_id,
            )
        });
        games
    }

    /// Look up one RomM entry by `app_name`.
    pub(crate) fn entry(&self, app_name: &str) -> Option<RomEntry> {
        let catalog = self.catalog.read();
        catalog
            .entries
            .iter()
            .find(|e| e.app_name == app_name)
            .cloned()
    }

    /// Construct a configured [`irori_romm_api::Client`] from the stored auth,
    /// injecting `irori_core_io::net::resolver()`.
    pub(crate) fn build_client(&self) -> Result<Client> {
        let auth = self.auth.read().clone().context("RomM is not connected")?;
        build_client_from_parts(
            &auth.server_url,
            &auth.api_token,
            auth.pinned_cert_sha256.as_deref(),
            auth.allow_insecure_remote,
        )
    }

    /// Persist `save_sync` atomically to `<config_dir>/romm-save-sync.json`,
    /// serialized under `save_sync_lock` so concurrent syncs cannot reorder writes.
    pub(crate) async fn save_save_sync(&self) -> Result<()> {
        let _guard = self.save_sync_lock.lock().await;
        let snapshot = self.save_sync.read().clone();
        let path = self.save_sync_file.clone();
        irori_core::task::spawn_blocking(move || json_store::write(&path, &snapshot))
            .await
            .context("saving RomM save sync state stopped")?
            .context("Could not save the RomM save sync state")
    }

    /// Persist `catalog` atomically to `<config_dir>/romm.json`.
    pub(crate) async fn save_catalog(&self) -> Result<()> {
        let snapshot = self.catalog.read().clone();
        let path = self.catalog_file.clone();
        irori_core::task::spawn_blocking(move || json_store::write(&path, &snapshot))
            .await
            .context("saving RomM catalog stopped")?
            .context("Could not save the RomM catalog")
    }

    /// Seal and persist `auth` atomically to `<config_dir>/romm-auth.json`.
    pub(crate) async fn save_auth(&self, auth: &RommAuth) -> Result<()> {
        let saved = auth.clone();
        let path = self.auth_file.clone();
        irori_core::task::spawn_blocking(move || irori_secrets::write_json(&path, &saved))
            .await
            .context("saving RomM credentials stopped")?
            .context("Could not save the RomM credentials")
    }

    /// Delete `<config_dir>/romm-auth.json`, ignoring `NotFound`.
    pub(crate) async fn remove_auth_file(&self) -> Result<()> {
        let path = self.auth_file.clone();
        irori_core::task::spawn_blocking(move || match std::fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        })
        .await
        .context("removing RomM credentials stopped")?
        .context("Could not remove the RomM credentials")
    }
}

/// Build an [`irori_romm_api::Client`] preserving typed [`irori_romm_api::RommError`]
/// values in the returned `anyhow::Error` chain.
pub(crate) fn build_client_from_parts(
    server_url: &str,
    api_token: &str,
    pinned_cert_sha256: Option<&str>,
    allow_insecure_remote: bool,
) -> Result<Client> {
    let normalized = validate_server_url(server_url, allow_insecure_remote)?;
    let tls_mode = match pinned_cert_sha256
        .map(str::trim)
        .filter(|pin| !pin.is_empty())
    {
        Some(pin) => TlsMode::Pinned {
            expected_sha256: Some(pin.to_string()),
        },
        None => TlsMode::System,
    };
    let config = ClientConfig::new(normalized, api_token.trim())
        .with_tls_mode(tls_mode)
        .with_dns_resolver(irori_core_io::net::resolver());
    let client = Client::new(config)?;
    Ok(client)
}

/// Reject empty API tokens before contacting the server.
pub(crate) fn ensure_non_empty_token(token: &str) -> Result<&str> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        bail!(irori_romm_api::RommError::InvalidConfig(
            "API token cannot be empty".into()
        ));
    }
    Ok(trimmed)
}

fn filter_visible(catalog: &RommCatalogFile) -> Vec<RomEntry> {
    if catalog.entries.is_empty() {
        return Vec::new();
    }
    let enabled_platforms: HashMap<u64, bool> = catalog
        .platforms
        .iter()
        .map(|p| (p.platform_id, p.enabled && p.system_id.is_some()))
        .collect();
    catalog
        .entries
        .iter()
        .filter(|entry| {
            let Some(meta) = entry.romm.as_ref() else {
                return false;
            };
            if catalog.excluded_ids.contains(&meta.rom_id) {
                return false;
            }
            if meta.installed {
                return true;
            }
            enabled_platforms
                .get(&meta.platform_id)
                .copied()
                .unwrap_or(true)
        })
        .cloned()
        .collect()
}

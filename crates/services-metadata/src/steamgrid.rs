//! Personal SteamGridDB API key for artwork search, kept in
//! `<config>/steamgriddb.json` through `irori_secrets` and never persisted in
//! `settings.json` or logged.
//!
//! Legacy keys saved in `AppSettings::legacy_steam_grid_db_api_key` by earlier builds
//! are migrated transparently on first load and removed from `settings.json`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result};
use irori_core::{Event, ExtraInfo, GameId, GameInfo, Paths};
use irori_extras::steamgrid::{self, ApiKey, AutoLookup, Endpoints, NeededArt};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

use crate::MetadataService;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SteamGridSecret {
    api_key: String,
}

#[derive(Default)]
pub(crate) struct SteamGridState {
    /// Serialises secret file reads, migrations, and writes.
    io: tokio::sync::Mutex<()>,
    /// `None` until loaded from disk; then the validated key (if any).
    /// Readable without blocking on the GPUI UI thread.
    cached: RwLock<Option<Option<ApiKey>>>,
    /// Overridable API base for offline tests.
    endpoints: Mutex<Endpoints>,
    custom_endpoint: AtomicBool,
}

impl SteamGridState {
    pub(crate) fn clear_cache(&self) {
        *self.cached.write() = None;
    }
}

fn secret_file() -> PathBuf {
    Paths::get().config.join("steamgriddb.json")
}

impl MetadataService {
    /// Load and return the saved SteamGridDB API key, migrating any legacy key
    /// stored in `settings.json` into `irori_secrets`.
    async fn steamgrid_api_key(&self) -> Option<ApiKey> {
        if let Some(loaded) = self.steamgrid.cached.read().clone() {
            return loaded;
        }
        let _io = self.steamgrid.io.lock().await;
        if let Some(loaded) = self.steamgrid.cached.read().clone() {
            return loaded;
        }

        let from_vault = irori_core::task::spawn_blocking(|| {
            irori_secrets::load::<SteamGridSecret>(&secret_file())
        })
        .await
        .ok()
        .flatten()
        .and_then(|s| ApiKey::new(&s.api_key));

        let resolved = if let Some(key) = from_vault {
            // Clear any leftover legacy copy from settings.json.
            if !self.settings.app().legacy_steam_grid_db_api_key.is_empty() {
                self.settings
                    .update_app(|s| s.legacy_steam_grid_db_api_key.clear());
            }
            Some(key)
        } else {
            let legacy_raw = self
                .settings
                .app()
                .legacy_steam_grid_db_api_key
                .trim()
                .to_string();
            if let Some(key) = ApiKey::new(&legacy_raw) {
                let to_save = SteamGridSecret {
                    api_key: legacy_raw,
                };
                match irori_core::task::spawn_blocking(move || {
                    irori_secrets::write_json(&secret_file(), &to_save)
                })
                .await
                {
                    Ok(Ok(())) => {
                        self.settings
                            .update_app(|s| s.legacy_steam_grid_db_api_key.clear());
                    }
                    Ok(Err(e)) => {
                        tracing::warn!("migrating SteamGridDB API key to secrets: {e:#}");
                    }
                    Err(e) => {
                        tracing::warn!("migrating SteamGridDB API key task stopped: {e:#}");
                    }
                }
                Some(key)
            } else {
                None
            }
        };

        *self.steamgrid.cached.write() = Some(resolved.clone());
        resolved
    }

    /// Preload the SteamGridDB key in the background only when a secret file
    /// or legacy key already exists, avoiding unnecessary keyring prompts on
    /// fresh setups.
    pub async fn preload_steamgrid_key(&self) {
        let has_legacy = !self
            .settings
            .app()
            .legacy_steam_grid_db_api_key
            .trim()
            .is_empty();
        let has_file = irori_core::task::spawn_blocking(|| secret_file().exists())
            .await
            .unwrap_or(false);
        if has_legacy || has_file {
            let _ = self.steamgrid_api_key().await;
            self.bus.emit(Event::SettingsChanged);
        }
    }

    /// Non-blocking UI accessor for the SteamGridDB API key. Falls back to any
    /// unmigrated legacy `AppSettings` key until background preload completes.
    pub fn cached_steamgrid_api_key(&self) -> Option<ApiKey> {
        match self.steamgrid.cached.read().as_ref() {
            Some(loaded) => loaded.clone(),
            None => ApiKey::new(&self.settings.app().legacy_steam_grid_db_api_key),
        }
    }

    /// Whether a SteamGridDB API key is currently saved (non-blocking).
    pub fn steamgrid_key_saved_cached(&self) -> bool {
        self.cached_steamgrid_api_key().is_some()
    }

    /// Save a personal SteamGridDB API key in `irori_secrets`, or remove it
    /// when `key` is `None` or blank.
    pub async fn set_steamgrid_api_key(&self, key: Option<String>) -> Result<()> {
        let _io = self.steamgrid.io.lock().await;
        let cleaned = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        let next = match cleaned {
            Some(raw) => {
                let Some(validated) = ApiKey::new(&raw) else {
                    anyhow::bail!(
                        "Heroic's encrypted SteamGridDB key cannot be reused directly; paste the plain key from SteamGridDB"
                    );
                };
                let to_save = SteamGridSecret { api_key: raw };
                irori_core::task::spawn_blocking(move || {
                    irori_secrets::write_json(&secret_file(), &to_save)
                })
                .await
                .context("saving SteamGridDB API key stopped")?
                .context("Could not save the SteamGridDB API key")?;
                Some(validated)
            }
            None => {
                irori_core::task::spawn_blocking(|| match std::fs::remove_file(secret_file()) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                })
                .await
                .context("removing SteamGridDB API key stopped")?
                .context("Could not remove the SteamGridDB API key")?;
                None
            }
        };
        if !self.settings.app().legacy_steam_grid_db_api_key.is_empty() {
            self.settings
                .update_app(|s| s.legacy_steam_grid_db_api_key.clear());
        }
        *self.steamgrid.cached.write() = Some(next);
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Talk to another server than SteamGridDB's (tests).
    #[cfg(test)]
    pub(crate) fn set_steamgrid_endpoints(&self, endpoints: Endpoints) {
        *self.steamgrid.endpoints.lock() = endpoints;
        self.steamgrid
            .custom_endpoint
            .store(true, Ordering::Release);
    }

    /// Seed the in-memory SteamGridDB key cache for offline tests without
    /// touching the process-shared secrets file.
    #[cfg(test)]
    pub(crate) fn set_test_steamgrid_key(&self, key: Option<ApiKey>) {
        *self.steamgrid.cached.write() = Some(key);
    }

    fn steamgrid_auto_lookup(&self, game: &GameInfo) -> AutoLookup {
        AutoLookup {
            runner: game.runner(),
            app_name: game.app_name.clone(),
            title: game.title.clone(),
            release_year: self
                .library()
                .release_date(game)
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok()),
            steam_app_id: self.steam_links.linked(game).app_id(),
        }
    }

    /// Forget cached automatic SteamGridDB game-ID resolution for `game`.
    pub(crate) async fn forget_steamgrid_auto(&self, game: &GameInfo) {
        steamgrid::forget_auto(
            &steamgrid::auto_cache_dir(),
            &self.steamgrid_auto_lookup(game),
        )
        .await;
    }

    /// Fill only missing artwork slots in `info` when the user has saved their
    /// own personal SteamGridDB API key. Never overwrites existing store or
    /// user artwork.
    pub(crate) async fn fill_missing_art_from_steamgrid(&self, id: &GameId, info: &mut ExtraInfo) {
        self.fill_steamgrid_slots(id, None, info).await;
    }

    /// Fill the requested artwork slots in `info` from SteamGridDB when the
    /// user has saved their own personal API key, skipping slots that were
    /// explicitly cleared or customized by the user.
    pub(crate) async fn fill_art_from_steamgrid(
        &self,
        id: &GameId,
        requested: NeededArt,
        info: &mut ExtraInfo,
    ) {
        if !requested.any() {
            return;
        }
        self.fill_steamgrid_slots(id, Some(requested), info).await;
    }

    async fn fill_steamgrid_slots(
        &self,
        id: &GameId,
        requested: Option<NeededArt>,
        info: &mut ExtraInfo,
    ) {
        if self.isolated && !self.steamgrid.custom_endpoint.load(Ordering::Acquire) {
            return;
        }
        let Some(key) = self.steamgrid_api_key().await else {
            return;
        };
        let Some(game) = self.game(id) else {
            return;
        };
        let overrides = self.userdata.snapshot().overrides.get(&id.key()).cloned();
        let ov = overrides.as_ref();
        let allow = |slot: irori_core::ArtSlotKind, custom: bool| {
            !custom && ov.is_none_or(|o| !o.cleared_art.contains(&slot))
        };
        let needed = NeededArt {
            cover: allow(
                irori_core::ArtSlotKind::Cover,
                ov.is_some_and(|o| o.art_cover.is_some()),
            ) && info.art_cover.is_none()
                && requested.map_or(game.art_cover.is_none(), |r| r.cover),
            square: allow(
                irori_core::ArtSlotKind::Square,
                ov.is_some_and(|o| o.art_square.is_some()),
            ) && info.art_square.is_none()
                && requested.map_or(game.art_square.is_none(), |r| r.square),
            wide: allow(
                irori_core::ArtSlotKind::Wide,
                ov.is_some_and(|o| o.art_wide.is_some()),
            ) && info.art_wide.is_none()
                && requested.map_or(game.art_wide.is_none(), |r| r.wide),
            background: allow(
                irori_core::ArtSlotKind::Background,
                ov.is_some_and(|o| o.art_background.is_some()),
            ) && info.art_background.is_none()
                && requested.map_or(game.art_background.is_none(), |r| r.background),
            logo: allow(
                irori_core::ArtSlotKind::Logo,
                ov.is_some_and(|o| o.art_logo.is_some()),
            ) && info.art_logo.is_none()
                && requested.map_or(game.art_logo.is_none(), |r| r.logo),
            icon: allow(
                irori_core::ArtSlotKind::Icon,
                ov.is_some_and(|o| o.art_icon.is_some()),
            ) && info.art_icon.is_none()
                && requested.map_or(game.art_icon.is_none(), |r| r.icon),
        };
        if !needed.any() {
            return;
        }
        let endpoints = self.steamgrid.endpoints.lock().clone();
        let lookup = self.steamgrid_auto_lookup(&game);
        if let Err(e) = steamgrid::resolve_missing_art(
            &endpoints,
            &steamgrid::auto_cache_dir(),
            &key,
            &lookup,
            needed,
            info,
        )
        .await
        {
            tracing::debug!("SteamGridDB auto art lookup for {}: {e:#}", id.key());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn saves_migrates_and_clears_steamgrid_key_in_secrets() {
        crate::tests::isolate_paths();
        let backend = crate::MetadataService::start_for_tests(|_, _| Vec::new()).unwrap();

        // Clean slate before this test (shared process Paths).
        backend.set_steamgrid_api_key(None).await.unwrap();
        assert!(!backend.steamgrid_key_saved_cached());

        // Saving writes only to secrets, never to settings.json.
        backend
            .set_steamgrid_api_key(Some("  sgdb-test-secret-123  ".into()))
            .await
            .unwrap();
        assert_eq!(
            backend.cached_steamgrid_api_key(),
            ApiKey::new("sgdb-test-secret-123")
        );
        assert!(
            backend
                .settings
                .app()
                .legacy_steam_grid_db_api_key
                .is_empty()
        );
        assert!(secret_file().is_file());

        // Heroic's safeStorage-encrypted key is rejected cleanly.
        assert!(
            backend
                .set_steamgrid_api_key(Some("sgdb:v1:encrypted".into()))
                .await
                .is_err()
        );

        // Removing clears the secret file.
        backend.set_steamgrid_api_key(None).await.unwrap();
        assert!(!secret_file().exists());
        assert!(!backend.steamgrid_key_saved_cached());

        // Legacy key in settings.json migrates automatically into secrets.
        backend
            .settings
            .update_app(|s| s.legacy_steam_grid_db_api_key = "legacy-sgdb-key".into());
        *backend.steamgrid.cached.write() = None;
        assert_eq!(
            backend.steamgrid_api_key().await,
            ApiKey::new("legacy-sgdb-key")
        );
        assert!(
            backend
                .settings
                .app()
                .legacy_steam_grid_db_api_key
                .is_empty()
        );
        assert!(secret_file().is_file());

        // Cleanup.
        backend.set_steamgrid_api_key(None).await.unwrap();
    }
}

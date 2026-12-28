//! Optional cloud debrid API keys (`Real-Debrid`, `TorBox`, `AllDebrid`), kept
//! in `<config>/debrid.json` through `irori_secrets` and never persisted in
//! `settings.json` or logged.
//!
//! Preloaded off the UI thread at startup strictly when `<config>/debrid.json`
//! already exists, avoiding OS keyring prompts and making zero network calls
//! at startup.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use irori_core::{CancellationToken, Event, Paths};
use irori_settings_schema::DebridProvider;
use irori_web_downloads::debrid::{DebridAccountInfo, DebridClient, validate_api_key};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::Backend;

#[derive(Default, Serialize, Deserialize)]
struct DebridSecrets {
    #[serde(default)]
    keys: BTreeMap<String, String>,
}

#[derive(Default)]
pub(crate) struct DebridState {
    /// Serialises secret file reads and writes.
    io: tokio::sync::Mutex<()>,
    /// Whether the file has been loaded from disk at least once.
    loaded: RwLock<bool>,
    /// Providers that currently have a valid API key saved in `irori_secrets`
    /// (readable without blocking on the GPUI UI thread).
    saved: RwLock<HashSet<DebridProvider>>,
    /// Session-local cached account tier info populated only when the user
    /// explicitly clicks Verify / Verify & save.
    accounts: RwLock<HashMap<DebridProvider, DebridAccountInfo>>,
    /// Optional test-only API base URL override for deterministic offline tests.
    #[cfg(test)]
    base_url_override: RwLock<Option<String>>,
}

impl DebridState {
    pub(crate) fn clear_cache(&self) {
        *self.loaded.write() = false;
        self.saved.write().clear();
        self.accounts.write().clear();
    }
}

fn secret_file() -> PathBuf {
    Paths::get().config.join("debrid.json")
}

impl Backend {
    /// Preload saved debrid key presence off the UI thread strictly when
    /// `<config>/debrid.json` already exists on disk (zero keyring prompt on
    /// fresh setups, zero startup network calls).
    pub(crate) async fn preload_debrid_keys(&self) {
        let has_file = irori_core::task::spawn_blocking(|| secret_file().exists())
            .await
            .unwrap_or(false);
        if has_file {
            let _ = self.load_debrid_saved_set().await;
            self.bus.emit(Event::SettingsChanged);
        } else {
            *self.debrid.loaded.write() = true;
        }
    }

    async fn load_debrid_saved_set(&self) -> HashSet<DebridProvider> {
        let _io = self.debrid.io.lock().await;
        let secrets = irori_core::task::spawn_blocking(|| {
            irori_secrets::load::<DebridSecrets>(&secret_file())
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default();

        let mut set = HashSet::new();
        for provider in DebridProvider::PROVIDERS {
            if let Some(raw) = secrets.keys.get(provider.id())
                && validate_api_key(raw).is_ok()
            {
                set.insert(provider);
            }
        }
        *self.debrid.saved.write() = set.clone();
        *self.debrid.loaded.write() = true;
        set
    }

    /// Whether an API key is saved for `provider` (non-blocking UI accessor).
    pub fn debrid_key_saved_cached(&self, provider: DebridProvider) -> bool {
        provider.is_active() && self.debrid.saved.read().contains(&provider)
    }

    /// Last verified account summary for `provider` in this session (non-blocking).
    pub fn debrid_account_cached(&self, provider: DebridProvider) -> Option<DebridAccountInfo> {
        self.debrid.accounts.read().get(&provider).cloned()
    }

    /// Active cloud debrid provider when enabled in settings and backed by a
    /// saved API key (non-blocking UI accessor).
    pub fn active_debrid_provider_cached(&self) -> Option<DebridProvider> {
        let provider = self.settings.app().web_downloads.debrid_provider;
        (provider.is_active() && self.debrid_key_saved_cached(provider)).then_some(provider)
    }

    /// Read the decrypted API key for `provider` from `irori_secrets` off the UI thread.
    pub(crate) async fn load_debrid_api_key(
        &self,
        provider: DebridProvider,
    ) -> Result<Option<String>> {
        if !provider.is_active() {
            return Ok(None);
        }
        let _io = self.debrid.io.lock().await;
        let secrets = irori_core::task::spawn_blocking(|| {
            irori_secrets::read_json::<DebridSecrets>(&secret_file())
        })
        .await
        .context("reading debrid secret stopped")??
        .unwrap_or_default();

        let key = secrets
            .keys
            .get(provider.id())
            .and_then(|raw| validate_api_key(raw).ok());
        {
            let mut saved = self.debrid.saved.write();
            if key.is_some() {
                saved.insert(provider);
            } else {
                saved.remove(&provider);
            }
        }
        *self.debrid.loaded.write() = true;
        Ok(key)
    }

    /// Build a [`DebridClient`] for `provider` using the provided key (or test override).
    pub(crate) fn build_debrid_client(
        &self,
        provider: DebridProvider,
        api_key: String,
    ) -> Result<DebridClient> {
        #[cfg(test)]
        if let Some(base) = self.debrid.base_url_override.read().clone() {
            return Ok(DebridClient::with_base_url(provider, api_key, base)?
                .with_poll_interval(std::time::Duration::from_millis(5)));
        }
        DebridClient::new(provider, api_key)
    }

    /// Set a test-only base URL override for debrid HTTP requests.
    #[cfg(test)]
    pub(crate) fn set_debrid_base_url_for_test(&self, base_url: Option<String>) {
        *self.debrid.base_url_override.write() = base_url;
    }

    /// Verify a candidate or already-saved API key against `provider`. When
    /// `new_key` is `Some`, persists the key in `irori_secrets` only after
    /// verification succeeds.
    pub async fn verify_and_save_debrid_key(
        &self,
        provider: DebridProvider,
        new_key: Option<String>,
    ) -> Result<DebridAccountInfo> {
        if !provider.is_active() {
            bail!("Select a cloud debrid provider first");
        }
        self.ensure_online()?;

        let (key_to_verify, persist) = match new_key
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
        {
            Some(raw) => (validate_api_key(&raw)?, true),
            None => {
                let saved = self.load_debrid_api_key(provider).await?.with_context(|| {
                    format!("No API key is saved for {}", provider.display_name())
                })?;
                (saved, false)
            }
        };

        let client = self.build_debrid_client(provider, key_to_verify.clone())?;
        let cancel = CancellationToken::new();
        let info = client.verify_account(&cancel).await?;

        if persist {
            self.write_debrid_key(provider, Some(key_to_verify)).await?;
        }
        self.debrid.accounts.write().insert(provider, info.clone());
        self.bus.emit(Event::SettingsChanged);
        Ok(info)
    }

    /// Remove the saved API key for `provider` from `irori_secrets`.
    pub async fn remove_debrid_key(&self, provider: DebridProvider) -> Result<()> {
        if !provider.is_active() {
            return Ok(());
        }
        self.write_debrid_key(provider, None).await?;
        self.debrid.accounts.write().remove(&provider);
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Store or remove a key directly in `<config>/debrid.json` without verifying
    /// (used internally after verification and by offline tests).
    pub(crate) async fn write_debrid_key(
        &self,
        provider: DebridProvider,
        key: Option<String>,
    ) -> Result<()> {
        let _io = self.debrid.io.lock().await;
        let provider_id = provider.id().to_string();
        let cleaned = match key {
            Some(raw) => Some(validate_api_key(&raw)?),
            None => None,
        };
        let is_saved = cleaned.is_some();

        irori_core::task::spawn_blocking(move || -> Result<()> {
            let path = secret_file();
            let mut secrets = irori_secrets::load::<DebridSecrets>(&path).unwrap_or_default();
            match cleaned {
                Some(valid) => {
                    secrets.keys.insert(provider_id, valid);
                    irori_secrets::write_json(&path, &secrets)
                        .context("Could not save cloud debrid API key")?;
                }
                None => {
                    secrets.keys.remove(&provider_id);
                    if secrets.keys.is_empty() {
                        match std::fs::remove_file(&path) {
                            Ok(()) => {}
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                            Err(err) => {
                                return Err(err).context("Could not remove debrid secret file");
                            }
                        }
                    } else {
                        irori_secrets::write_json(&path, &secrets)
                            .context("Could not update cloud debrid API keys")?;
                    }
                }
            }
            Ok(())
        })
        .await
        .context("updating debrid secret stopped")??;

        {
            let mut saved = self.debrid.saved.write();
            if is_saved {
                saved.insert(provider);
            } else {
                saved.remove(&provider);
            }
        }
        *self.debrid.loaded.write() = true;
        Ok(())
    }
}

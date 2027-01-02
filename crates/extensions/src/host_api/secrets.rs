//! Mediated `host.secrets.*` storage isolated strictly per `(ext_id, slot_id)`
//! and encrypted at rest via `irori-secrets`.
//!
//! For multi-account store extensions, `secrets.json` lives inside
//! `SlotDirs.config` so `MultiAccountStore::remove_slot_dirs` wipes it
//! automatically on account logout.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::ExtensionStorageLayout;
use crate::ext_host::WorkerKey;

/// Maximum secret key length in bytes.
pub const MAX_SECRET_KEY_BYTES: usize = 128;
/// Maximum secret value length in bytes (64 KiB).
pub const MAX_SECRET_VALUE_BYTES: usize = 64 * 1024;
/// Maximum distinct secret entries per `(ext_id, slot_id)`.
pub const MAX_SECRET_ENTRIES: usize = 64;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SecretEnvelope {
    ext_id: String,
    slot_id: String,
    #[serde(default)]
    entries: BTreeMap<String, String>,
}

/// Per-`(ext_id, slot_id)` secret vault backed by `irori-secrets`.
pub struct SecretsStore {
    layout: Arc<ExtensionStorageLayout>,
    io_lock: Mutex<()>,
}

impl SecretsStore {
    pub fn new(layout: Arc<ExtensionStorageLayout>) -> Self {
        Self {
            layout,
            io_lock: Mutex::new(()),
        }
    }

    /// Return the on-disk path of `secrets.json` for `worker`.
    pub fn secrets_path(&self, worker: &WorkerKey) -> PathBuf {
        self.layout.secrets_path(worker)
    }

    /// Read a secret value for `(worker.ext_id, worker.slot_id)`.
    pub fn get(&self, worker: &WorkerKey, key: &str) -> Result<Option<String>> {
        validate_secret_key(key)?;
        let _guard = self.io_lock.lock();
        let envelope = self.read_envelope(worker)?;
        Ok(envelope.entries.get(key).cloned())
    }

    /// Store or update a secret value for `(worker.ext_id, worker.slot_id)`.
    pub fn set(&self, worker: &WorkerKey, key: &str, value: &str) -> Result<()> {
        validate_secret_key(key)?;
        if value.len() > MAX_SECRET_VALUE_BYTES {
            bail!("host.secrets value exceeds {MAX_SECRET_VALUE_BYTES} byte limit");
        }
        let _guard = self.io_lock.lock();
        let mut envelope = self.read_envelope(worker)?;
        if !envelope.entries.contains_key(key) && envelope.entries.len() >= MAX_SECRET_ENTRIES {
            bail!("host.secrets entry limit ({MAX_SECRET_ENTRIES}) reached for slot");
        }
        envelope.entries.insert(key.to_owned(), value.to_owned());
        self.write_envelope(worker, &envelope)
    }

    /// Delete a secret key for `(worker.ext_id, worker.slot_id)`.
    pub fn delete(&self, worker: &WorkerKey, key: &str) -> Result<bool> {
        validate_secret_key(key)?;
        let _guard = self.io_lock.lock();
        let mut envelope = self.read_envelope(worker)?;
        let removed = envelope.entries.remove(key).is_some();
        if removed {
            self.write_envelope(worker, &envelope)?;
        }
        Ok(removed)
    }

    /// True when `key` exists for `(worker.ext_id, worker.slot_id)`.
    pub fn has(&self, worker: &WorkerKey, key: &str) -> Result<bool> {
        validate_secret_key(key)?;
        let _guard = self.io_lock.lock();
        let envelope = self.read_envelope(worker)?;
        Ok(envelope.entries.contains_key(key))
    }

    /// List sorted secret key names for `(worker.ext_id, worker.slot_id)`.
    /// Never returns secret values.
    pub fn list_keys(&self, worker: &WorkerKey) -> Result<Vec<String>> {
        let _guard = self.io_lock.lock();
        let envelope = self.read_envelope(worker)?;
        Ok(envelope.entries.into_keys().collect())
    }

    fn read_envelope(&self, worker: &WorkerKey) -> Result<SecretEnvelope> {
        let path = self.layout.secrets_path(worker);
        let loaded: Option<SecretEnvelope> = irori_secrets::read_json(&path)
            .with_context(|| format!("read extension secrets for {}", worker.ext_id))?;
        let Some(env) = loaded else {
            return Ok(SecretEnvelope {
                ext_id: worker.ext_id.clone(),
                slot_id: worker.slot_id.clone(),
                entries: BTreeMap::new(),
            });
        };
        if env.ext_id != worker.ext_id || env.slot_id != worker.slot_id {
            bail!(
                "secrets envelope isolation mismatch (expected {}/{})",
                worker.ext_id,
                worker.slot_id
            );
        }
        Ok(env)
    }

    fn write_envelope(&self, worker: &WorkerKey, envelope: &SecretEnvelope) -> Result<()> {
        let path = self.layout.secrets_path(worker);
        if let Some(parent) = path.parent() {
            super::kv::ensure_private_dir(parent)?;
        }
        irori_secrets::write_json(&path, envelope)
            .with_context(|| format!("write extension secrets for {}", worker.ext_id))
    }
}

fn validate_secret_key(key: &str) -> Result<()> {
    if key.is_empty() {
        bail!("host.secrets key must not be empty");
    }
    if key.len() > MAX_SECRET_KEY_BYTES {
        bail!("host.secrets key exceeds {MAX_SECRET_KEY_BYTES} byte limit");
    }
    Ok(())
}

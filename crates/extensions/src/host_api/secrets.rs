//! Mediated `host.secrets.*` storage isolated per `(ext_id, slot_id)` via `irori-secrets`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::ExtensionStorageLayout;
use crate::ext_host::WorkerKey;

pub const MAX_SECRET_KEY_BYTES: usize = 128;
pub const MAX_SECRET_VALUE_BYTES: usize = 64 * 1024;
pub const MAX_SECRET_ENTRIES: usize = 64;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SecretEnvelope {
    ext_id: String,
    slot_id: String,
    #[serde(default)]
    entries: BTreeMap<String, String>,
}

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

    pub fn secrets_path(&self, worker: &WorkerKey) -> PathBuf {
        self.layout.secrets_path(worker)
    }

    pub fn get(&self, worker: &WorkerKey, key: &str) -> Result<Option<String>> {
        validate_secret_key(key)?;
        let _guard = self.io_lock.lock();
        Ok(self.read_envelope(worker)?.entries.get(key).cloned())
    }

    pub fn set(&self, worker: &WorkerKey, key: &str, value: &str) -> Result<()> {
        validate_secret_key(key)?;
        if value.len() > MAX_SECRET_VALUE_BYTES {
            bail!("host.secrets value exceeds {MAX_SECRET_VALUE_BYTES} byte limit");
        }
        let _guard = self.io_lock.lock();
        let mut env = self.read_envelope(worker)?;
        if !env.entries.contains_key(key) && env.entries.len() >= MAX_SECRET_ENTRIES {
            bail!("host.secrets entry limit ({MAX_SECRET_ENTRIES}) reached for slot");
        }
        env.entries.insert(key.to_owned(), value.to_owned());
        self.write_envelope(worker, &env)
    }

    pub fn delete(&self, worker: &WorkerKey, key: &str) -> Result<bool> {
        validate_secret_key(key)?;
        let _guard = self.io_lock.lock();
        let mut env = self.read_envelope(worker)?;
        let removed = env.entries.remove(key).is_some();
        if removed {
            self.write_envelope(worker, &env)?;
        }
        Ok(removed)
    }

    pub fn has(&self, worker: &WorkerKey, key: &str) -> Result<bool> {
        validate_secret_key(key)?;
        let _guard = self.io_lock.lock();
        Ok(self.read_envelope(worker)?.entries.contains_key(key))
    }

    pub fn list_keys(&self, worker: &WorkerKey) -> Result<Vec<String>> {
        let _guard = self.io_lock.lock();
        Ok(self.read_envelope(worker)?.entries.into_keys().collect())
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

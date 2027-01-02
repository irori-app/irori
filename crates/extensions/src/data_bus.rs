//! Zero-wake [`PublishedDataStore`] for extension-published global and per-game
//! data (`host.data.{set,set_game,set_many,publish_list,read}`), with optional
//! `sync: true` atomic disk persistence and `expose: true` + `semver::VersionReq`
//! inter-extension reads.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, ensure};
use irori_core::paths::sanitize;
use irori_core_io::json_store;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use irori_addon_options::{
    DataScope, DataValueType, MAX_DATA_ENTRY_BYTES, MAX_DECLARED_DATA_KEYS, MAX_GAME_LIST_LEN,
    PublishedDataKeySpec, validate_data_specs,
};

use crate::host_api::ExtensionStorageLayout;

pub const MAX_GAME_VALUES_PER_EXT: usize = 100_000;
pub const MAX_SET_MANY_VALUES: usize = 20_000;
pub const MAX_GAME_KEY_LEN: usize = 256;
pub const MAX_READ_GAME_KEYS: usize = 500;

pub(crate) fn permits_peer_spec(
    specs: &[String],
    target_id: &str,
    target_version: Option<&str>,
) -> bool {
    specs.iter().any(|raw| {
        let (id, req) = raw
            .split_once('@')
            .map_or((raw.as_str(), None), |(i, r)| (i, Some(r)));
        id == target_id
            && match (req, target_version) {
                (None, _) => true,
                (Some(r), Some(v)) => version_matches_req(v, r),
                (Some(_), None) => false,
            }
    })
}

pub(crate) fn version_matches_req(version: &str, req_str: &str) -> bool {
    let Ok(ver) = semver::Version::parse(version) else {
        return false;
    };
    let normalized = if req_str.bytes().all(|b| b.is_ascii_digit()) {
        format!("^{req_str}.0.0")
    } else {
        req_str.to_owned()
    };
    semver::VersionReq::parse(&normalized).is_ok_and(|req| req.matches(&ver))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedExtData {
    #[serde(default)]
    global: BTreeMap<String, Value>,
    #[serde(default)]
    game: BTreeMap<String, BTreeMap<String, Value>>,
}

#[derive(Debug, Clone, Default)]
struct ExtBucket {
    version: Option<String>,
    specs: BTreeMap<String, PublishedDataKeySpec>,
    global: BTreeMap<String, Value>,
    game: BTreeMap<String, BTreeMap<String, Value>>,
    total_game_values: usize,
}

#[derive(Debug, Clone)]
pub struct PublishedDataChange {
    pub ext_id: String,
    pub version: Option<String>,
    pub keys: Vec<String>,
    pub game_keys: Vec<String>,
}

pub type DataChangeCallback = Arc<dyn Fn(PublishedDataChange) + Send + Sync>;

/// In-memory + optional atomic-disk published data store for O(1) zero-wake reads.
pub struct PublishedDataStore {
    layout: Arc<ExtensionStorageLayout>,
    buckets: RwLock<BTreeMap<String, ExtBucket>>,
    epoch: AtomicU64,
    on_change: RwLock<Option<DataChangeCallback>>,
}

impl PublishedDataStore {
    pub fn new(layout: Arc<ExtensionStorageLayout>) -> Self {
        Self {
            layout,
            buckets: RwLock::new(BTreeMap::new()),
            epoch: AtomicU64::new(0),
            on_change: RwLock::new(None),
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    pub fn set_on_change(&self, cb: DataChangeCallback) {
        *self.on_change.write() = Some(cb);
    }

    pub fn version_of(&self, ext_id: &str) -> Option<String> {
        self.buckets.read().get(ext_id)?.version.clone()
    }

    fn sync_path(&self, ext_id: &str) -> PathBuf {
        self.layout
            .extensions_config_dir()
            .join(sanitize(ext_id))
            .join("published_data.json")
    }

    /// Register declared specs and manifest version for `ext_id`, hydrating persisted `sync: true` keys.
    pub fn register_specs(&self, ext_id: &str, version: &str, specs: &[PublishedDataKeySpec]) {
        let mut buckets = self.buckets.write();
        let bucket = buckets.entry(ext_id.to_owned()).or_default();
        bucket.version = Some(version.to_owned());
        bucket.specs = specs.iter().map(|s| (s.key.clone(), s.clone())).collect();
        if !specs.iter().any(|s| s.sync) {
            return;
        }
        let Ok(Some(saved)) = json_store::read::<PersistedExtData>(&self.sync_path(ext_id)) else {
            return;
        };
        for (k, v) in saved.global {
            if let Some(spec) = bucket.specs.get(&k)
                && spec.sync
                && spec.scope == DataScope::Global
                && spec.validate_value(&v).is_ok()
            {
                bucket.global.insert(k, v);
            }
        }
        for (k, map) in saved.game {
            let Some(spec) = bucket.specs.get(&k).cloned() else {
                continue;
            };
            if !spec.sync || spec.scope != DataScope::Game {
                continue;
            }
            for (gk, v) in map {
                if valid_game_key(&gk)
                    && spec.validate_value(&v).is_ok()
                    && bucket.total_game_values < MAX_GAME_VALUES_PER_EXT
                    && bucket
                        .game
                        .entry(k.clone())
                        .or_default()
                        .insert(gk, v)
                        .is_none()
                {
                    bucket.total_game_values += 1;
                }
            }
        }
    }

    pub fn read_global(&self, ext_id: &str, key: &str) -> Option<Value> {
        self.buckets.read().get(ext_id)?.global.get(key).cloned()
    }

    pub fn read_game(&self, ext_id: &str, key: &str, game_key: &str) -> Option<Value> {
        self.buckets
            .read()
            .get(ext_id)?
            .game
            .get(key)?
            .get(game_key)
            .cloned()
    }

    pub fn read_game_map(&self, ext_id: &str, key: &str) -> BTreeMap<String, Value> {
        self.buckets
            .read()
            .get(ext_id)
            .and_then(|b| b.game.get(key))
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_global(
        &self,
        ext_id: &str,
        specs: &[PublishedDataKeySpec],
        key: &str,
        value: Value,
    ) -> Result<bool> {
        let spec = find_spec(specs, key, DataScope::Global)?;
        spec.validate_value(&value)?;
        let (changed, to_persist, ver) = {
            let mut buckets = self.buckets.write();
            let b = buckets.entry(ext_id.to_owned()).or_default();
            ensure_specs_loaded(b, specs);
            let changed = if value.is_null() {
                b.global.remove(key).is_some()
            } else if b.global.get(key) == Some(&value) {
                false
            } else {
                b.global.insert(key.to_owned(), value);
                true
            };
            let persist = (changed && spec.sync).then(|| extract_sync_snapshot(b));
            (changed, persist, b.version.clone())
        };
        if changed {
            self.finish_mutation(ext_id, ver, vec![key.to_owned()], Vec::new(), to_persist)?;
        }
        Ok(changed)
    }

    pub fn publish_list(
        &self,
        ext_id: &str,
        specs: &[PublishedDataKeySpec],
        key: &str,
        items: Vec<Value>,
    ) -> Result<bool> {
        ensure!(
            items.len() <= MAX_GAME_LIST_LEN,
            "publish_list exceeds {MAX_GAME_LIST_LEN} items"
        );
        let spec = find_spec(specs, key, DataScope::Global)?;
        ensure!(
            spec.value_type == DataValueType::List,
            "data key '{key}' is not declared with type 'list'"
        );
        self.set_global(ext_id, specs, key, Value::Array(items))
    }

    pub fn set_game(
        &self,
        ext_id: &str,
        specs: &[PublishedDataKeySpec],
        key: &str,
        game_key: &str,
        value: Value,
    ) -> Result<bool> {
        ensure!(valid_game_key(game_key), "invalid game key");
        let spec = find_spec(specs, key, DataScope::Game)?;
        spec.validate_value(&value)?;
        let (changed, to_persist, ver) = {
            let mut buckets = self.buckets.write();
            let b = buckets.entry(ext_id.to_owned()).or_default();
            ensure_specs_loaded(b, specs);
            let changed = apply_game_entry(b, key, game_key, value)?;
            let persist = (changed && spec.sync).then(|| extract_sync_snapshot(b));
            (changed, persist, b.version.clone())
        };
        if changed {
            self.finish_mutation(
                ext_id,
                ver,
                vec![key.to_owned()],
                vec![game_key.to_owned()],
                to_persist,
            )?;
        }
        Ok(changed)
    }

    pub fn set_games_batch(
        &self,
        ext_id: &str,
        specs: &[PublishedDataKeySpec],
        key: &str,
        entries: BTreeMap<String, Value>,
        replace: bool,
    ) -> Result<usize> {
        ensure!(
            entries.len() <= MAX_SET_MANY_VALUES,
            "set_many exceeds {MAX_SET_MANY_VALUES} entries"
        );
        let spec = find_spec(specs, key, DataScope::Game)?;
        for (gk, val) in &entries {
            ensure!(valid_game_key(gk), "invalid game key '{gk}'");
            spec.validate_value(val)?;
        }
        let (changed_games, to_persist, ver) = {
            let mut buckets = self.buckets.write();
            let b = buckets.entry(ext_id.to_owned()).or_default();
            ensure_specs_loaded(b, specs);
            let existing_key_count = b.game.get(key).map_or(0, BTreeMap::len);
            let non_null_incoming = entries.values().filter(|v| !v.is_null()).count();
            let projected = if replace {
                b.total_game_values
                    .saturating_sub(existing_key_count)
                    .saturating_add(non_null_incoming)
            } else {
                let existing = b.game.get(key);
                let net_adds = entries
                    .iter()
                    .filter(|(gk, v)| !v.is_null() && existing.is_none_or(|m| !m.contains_key(*gk)))
                    .count();
                b.total_game_values.saturating_add(net_adds)
            };
            ensure!(
                projected <= MAX_GAME_VALUES_PER_EXT,
                "extension game data cap ({MAX_GAME_VALUES_PER_EXT}) exceeded"
            );

            let mut changed = Vec::new();
            if replace && let Some(prev) = b.game.get_mut(key) {
                let stale: Vec<String> = prev
                    .keys()
                    .filter(|k| !entries.contains_key(*k))
                    .cloned()
                    .collect();
                for gk in stale {
                    if prev.remove(&gk).is_some() {
                        b.total_game_values = b.total_game_values.saturating_sub(1);
                        changed.push(gk);
                    }
                }
            }
            for (gk, val) in entries {
                if apply_game_entry(b, key, &gk, val)? {
                    changed.push(gk);
                }
            }
            let persist = (!changed.is_empty() && spec.sync).then(|| extract_sync_snapshot(b));
            (changed, persist, b.version.clone())
        };
        let count = changed_games.len();
        if count > 0 {
            self.finish_mutation(ext_id, ver, vec![key.to_owned()], changed_games, to_persist)?;
        }
        Ok(count)
    }

    pub fn read_exposed(
        &self,
        target_ext: &str,
        key: &str,
        game_key: Option<&str>,
        game_keys: Option<&[String]>,
    ) -> Result<Value> {
        let buckets = self.buckets.read();
        let Some(b) = buckets.get(target_ext) else {
            return Ok(Value::Null);
        };
        let Some(spec) = b.specs.get(key) else {
            return Ok(Value::Null);
        };
        ensure!(
            spec.expose,
            "data key '{key}' is not exposed by '{target_ext}'"
        );
        match spec.scope {
            DataScope::Global => Ok(b.global.get(key).cloned().unwrap_or(Value::Null)),
            DataScope::Game => {
                let map = b.game.get(key);
                if let Some(gk) = game_key {
                    return Ok(map.and_then(|m| m.get(gk)).cloned().unwrap_or(Value::Null));
                }
                let mut out = serde_json::Map::new();
                if let Some(keys) = game_keys {
                    ensure!(
                        keys.len() <= MAX_READ_GAME_KEYS,
                        "host.data.read accepts at most {MAX_READ_GAME_KEYS} games"
                    );
                    if let Some(m) = map {
                        for gk in keys {
                            if let Some(val) = m.get(gk) {
                                out.insert(gk.clone(), val.clone());
                            }
                        }
                    }
                } else if let Some(m) = map {
                    for (gk, val) in m.iter().take(MAX_READ_GAME_KEYS) {
                        out.insert(gk.clone(), val.clone());
                    }
                }
                Ok(Value::Object(out))
            }
        }
    }

    pub fn clear_extension(&self, ext_id: &str, remove_disk: bool) {
        if self.buckets.write().remove(ext_id).is_some() {
            self.epoch.fetch_add(1, Ordering::AcqRel);
        }
        if remove_disk {
            let path = self.sync_path(ext_id);
            if path.is_file()
                && let Err(err) = std::fs::remove_file(&path)
            {
                tracing::warn!(ext_id, path = %path.display(), "failed removing published_data.json: {err}");
            }
        }
    }

    fn finish_mutation(
        &self,
        ext_id: &str,
        version: Option<String>,
        keys: Vec<String>,
        game_keys: Vec<String>,
        to_persist: Option<PersistedExtData>,
    ) -> Result<()> {
        if let Some(snapshot) = to_persist {
            let path = self.sync_path(ext_id);
            json_store::write(&path, &snapshot)
                .with_context(|| format!("persist {}", path.display()))?;
        }
        self.epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(cb) = self.on_change.read().clone() {
            cb(PublishedDataChange {
                ext_id: ext_id.to_owned(),
                version,
                keys,
                game_keys,
            });
        }
        Ok(())
    }
}

fn find_spec<'a>(
    specs: &'a [PublishedDataKeySpec],
    key: &str,
    scope: DataScope,
) -> Result<&'a PublishedDataKeySpec> {
    let spec = specs
        .iter()
        .find(|s| s.key == key)
        .with_context(|| format!("undeclared data key '{key}'"))?;
    ensure!(spec.scope == scope, "data key '{key}' has wrong scope");
    Ok(spec)
}

fn ensure_specs_loaded(b: &mut ExtBucket, specs: &[PublishedDataKeySpec]) {
    if b.specs.is_empty() {
        b.specs = specs.iter().map(|s| (s.key.clone(), s.clone())).collect();
    }
}

fn apply_game_entry(b: &mut ExtBucket, key: &str, game_key: &str, value: Value) -> Result<bool> {
    if value.is_null() {
        let removed = b
            .game
            .get_mut(key)
            .is_some_and(|m| m.remove(game_key).is_some());
        if removed {
            b.total_game_values = b.total_game_values.saturating_sub(1);
        }
        return Ok(removed);
    }
    if b.game.get(key).and_then(|m| m.get(game_key)).is_none() {
        ensure!(
            b.total_game_values < MAX_GAME_VALUES_PER_EXT,
            "extension game data cap ({MAX_GAME_VALUES_PER_EXT}) exceeded"
        );
    }
    let map = b.game.entry(key.to_owned()).or_default();
    if map.get(game_key) == Some(&value) {
        return Ok(false);
    }
    if map.insert(game_key.to_owned(), value).is_none() {
        b.total_game_values += 1;
    }
    Ok(true)
}

fn extract_sync_snapshot(b: &ExtBucket) -> PersistedExtData {
    PersistedExtData {
        global: b
            .global
            .iter()
            .filter(|(k, _)| b.specs.get(*k).is_some_and(|s| s.sync))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        game: b
            .game
            .iter()
            .filter(|(k, _)| b.specs.get(*k).is_some_and(|s| s.sync))
            .map(|(k, m)| (k.clone(), m.clone()))
            .collect(),
    }
}

fn valid_game_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_GAME_KEY_LEN
        && !key.chars().any(char::is_control)
        && key.contains(':')
}

#[cfg(test)]
#[path = "data_bus_tests.rs"]
mod tests;

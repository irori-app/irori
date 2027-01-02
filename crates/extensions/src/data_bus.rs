//! Zero-wake typed published data store (`host.data.*`) for native UI,
//! `composition.version: 2` scenes (`ext.<id>.<key>`), and authorized peer
//! extensions.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::paths::sanitize;
use irori_core_io::json_store;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use irori_addon_options::{
    DataScope, DataValueType, MAX_DATA_ENTRY_BYTES, MAX_DECLARED_DATA_KEYS, MAX_GAME_LIST_LEN,
    PublishedDataKeySpec, validate_data_specs,
};

use crate::host_api::ExtensionStorageLayout;

pub const MAX_CARD_BADGES_PER_GAME: usize = 3;
pub const MAX_GAME_VALUES_PER_EXT: usize = 100_000;
pub const MAX_SET_MANY_VALUES: usize = 20_000;
pub const MAX_GAME_KEY_LEN: usize = 256;
pub const MAX_READ_GAME_KEYS: usize = 500;

/// Check if `specs` (entries like `ext_id`, `ext_id@1`, `ext_id@^1.2`) permits
/// accessing `target_id` (optionally verifying `target_version` via semver).
pub(crate) fn permits_peer_spec(
    specs: &[String],
    target_id: &str,
    target_version: Option<&str>,
) -> bool {
    for raw in specs {
        let (id, req) = match raw.split_once('@') {
            Some((id, req)) => (id, Some(req)),
            None => (raw.as_str(), None),
        };
        if id != target_id {
            continue;
        }
        let Some(req_str) = req else {
            return true;
        };
        let Some(ver_str) = target_version else {
            return true;
        };
        if version_matches_req(ver_str, req_str) {
            return true;
        }
    }
    false
}

/// Evaluate `version` against a semver requirement (`1`, `^1.2`, `>=1.0.0`, etc.).
pub(crate) fn version_matches_req(version: &str, req_str: &str) -> bool {
    let Ok(ver) = semver::Version::parse(version) else {
        return false;
    };
    let normalized = if req_str.bytes().all(|b| b.is_ascii_digit()) {
        format!("^{req_str}.0.0")
    } else {
        req_str.to_owned()
    };
    semver::VersionReq::parse(&normalized)
        .map(|req| req.matches(&ver))
        .unwrap_or(false)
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
    specs: BTreeMap<String, PublishedDataKeySpec>,
    global: BTreeMap<String, Value>,
    /// `key -> (game_key -> value)`
    game: BTreeMap<String, BTreeMap<String, Value>>,
    total_game_values: usize,
}

/// Change notification fired when published data actually mutates.
#[derive(Debug, Clone)]
pub struct PublishedDataChange {
    pub ext_id: String,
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

    fn sync_path(&self, ext_id: &str) -> PathBuf {
        self.layout
            .extensions_config_dir()
            .join(sanitize(ext_id))
            .join("published_data.json")
    }

    /// Register declared data specs for `ext_id` and hydrate any persisted
    /// `sync: true` keys from disk without spawning a worker.
    pub fn register_specs(&self, ext_id: &str, specs: &[PublishedDataKeySpec]) {
        let mut buckets = self.buckets.write();
        let bucket = buckets.entry(ext_id.to_owned()).or_default();
        bucket.specs = specs.iter().cloned().map(|s| (s.key.clone(), s)).collect();
        let has_sync = specs.iter().any(|s| s.sync);
        if has_sync && bucket.global.is_empty() && bucket.game.is_empty() {
            let path = self.sync_path(ext_id);
            if let Ok(Some(persisted)) = json_store::read::<PersistedExtData>(&path) {
                for (k, v) in persisted.global {
                    if let Some(spec) = bucket.specs.get(&k)
                        && spec.sync
                        && spec.scope == DataScope::Global
                        && spec.validate_value(&v).is_ok()
                    {
                        bucket.global.insert(k, v);
                    }
                }
                for (k, map) in persisted.game {
                    if let Some(spec) = bucket.specs.get(&k)
                        && spec.sync
                        && spec.scope == DataScope::Game
                    {
                        let mut valid_map = BTreeMap::new();
                        for (gk, v) in map {
                            if valid_game_key(&gk)
                                && spec.validate_value(&v).is_ok()
                                && bucket.total_game_values < MAX_GAME_VALUES_PER_EXT
                            {
                                valid_map.insert(gk, v);
                                bucket.total_game_values += 1;
                            }
                        }
                        if !valid_map.is_empty() {
                            bucket.game.insert(k, valid_map);
                        }
                    }
                }
            }
        }
    }

    /// Read a global scalar/list value in O(1) without waking any worker.
    pub fn read_global(&self, ext_id: &str, key: &str) -> Option<Value> {
        self.buckets
            .read()
            .get(ext_id)
            .and_then(|b| b.global.get(key))
            .cloned()
    }

    /// Read a per-game value in O(1) without waking any worker.
    pub fn read_game(&self, ext_id: &str, key: &str, game_key: &str) -> Option<Value> {
        self.buckets
            .read()
            .get(ext_id)
            .and_then(|b| b.game.get(key))
            .and_then(|m| m.get(game_key))
            .cloned()
    }

    /// List exposed keys for `ext_id` (used by `host.ext.capabilities`).
    pub fn exposed_keys(&self, ext_id: &str) -> Vec<Value> {
        self.buckets
            .read()
            .get(ext_id)
            .map(|b| {
                b.specs
                    .values()
                    .filter(|s| s.expose)
                    .map(|s| {
                        json!({
                            "key": s.key,
                            "scope": s.scope,
                            "type": s.value_type,
                            "sync": s.sync,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Set a global key (`host.data.set`). No-op writes do not bump epoch or notify.
    pub fn set_global(
        &self,
        ext_id: &str,
        specs: &[PublishedDataKeySpec],
        key: &str,
        value: Value,
    ) -> Result<bool> {
        let spec = find_spec(specs, key, DataScope::Global)?;
        spec.validate_value(&value)?;
        let (changed, to_persist) = {
            let mut buckets = self.buckets.write();
            let bucket = buckets.entry(ext_id.to_owned()).or_default();
            ensure_specs_loaded(bucket, specs);
            let changed = if value.is_null() {
                bucket.global.remove(key).is_some()
            } else if bucket.global.get(key) == Some(&value) {
                false
            } else {
                bucket.global.insert(key.to_owned(), value);
                true
            };
            let persist = (changed && spec.sync).then(|| extract_sync_snapshot(bucket));
            (changed, persist)
        };
        if changed {
            self.finish_mutation(ext_id, vec![key.to_owned()], Vec::new(), to_persist)?;
        }
        Ok(changed)
    }

    /// Publish a global list (`host.data.publish_list`).
    pub fn publish_list(
        &self,
        ext_id: &str,
        specs: &[PublishedDataKeySpec],
        key: &str,
        items: Vec<Value>,
    ) -> Result<bool> {
        ensure!(
            items.len() <= MAX_GAME_LIST_LEN,
            "published list exceeds {MAX_GAME_LIST_LEN} items"
        );
        let spec = find_spec(specs, key, DataScope::Global)?;
        ensure!(
            spec.value_type == DataValueType::List,
            "data key '{key}' is not declared with type 'list'"
        );
        self.set_global(ext_id, specs, key, Value::Array(items))
    }

    /// Set a single game-scoped key (`host.data.set_game`).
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
        let (changed, to_persist) = {
            let mut buckets = self.buckets.write();
            let bucket = buckets.entry(ext_id.to_owned()).or_default();
            ensure_specs_loaded(bucket, specs);
            let changed = apply_game_entry(bucket, key, game_key, value)?;
            let persist = (changed && spec.sync).then(|| extract_sync_snapshot(bucket));
            (changed, persist)
        };
        if changed {
            self.finish_mutation(
                ext_id,
                vec![key.to_owned()],
                vec![game_key.to_owned()],
                to_persist,
            )?;
        }
        Ok(changed)
    }

    /// Transactional all-or-nothing batch write (`host.data.set_many`, up to 20,000 values).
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
        let (changed_games, to_persist) = {
            let mut buckets = self.buckets.write();
            let bucket = buckets.entry(ext_id.to_owned()).or_default();
            ensure_specs_loaded(bucket, specs);
            let existing_len = bucket.game.get(key).map_or(0, BTreeMap::len);
            let new_non_null = entries.values().filter(|v| !v.is_null()).count();
            let projected_total = if replace {
                bucket
                    .total_game_values
                    .saturating_sub(existing_len)
                    .saturating_add(new_non_null)
            } else {
                let added = entries
                    .iter()
                    .filter(|(gk, v)| {
                        !v.is_null()
                            && !bucket
                                .game
                                .get(key)
                                .is_some_and(|m| m.contains_key(gk.as_str()))
                    })
                    .count();
                bucket.total_game_values.saturating_add(added)
            };
            ensure!(
                projected_total <= MAX_GAME_VALUES_PER_EXT,
                "extension game data cap ({MAX_GAME_VALUES_PER_EXT}) exceeded"
            );

            let mut changed_games = Vec::new();
            if replace {
                let old_map = bucket.game.remove(key).unwrap_or_default();
                bucket.total_game_values = bucket.total_game_values.saturating_sub(old_map.len());
                let mut next_map = BTreeMap::new();
                for (gk, val) in entries {
                    if !val.is_null() {
                        if old_map.get(&gk) != Some(&val) {
                            changed_games.push(gk.clone());
                        }
                        next_map.insert(gk, val);
                    }
                }
                for old_k in old_map.keys() {
                    if !next_map.contains_key(old_k) {
                        changed_games.push(old_k.clone());
                    }
                }
                bucket.total_game_values += next_map.len();
                if !next_map.is_empty() {
                    bucket.game.insert(key.to_owned(), next_map);
                }
            } else {
                for (gk, val) in entries {
                    if apply_game_entry(bucket, key, &gk, val)? {
                        changed_games.push(gk);
                    }
                }
            }
            let persist =
                (!changed_games.is_empty() && spec.sync).then(|| extract_sync_snapshot(bucket));
            (changed_games, persist)
        };
        let count = changed_games.len();
        if count > 0 {
            self.finish_mutation(ext_id, vec![key.to_owned()], changed_games, to_persist)?;
        }
        Ok(count)
    }

    /// Zero-wake peer read (`host.data.read`). Requires caller authorization
    /// and target key `expose: true`, with `game_keys <= 500`.
    pub fn read_for_peer(
        &self,
        target_ext_id: &str,
        key: &str,
        game_key: Option<&str>,
        game_keys: Option<&[String]>,
    ) -> Result<Value> {
        if let Some(list) = game_keys {
            ensure!(
                list.len() <= MAX_READ_GAME_KEYS,
                "data.read game_keys exceeds {MAX_READ_GAME_KEYS} items"
            );
        }
        let buckets = self.buckets.read();
        let Some(bucket) = buckets.get(target_ext_id) else {
            return Ok(Value::Null);
        };
        let Some(spec) = bucket.specs.get(key) else {
            bail!("data key '{key}' is not declared by '{target_ext_id}'");
        };
        ensure!(
            spec.expose,
            "data key '{key}' on '{target_ext_id}' is not exposed"
        );
        match spec.scope {
            DataScope::Global => Ok(bucket.global.get(key).cloned().unwrap_or(Value::Null)),
            DataScope::Game => {
                let map = bucket.game.get(key);
                if let Some(gk) = game_key {
                    Ok(map.and_then(|m| m.get(gk)).cloned().unwrap_or(Value::Null))
                } else if let Some(list) = game_keys {
                    let mut out = serde_json::Map::new();
                    for gk in list {
                        if let Some(val) = map.and_then(|m| m.get(gk)) {
                            out.insert(gk.clone(), val.clone());
                        }
                    }
                    Ok(Value::Object(out))
                } else {
                    let mut out = serde_json::Map::new();
                    if let Some(m) = map {
                        for (gk, val) in m.iter().take(MAX_READ_GAME_KEYS) {
                            out.insert(gk.clone(), val.clone());
                        }
                    }
                    Ok(Value::Object(out))
                }
            }
        }
    }

    /// Clear in-memory published data for `ext_id` (and delete synced file on uninstall).
    pub fn clear_extension(&self, ext_id: &str, remove_disk: bool) {
        if self.buckets.write().remove(ext_id).is_some() {
            self.epoch.fetch_add(1, Ordering::AcqRel);
        }
        if remove_disk {
            let path = self.sync_path(ext_id);
            if path.is_file()
                && let Err(err) = std::fs::remove_file(&path)
            {
                tracing::warn!(
                    ext_id,
                    path = %path.display(),
                    "failed removing published_data.json: {err}"
                );
            }
        }
    }

    fn finish_mutation(
        &self,
        ext_id: &str,
        keys: Vec<String>,
        game_keys: Vec<String>,
        to_persist: Option<PersistedExtData>,
    ) -> Result<()> {
        if let Some(snapshot) = to_persist {
            let path = self.sync_path(ext_id);
            json_store::write(&path, &snapshot)
                .with_context(|| format!("persist published data {}", path.display()))?;
        }
        self.epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(cb) = self.on_change.read().clone() {
            cb(PublishedDataChange {
                ext_id: ext_id.to_owned(),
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
    expected_scope: DataScope,
) -> Result<&'a PublishedDataKeySpec> {
    let spec = specs
        .iter()
        .find(|s| s.key == key)
        .with_context(|| format!("data key '{key}' is not declared in manifest.data"))?;
    ensure!(
        spec.scope == expected_scope,
        "data key '{key}' has wrong scope"
    );
    Ok(spec)
}

fn ensure_specs_loaded(bucket: &mut ExtBucket, specs: &[PublishedDataKeySpec]) {
    if bucket.specs.is_empty() {
        bucket.specs = specs.iter().cloned().map(|s| (s.key.clone(), s)).collect();
    }
}

fn apply_game_entry(
    bucket: &mut ExtBucket,
    key: &str,
    game_key: &str,
    value: Value,
) -> Result<bool> {
    if value.is_null() {
        let removed = bucket
            .game
            .get_mut(key)
            .is_some_and(|m| m.remove(game_key).is_some());
        if removed {
            bucket.total_game_values = bucket.total_game_values.saturating_sub(1);
        }
        return Ok(removed);
    }
    let already_present = bucket.game.get(key).and_then(|m| m.get(game_key)).is_some();
    if !already_present {
        ensure!(
            bucket.total_game_values < MAX_GAME_VALUES_PER_EXT,
            "extension game data cap ({MAX_GAME_VALUES_PER_EXT}) exceeded"
        );
    }
    let map = bucket.game.entry(key.to_owned()).or_default();
    if map.get(game_key) == Some(&value) {
        return Ok(false);
    }
    if map.insert(game_key.to_owned(), value).is_none() {
        bucket.total_game_values += 1;
    }
    Ok(true)
}

fn extract_sync_snapshot(bucket: &ExtBucket) -> PersistedExtData {
    let mut out = PersistedExtData::default();
    for (k, v) in &bucket.global {
        if bucket.specs.get(k).is_some_and(|s| s.sync) {
            out.global.insert(k.clone(), v.clone());
        }
    }
    for (k, map) in &bucket.game {
        if bucket.specs.get(k).is_some_and(|s| s.sync) {
            out.game.insert(k.clone(), map.clone());
        }
    }
    out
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

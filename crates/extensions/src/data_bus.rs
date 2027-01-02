//! Zero-wake [`PublishedDataStore`] for extension-published global and per-game data.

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

pub(crate) fn permits_peer_spec(specs: &[String], target: &str, ver: Option<&str>) -> bool {
    specs.iter().any(|raw| {
        let (id, req) = raw
            .split_once('@')
            .map_or((raw.as_str(), None), |(i, r)| (i, Some(r)));
        id == target
            && match (req, ver) {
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
    let norm = if req_str.bytes().all(|b| b.is_ascii_digit()) {
        format!("^{req_str}.0.0")
    } else {
        req_str.to_owned()
    };
    semver::VersionReq::parse(&norm).is_ok_and(|req| req.matches(&ver))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersistedExtData {
    global: BTreeMap<String, Value>,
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
            buckets: RwLock::default(),
            epoch: AtomicU64::new(0),
            on_change: RwLock::default(),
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

    pub fn register_specs(&self, ext_id: &str, version: &str, specs: &[PublishedDataKeySpec]) {
        let mut buckets = self.buckets.write();
        let b = buckets.entry(ext_id.to_owned()).or_default();
        b.version = Some(version.to_owned());
        b.specs = specs.iter().map(|s| (s.key.clone(), s.clone())).collect();
        if !specs.iter().any(|s| s.sync) {
            return;
        }
        let Ok(Some(saved)) = json_store::read::<PersistedExtData>(&self.sync_path(ext_id)) else {
            return;
        };
        for (k, v) in saved.global {
            if b.specs.get(&k).is_some_and(|s| {
                s.sync && s.scope == DataScope::Global && s.validate_value(&v).is_ok()
            }) {
                b.global.insert(k, v);
            }
        }
        for (k, map) in saved.game {
            let Some(spec) = b
                .specs
                .get(&k)
                .filter(|s| s.sync && s.scope == DataScope::Game)
                .cloned()
            else {
                continue;
            };
            for (gk, v) in map {
                if valid_game_key(&gk)
                    && spec.validate_value(&v).is_ok()
                    && let Err(e) = apply_game_entry(b, &k, &gk, v)
                {
                    tracing::debug!(ext_id, "skip restored data entry: {e:#}");
                    break;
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
        let (changed, persist, ver) = {
            let mut buckets = self.buckets.write();
            let b = buckets.entry(ext_id.to_owned()).or_default();
            if b.specs.is_empty() {
                b.specs = specs.iter().map(|s| (s.key.clone(), s.clone())).collect();
            }
            let ch = if value.is_null() {
                b.global.remove(key).is_some()
            } else if b.global.get(key) == Some(&value) {
                false
            } else {
                b.global.insert(key.to_owned(), value);
                true
            };
            (
                ch,
                (ch && spec.sync).then(|| extract_sync_snapshot(b)),
                b.version.clone(),
            )
        };
        if changed {
            self.finish_mutation(ext_id, ver, vec![key.to_owned()], Vec::new(), persist)?;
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
        ensure!(items.len() <= MAX_GAME_LIST_LEN, "publish_list exceeds cap");
        ensure!(
            find_spec(specs, key, DataScope::Global)?.value_type == DataValueType::List,
            "key '{key}' is not list"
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
        Ok(self.set_games_batch(
            ext_id,
            specs,
            key,
            BTreeMap::from([(game_key.to_owned(), value)]),
            false,
        )? > 0)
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
            "set_many exceeds limit"
        );
        let spec = find_spec(specs, key, DataScope::Game)?;
        for (gk, val) in &entries {
            ensure!(valid_game_key(gk), "invalid game key '{gk}'");
            spec.validate_value(val)?;
        }
        let (changed_games, persist, ver) = {
            let mut buckets = self.buckets.write();
            let b = buckets.entry(ext_id.to_owned()).or_default();
            if b.specs.is_empty() {
                b.specs = specs.iter().map(|s| (s.key.clone(), s.clone())).collect();
            }
            let ex = b.game.get(key);
            let projected = if replace {
                b.total_game_values
                    .saturating_sub(ex.map_or(0, BTreeMap::len))
                    .saturating_add(entries.values().filter(|v| !v.is_null()).count())
            } else {
                b.total_game_values.saturating_add(
                    entries
                        .iter()
                        .filter(|(gk, v)| !v.is_null() && ex.is_none_or(|m| !m.contains_key(*gk)))
                        .count(),
                )
            };
            ensure!(
                projected <= MAX_GAME_VALUES_PER_EXT,
                "game data cap exceeded"
            );
            let mut changed = Vec::new();
            if replace && let Some(prev) = b.game.get_mut(key) {
                prev.retain(|gk, _| {
                    let keep = entries.contains_key(gk);
                    if !keep {
                        b.total_game_values = b.total_game_values.saturating_sub(1);
                        changed.push(gk.clone());
                    }
                    keep
                });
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
            self.finish_mutation(ext_id, ver, vec![key.to_owned()], changed_games, persist)?;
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
        ensure!(spec.expose, "data key '{key}' is not exposed");
        if spec.scope == DataScope::Global {
            return Ok(b.global.get(key).cloned().unwrap_or(Value::Null));
        }
        let map = b.game.get(key);
        if let Some(gk) = game_key {
            return Ok(map.and_then(|m| m.get(gk)).cloned().unwrap_or(Value::Null));
        }
        let mut out = serde_json::Map::new();
        if let Some(keys) = game_keys {
            ensure!(keys.len() <= MAX_READ_GAME_KEYS, "read exceeds game cap");
            if let Some(m) = map {
                for gk in keys {
                    if let Some(v) = m.get(gk) {
                        out.insert(gk.clone(), v.clone());
                    }
                }
            }
        } else if let Some(m) = map {
            for (gk, v) in m.iter().take(MAX_READ_GAME_KEYS) {
                out.insert(gk.clone(), v.clone());
            }
        }
        Ok(Value::Object(out))
    }

    pub fn clear_extension(&self, ext_id: &str, remove_disk: bool) {
        if self.buckets.write().remove(ext_id).is_some() {
            self.epoch.fetch_add(1, Ordering::AcqRel);
        }
        if remove_disk {
            let p = self.sync_path(ext_id);
            if p.is_file()
                && let Err(e) = std::fs::remove_file(&p)
            {
                tracing::warn!(ext_id, "remove published_data.json failed: {e}");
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
        if let Some(snap) = to_persist {
            json_store::write(&self.sync_path(ext_id), &snap)?;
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
        .with_context(|| format!("undeclared key '{key}'"))?;
    ensure!(spec.scope == scope, "wrong scope for '{key}'");
    Ok(spec)
}

fn apply_game_entry(b: &mut ExtBucket, key: &str, game_key: &str, value: Value) -> Result<bool> {
    if value.is_null() {
        let rm = b
            .game
            .get_mut(key)
            .is_some_and(|m| m.remove(game_key).is_some());
        if rm {
            b.total_game_values = b.total_game_values.saturating_sub(1);
        }
        return Ok(rm);
    }
    if b.game.get(key).and_then(|m| m.get(game_key)).is_none() {
        ensure!(
            b.total_game_values < MAX_GAME_VALUES_PER_EXT,
            "game data cap exceeded"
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
    let sync = |k: &String| b.specs.get(k).is_some_and(|s| s.sync);
    PersistedExtData {
        global: b
            .global
            .iter()
            .filter(|(k, _)| sync(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        game: b
            .game
            .iter()
            .filter(|(k, _)| sync(k))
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

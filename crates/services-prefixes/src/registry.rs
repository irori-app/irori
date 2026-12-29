//! Persistent registry of managed Wine/Proton prefixes (`config/prefixes.json`)
//! with an in-memory canonical-path and game-default index so
//! `SettingsService::game()` resolves 3-layer inheritance with zero disk I/O.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, InstallPlatform, Paths, Runner, util};
use irori_core_io::json_store;
use irori_services::LibrarySnapshot;
use irori_services::prefixes::resolve;
use irori_settings_schema::settings::{AppSettings, GameSettingsOverrides};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::settings::filter_prefix_overrides;

/// Current schema version of `config/prefixes.json`.
pub const PREFIX_STORE_VERSION: u32 = 1;

/// Reference to a prefix-scoped tool program (mod manager, trainer, save editor).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrefixToolRef {
    /// `GameId::key()` (e.g. `"sideload:abc123"`).
    pub game_id: String,
    /// When `false` (default), hidden from the main library view and shown on
    /// the prefix page instead.
    pub show_in_library: bool,
}

/// One managed Wine/Proton prefix record stored in `config/prefixes.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrefixRecord {
    /// Stable identifier (slug or UUID) used by smart categories and grouping.
    pub id: String,
    /// User-facing display name (e.g. "RPG Modding", "Unreal Engine 5").
    pub name: String,
    /// Canonical prefix directory path on disk.
    pub path: PathBuf,
    /// Prefix-level settings overrides (`winePrefix` and game-identity keys stripped).
    #[serde(default, skip_serializing_if = "is_overrides_empty")]
    pub settings: GameSettingsOverrides,
    /// Tool programs associated with this prefix.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_games: Vec<PrefixToolRef>,
    /// Architecture chosen at creation (`"win64"` or `"win32"`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    /// RFC 3339 creation timestamp.
    #[serde(default)]
    pub created_at: String,
}

fn is_overrides_empty(o: &GameSettingsOverrides) -> bool {
    o.0.is_empty()
}

/// Root document of `config/prefixes.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrefixStore {
    pub version: u32,
    pub prefixes: Vec<PrefixRecord>,
}

impl Default for PrefixStore {
    fn default() -> Self {
        Self {
            version: PREFIX_STORE_VERSION,
            prefixes: Vec::new(),
        }
    }
}

#[derive(Default)]
struct RegistryState {
    records: Vec<PrefixRecord>,
    by_id: HashMap<String, usize>,
    by_canon_path: HashMap<PathBuf, usize>,
    game_default_prefix_map: HashMap<GameId, PathBuf>,
    hidden_tools: HashSet<GameId>,
    defaults_sync_key: (u64, u64, u64),
}

impl RegistryState {
    fn rebuild_indices(&mut self) {
        self.by_id.clear();
        self.by_canon_path.clear();
        self.hidden_tools.clear();
        self.defaults_sync_key = (0, 0, 0);
        for (ix, rec) in self.records.iter().enumerate() {
            if !rec.id.is_empty() {
                self.by_id.insert(rec.id.clone(), ix);
            }
            let canon = normalize_prefix_key(&rec.path);
            self.by_canon_path.insert(canon, ix);
            for tool in &rec.tool_games {
                if !tool.show_in_library
                    && let Some(gid) = parse_game_id_key(&tool.game_id)
                {
                    self.hidden_tools.insert(gid);
                }
            }
        }
    }
}

type IndexCacheKey = (u64, u64, u64, u64);

/// Thread-safe, zero-disk-I/O-on-read in-memory registry of managed prefixes.
pub struct PrefixRegistry {
    file: PathBuf,
    state: RwLock<RegistryState>,
    revision: AtomicU64,
    index_cache: Mutex<Option<(IndexCacheKey, Arc<crate::grouping::LibraryPrefixIndex>)>>,
}

impl PrefixRegistry {
    /// Load `prefixes.json` from the active [`Paths::prefixes_file`].
    pub fn load() -> Self {
        Self::load_from(Paths::get().prefixes_file())
    }

    /// Load from an explicit path (used by offline unit tests).
    pub fn load_from(file: PathBuf) -> Self {
        let mut store: PrefixStore = json_store::read_or_default(&file);
        for rec in &mut store.prefixes {
            rec.settings = filter_prefix_overrides(&rec.settings);
        }
        let mut state = RegistryState {
            records: store.prefixes,
            ..RegistryState::default()
        };
        state.rebuild_indices();
        Self {
            file,
            state: RwLock::new(state),
            revision: AtomicU64::new(1),
            index_cache: Mutex::new(None),
        }
    }

    /// Monotonic revision bumped on every persisted mutation.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    pub(crate) fn cached_library_index(
        &self,
        key: IndexCacheKey,
    ) -> Option<Arc<crate::grouping::LibraryPrefixIndex>> {
        let guard = self.index_cache.lock();
        guard
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| Arc::clone(v))
    }

    pub(crate) fn store_library_index(
        &self,
        key: IndexCacheKey,
        index: Arc<crate::grouping::LibraryPrefixIndex>,
    ) {
        *self.index_cache.lock() = Some((key, index));
    }

    fn persist_locked(&self, records: &[PrefixRecord]) -> Result<()> {
        self.revision.fetch_add(1, Ordering::Relaxed);
        *self.index_cache.lock() = None;
        let doc = PrefixStore {
            version: PREFIX_STORE_VERSION,
            prefixes: records.to_vec(),
        };
        json_store::write(&self.file, &doc)
            .with_context(|| format!("saving {}", self.file.display()))
    }

    /// Snapshot of all managed prefix records, sorted alphabetically by name.
    pub fn all(&self) -> Vec<PrefixRecord> {
        let mut list = self.state.read().records.clone();
        util::sort_by_key(&mut list, |r| r.name.to_lowercase());
        list
    }

    /// Look up a managed prefix by its filesystem path (canonicalized).
    pub fn find_by_path(&self, path: &Path) -> Option<PrefixRecord> {
        let key = normalize_prefix_key(path);
        let guard = self.state.read();
        guard
            .by_canon_path
            .get(&key)
            .and_then(|&ix| guard.records.get(ix))
            .cloned()
    }

    /// Look up a managed prefix by its stable `id`.
    pub fn find_by_id(&self, id: &str) -> Option<PrefixRecord> {
        let guard = self.state.read();
        guard
            .by_id
            .get(id)
            .and_then(|&ix| guard.records.get(ix))
            .cloned()
    }

    /// Whether `path` belongs to a managed prefix in `prefixes.json`.
    pub fn is_managed(&self, path: &Path) -> bool {
        let key = normalize_prefix_key(path);
        self.state.read().by_canon_path.contains_key(&key)
    }

    /// Display name of a managed prefix at `path`, if registered.
    pub fn display_name(&self, path: &Path) -> Option<String> {
        let key = normalize_prefix_key(path);
        let guard = self.state.read();
        guard
            .by_canon_path
            .get(&key)
            .and_then(|&ix| guard.records.get(ix))
            .map(|r| r.name.clone())
            .filter(|n| !n.is_empty())
    }

    /// All tool [`GameId`]s that should be hidden from the main library view.
    pub fn hidden_tool_ids(&self) -> HashSet<GameId> {
        self.state.read().hidden_tools.clone()
    }

    /// Refresh the cached `GameId -> default_prefix` map from the current
    /// library snapshot so 3-layer settings resolution never touches the disk.
    pub fn sync_game_defaults(&self, app: &AppSettings, library: &LibrarySnapshot) {
        self.sync_game_defaults_if_needed(app, 0, library);
    }

    pub(crate) fn sync_game_defaults_if_needed(
        &self,
        app: &AppSettings,
        app_rev: u64,
        library: &LibrarySnapshot,
    ) {
        let reg_rev = self.revision();
        let sync_key = (library.revision, app_rev, reg_rev);
        let managed_paths: HashSet<PathBuf> = {
            let guard = self.state.read();
            if guard.records.is_empty() || (app_rev != 0 && guard.defaults_sync_key == sync_key) {
                return;
            }
            guard.by_canon_path.keys().cloned().collect()
        };
        let shared_canon = irori_runtime::shared_default_prefix(app)
            .as_deref()
            .map(normalize_prefix_key);
        if let Some(ref canon) = shared_canon
            && !managed_paths.contains(canon)
        {
            let mut guard = self.state.write();
            guard.game_default_prefix_map.clear();
            if app_rev != 0 {
                guard.defaults_sync_key = sync_key;
            }
            return;
        }
        let mut canon_cache: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut map = HashMap::new();
        for game in library.all_games() {
            if game.is_dlc || game.browser_url.is_some() {
                continue;
            }
            let runner = game.runner_ref();
            if *runner == Runner::Steam || *runner == Runner::Emulation {
                continue;
            }
            let platform = game
                .installed_platform()
                .unwrap_or(InstallPlatform::Windows);
            if platform == InstallPlatform::Windows {
                let canon = if let Some(ref sc) = shared_canon {
                    sc.clone()
                } else {
                    let def = irori_runtime::default_prefix(app, game);
                    canon_cache
                        .entry(def)
                        .or_insert_with_key(|p| normalize_prefix_key(p))
                        .clone()
                };
                if managed_paths.contains(&canon) {
                    map.insert(game.id(), canon);
                }
            }
        }
        let mut guard = self.state.write();
        guard.game_default_prefix_map = map;
        if app_rev != 0 {
            guard.defaults_sync_key = sync_key;
        }
    }

    /// Resolve the prefix-layer [`GameSettingsOverrides`] for `id` given `app`
    /// and `overrides` (zero disk I/O).
    pub fn resolve_settings_for_game(
        &self,
        app: &AppSettings,
        id: &GameId,
        overrides: &GameSettingsOverrides,
    ) -> Option<GameSettingsOverrides> {
        let guard = self.state.read();
        if guard.records.is_empty() {
            return None;
        }
        let target_path = resolve_effective_prefix_key(app, id, overrides, &guard)?;
        let ix = *guard.by_canon_path.get(&target_path)?;
        let rec = guard.records.get(ix)?;
        (!rec.settings.0.is_empty()).then(|| rec.settings.clone())
    }

    /// Resolve the matching [`PrefixRecord`] (even if its settings map is empty)
    /// for `id`.
    pub fn resolve_record_for_game(
        &self,
        app: &AppSettings,
        id: &GameId,
        overrides: &GameSettingsOverrides,
    ) -> Option<PrefixRecord> {
        let guard = self.state.read();
        if guard.records.is_empty() {
            return None;
        }
        let target_path = resolve_effective_prefix_key(app, id, overrides, &guard)?;
        let ix = *guard.by_canon_path.get(&target_path)?;
        guard.records.get(ix).cloned()
    }

    /// Insert or update a managed prefix record, persisting atomically.
    pub fn upsert(&self, mut record: PrefixRecord) -> Result<PrefixRecord> {
        record.name = record.name.trim().to_string();
        if record.name.is_empty() {
            bail!("Enter a name for the prefix.");
        }
        let canon = normalize_prefix_key(&record.path);
        record.path = canon.clone();
        record.settings = filter_prefix_overrides(&record.settings);
        if record.created_at.is_empty() {
            record.created_at = util::now_rfc3339();
        }
        let mut guard = self.state.write();
        if let Some(&ix) = guard.by_canon_path.get(&canon) {
            if let Some(existing) = guard.records.get_mut(ix) {
                if record.id.is_empty() {
                    record.id = existing.id.clone();
                }
                *existing = record.clone();
            }
        } else {
            if record.id.is_empty() {
                record.id = generate_prefix_id(&record.name, &guard.by_id);
            }
            guard.records.push(record.clone());
        }
        guard.rebuild_indices();
        self.persist_locked(&guard.records)?;
        Ok(record)
    }

    /// Ensure a prefix at `path` has a record (promoting an unmanaged prefix
    /// with its folder name if needed), mutate it, and persist atomically.
    pub fn mutate_or_promote(
        &self,
        path: &Path,
        default_name: Option<&str>,
        f: impl FnOnce(&mut PrefixRecord),
    ) -> Result<PrefixRecord> {
        let canon = normalize_prefix_key(path);
        let mut guard = self.state.write();
        let ix = if let Some(&existing_ix) = guard.by_canon_path.get(&canon) {
            existing_ix
        } else {
            let name = default_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| folder_name(&canon));
            let id = generate_prefix_id(&name, &guard.by_id);
            let rec = PrefixRecord {
                id,
                name,
                path: canon.clone(),
                settings: GameSettingsOverrides::default(),
                tool_games: Vec::new(),
                arch: irori_runtime::prefix::detect_prefix_arch(&canon),
                created_at: util::now_rfc3339(),
            };
            guard.records.push(rec);
            guard.records.len().saturating_sub(1)
        };
        let Some(rec) = guard.records.get_mut(ix) else {
            bail!("Prefix record missing after promotion");
        };
        f(rec);
        rec.settings = filter_prefix_overrides(&rec.settings);
        let updated = rec.clone();
        guard.rebuild_indices();
        self.persist_locked(&guard.records)?;
        Ok(updated)
    }

    /// Remove a managed prefix record by path (does not delete files on disk).
    pub fn remove_by_path(&self, path: &Path) -> Result<Option<PrefixRecord>> {
        let key = normalize_prefix_key(path);
        let mut guard = self.state.write();
        let Some(&ix) = guard.by_canon_path.get(&key) else {
            return Ok(None);
        };
        let removed = guard.records.remove(ix);
        guard.rebuild_indices();
        self.persist_locked(&guard.records)?;
        Ok(Some(removed))
    }

    /// Register or update a tool program on `prefix_path`.
    pub fn register_tool(
        &self,
        prefix_path: &Path,
        game_id: &GameId,
        show_in_library: bool,
    ) -> Result<PrefixRecord> {
        let key = game_id.key();
        self.mutate_or_promote(prefix_path, None, |rec| {
            if let Some(existing) = rec.tool_games.iter_mut().find(|t| t.game_id == key) {
                existing.show_in_library = show_in_library;
            } else {
                rec.tool_games.push(PrefixToolRef {
                    game_id: key,
                    show_in_library,
                });
            }
        })
    }

    /// Toggle whether a prefix tool appears in the main library view.
    pub fn set_tool_visibility(&self, game_id: &GameId, show_in_library: bool) -> Result<bool> {
        let key = game_id.key();
        let mut guard = self.state.write();
        let mut changed = false;
        for rec in &mut guard.records {
            if let Some(tool) = rec.tool_games.iter_mut().find(|t| t.game_id == key) {
                tool.show_in_library = show_in_library;
                changed = true;
            }
        }
        if changed {
            guard.rebuild_indices();
            self.persist_locked(&guard.records)?;
        }
        Ok(changed)
    }

    /// Remove a tool reference from any managed prefix that owns it.
    pub fn unregister_tool(&self, game_id: &GameId) -> Result<bool> {
        let key = game_id.key();
        let mut guard = self.state.write();
        let mut changed = false;
        for rec in &mut guard.records {
            let before = rec.tool_games.len();
            rec.tool_games.retain(|t| t.game_id != key);
            if rec.tool_games.len() != before {
                changed = true;
            }
        }
        if changed {
            guard.rebuild_indices();
            self.persist_locked(&guard.records)?;
        }
        Ok(changed)
    }

    /// Export the whole `PrefixStore` as JSON for library backups.
    pub fn export_store_json(&self) -> Option<Value> {
        let guard = self.state.read();
        if guard.records.is_empty() {
            return None;
        }
        let doc = PrefixStore {
            version: PREFIX_STORE_VERSION,
            prefixes: guard.records.clone(),
        };
        serde_json::to_value(doc).ok()
    }

    /// Merge managed prefix configs from a restored library backup JSON value.
    pub fn import_store_json(&self, value: &Value) -> usize {
        let Ok(store) = serde_json::from_value::<PrefixStore>(value.clone()) else {
            return 0;
        };
        let mut count = 0usize;
        for rec in store.prefixes {
            if rec.path.as_os_str().is_empty()
                || rec.name.trim().is_empty()
                || irori_runtime::prefix::validate_resolved_prefix_path(&rec.path).is_err()
            {
                continue;
            }
            if self.upsert(rec).is_ok() {
                count += 1;
            }
        }
        count
    }

    /// Import a single restored prefix's managed name and settings from a
    /// `.tar.zst` prefix archive manifest.
    pub fn import_single_prefix(
        &self,
        path: &Path,
        name: Option<&str>,
        settings: &Map<String, Value>,
    ) -> Result<()> {
        if name.is_none() && settings.is_empty() {
            return Ok(());
        }
        let filtered = filter_prefix_overrides(&GameSettingsOverrides(settings.clone()));
        self.mutate_or_promote(path, name, |rec| {
            if let Some(n) = name.map(str::trim).filter(|s| !s.is_empty()) {
                rec.name = n.to_string();
            }
            if !filtered.0.is_empty() {
                rec.settings = filtered;
            }
        })?;
        Ok(())
    }
}

fn resolve_effective_prefix_key(
    app: &AppSettings,
    id: &GameId,
    overrides: &GameSettingsOverrides,
    guard: &RegistryState,
) -> Option<PathBuf> {
    if let Some(raw) = overrides
        .0
        .get("winePrefix")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(normalize_prefix_key(&irori_core::paths::expand_home(raw)));
    }
    if let Some(cached) = guard.game_default_prefix_map.get(id) {
        return Some(cached.clone());
    }
    let shared = app.game.wine_prefix.trim();
    if !shared.is_empty() {
        return Some(normalize_prefix_key(&irori_core::paths::expand_home(
            shared,
        )));
    }
    None
}

/// Canonicalize `path` when possible, otherwise normalize components lexically.
pub fn normalize_prefix_key(path: &Path) -> PathBuf {
    let resolved = resolve(path);
    resolved.components().collect()
}

pub(crate) fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

pub(crate) fn parse_game_id_key(key: &str) -> Option<GameId> {
    let (runner_id, app_name) = key.split_once(':')?;
    let runner = Runner::from_id(runner_id)?;
    (!app_name.is_empty()).then(|| GameId::new(runner, app_name))
}

fn generate_prefix_id(name: &str, existing: &HashMap<String, usize>) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = if slug.is_empty() {
        let u = uuid::Uuid::new_v4().simple().to_string();
        format!("pfx-{}", u.get(..8).unwrap_or(&u))
    } else {
        slug
    };
    if !existing.contains_key(&base) {
        return base;
    }
    for n in 2..10_000 {
        let candidate = format!("{base}-{n}");
        if !existing.contains_key(&candidate) {
            return candidate;
        }
    }
    uuid::Uuid::new_v4().simple().to_string()
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;

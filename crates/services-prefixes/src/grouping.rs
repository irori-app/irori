//! Prefix grouping and Smart Category `Rule::Prefix` index builder for
//! `crates/feature-library` (keeps prefix indexing out of `feature-library`'s
//! tight LOC budget).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use irori_core::{GameId, GameInfo, InstallPlatform, Runner, util};

use crate::Svc;
use crate::registry::{folder_name, normalize_prefix_key};

/// Special section key for single-game unmanaged prefixes collapsed into one
/// "Own prefix" group.
pub const OWN_PREFIX_KEY: &str = "__own_prefix__";
/// Special section key for games that do not use a Wine/Proton prefix.
pub const NO_PREFIX_KEY: &str = "__no_prefix__";

/// Display metadata for one section or filter choice in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixSectionInfo {
    /// Stable key: managed prefix `id`, canonical path string, or one of
    /// [`OWN_PREFIX_KEY`] / [`NO_PREFIX_KEY`].
    pub key: String,
    /// Display name (managed prefix name, shared folder name, or empty for
    /// special keys which UI localizes).
    pub name: String,
    /// Prefix path on disk (when this section represents a specific prefix).
    pub path: Option<PathBuf>,
    /// True when registered in `prefixes.json`.
    pub is_managed: bool,
    /// Number of installed library games in this prefix.
    pub game_count: usize,
}

/// Precomputed prefix index consumed by LibraryView for `Grouping::Prefix`,
/// `ViewFilter::prefix`, `Rule::Prefix` smart collections, and hiding prefix
/// tools from the main library by default.
#[derive(Debug, Clone, Default)]
pub struct LibraryPrefixIndex {
    /// Filterable/pickable prefix choices (managed prefixes + shared prefixes
    /// with >= 2 games), sorted alphabetically by name.
    pub choices: Vec<PrefixSectionInfo>,
    /// Section bucket key for each game (for `Grouping::Prefix`).
    pub game_section: HashMap<GameId, String>,
    /// Display name for each non-special section key.
    pub section_names: HashMap<String, String>,
    /// Per-game prefix match keys (managed id and/or canonical path string) for
    /// `SmartCategory` `Rule::Prefix` evaluation and `ViewFilter::prefix`.
    pub game_prefix_keys: Arc<HashMap<GameId, Vec<String>>>,
    /// Tool [`GameId`]s hidden from the main library view (`!show_in_library`).
    pub hidden_tools: HashSet<GameId>,
}

impl LibraryPrefixIndex {
    /// Whether `id` passes hidden-tool exclusion and optional `prefix_filter`.
    pub fn retains_game(&self, id: &GameId, prefix_filter: Option<&str>) -> bool {
        if self.hidden_tools.contains(id) {
            return false;
        }
        let Some(wanted) = prefix_filter.map(str::trim).filter(|s| !s.is_empty()) else {
            return true;
        };
        self.game_prefix_keys
            .get(id)
            .is_some_and(|keys| keys.iter().any(|k| k.eq_ignore_ascii_case(wanted)))
    }

    /// Sort `games` stably into prefix sections (managed/shared alphabetically,
    /// then `OWN_PREFIX_KEY`, then `NO_PREFIX_KEY`) and return contiguous
    /// `(section_key, display_name, range)` buckets.
    pub fn sort_and_bucket_games(
        &self,
        games: &mut [Arc<GameInfo>],
    ) -> Vec<(String, Option<Arc<str>>, Range<usize>)> {
        let key_of = |g: &GameInfo| -> &str {
            self.game_section
                .get(&g.id())
                .map(String::as_str)
                .unwrap_or(NO_PREFIX_KEY)
        };
        util::sort_by_cached_key(games, |g| {
            let key = key_of(g);
            if key == NO_PREFIX_KEY {
                (2u8, String::new(), String::new())
            } else if key == OWN_PREFIX_KEY {
                (1u8, String::new(), String::new())
            } else {
                let name = self
                    .section_names
                    .get(key)
                    .map(|n| n.to_lowercase())
                    .unwrap_or_default();
                (0u8, name, key.to_owned())
            }
        });
        let mut out: Vec<(String, Option<Arc<str>>, Range<usize>)> = Vec::new();
        for (ix, g) in games.iter().enumerate() {
            let key = key_of(g);
            if let Some(last) = out.last_mut()
                && last.0 == key
            {
                last.2.end = ix + 1;
            } else {
                let name = self.section_names.get(key).map(|n| Arc::from(n.as_str()));
                out.push((key.to_owned(), name, ix..ix + 1));
            }
        }
        out
    }
}

impl Svc {
    /// Cached library prefix index: O(1) clone when library, settings, and
    /// prefix registry revisions are unchanged.
    pub fn cached_library_prefix_index(&self) -> Arc<LibraryPrefixIndex> {
        let lib = self.library();
        let app_rev = self
            .settings
            .app_settings_rev
            .load(std::sync::atomic::Ordering::Acquire);
        let reg = self.registry();
        let key = (
            lib.revision,
            app_rev,
            reg.revision(),
            self.settings.game_settings_revision(),
        );
        if let Some(cached) = reg.cached_library_index(key) {
            return cached;
        }
        let fresh = Arc::new(self.build_library_prefix_index(&lib, app_rev));
        reg.store_library_index(key, Arc::clone(&fresh));
        fresh
    }

    /// Compute the library prefix index in memory (zero disk I/O on cache hits).
    pub fn library_prefix_index(&self) -> LibraryPrefixIndex {
        let lib = self.library();
        let app_rev = self
            .settings
            .app_settings_rev
            .load(std::sync::atomic::Ordering::Acquire);
        self.build_library_prefix_index(&lib, app_rev)
    }

    fn build_library_prefix_index(
        &self,
        lib: &irori_services::LibrarySnapshot,
        app_rev: u64,
    ) -> LibraryPrefixIndex {
        let app = self.settings.app();
        let reg = self.registry();
        reg.sync_game_defaults_if_needed(&app, app_rev, lib);
        let managed_list = reg.all();
        let hidden_tools = reg.hidden_tool_ids();

        let mut canon_cache: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut canon_of = |path: PathBuf| -> PathBuf {
            if let Some(existing) = canon_cache.get(&path) {
                return existing.clone();
            }
            let normalized = normalize_prefix_key(&path);
            canon_cache.insert(path, normalized.clone());
            normalized
        };

        let mut managed_by_canon: HashMap<PathBuf, (String, String)> =
            HashMap::with_capacity(managed_list.len());
        let mut managed_canon_paths: Vec<PathBuf> = Vec::with_capacity(managed_list.len());
        for rec in &managed_list {
            let canon = canon_of(rec.path.clone());
            managed_by_canon.insert(canon.clone(), (rec.id.clone(), rec.name.clone()));
            managed_canon_paths.push(canon);
        }

        // First pass: map each eligible Wine game to its canonical prefix path.
        let shared_default = irori_runtime::shared_default_prefix(&app);
        let mut game_canon: Vec<(GameId, PathBuf)> = Vec::new();
        let mut path_counts: HashMap<PathBuf, usize> = HashMap::new();
        for game in lib.all_games() {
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
            if platform != InstallPlatform::Windows {
                continue;
            }
            let gid = game.id();
            let wine_prefix_override = self.settings.game_string_override(&gid, "winePrefix");
            if !game.is_installed && wine_prefix_override.is_none() {
                continue;
            }
            let raw_prefix = if cfg!(target_os = "macos")
                && (app.game.wine_version.kind == irori_core::WineKind::Crossover
                    || self.settings.overrides(&gid).is_overridden("wineVersion")
                    || self
                        .settings
                        .overrides(&gid)
                        .is_overridden("wineCrossoverBottle"))
            {
                let gs = self.settings.game(&gid);
                irori_runtime::prefix_path(&app, &gs, game)
            } else {
                match wine_prefix_override.as_deref() {
                    Some(p) if !p.is_empty() => irori_core::paths::expand_home(p),
                    Some(_) => irori_runtime::default_prefix(&app, game),
                    None => shared_default
                        .clone()
                        .unwrap_or_else(|| irori_runtime::default_prefix(&app, game)),
                }
            };
            let canon = canon_of(raw_prefix);
            *path_counts.entry(canon.clone()).or_insert(0) += 1;
            game_canon.push((gid, canon));
        }

        let mut game_section = HashMap::with_capacity(game_canon.len());
        let mut section_names = HashMap::with_capacity(managed_list.len());
        let mut game_prefix_keys: HashMap<GameId, Vec<String>> =
            HashMap::with_capacity(game_canon.len());
        let mut choice_map: HashMap<String, PrefixSectionInfo> =
            HashMap::with_capacity(managed_list.len());

        for (rec, canon) in managed_list.into_iter().zip(managed_canon_paths) {
            let count = path_counts.get(&canon).copied().unwrap_or(0);
            section_names.insert(rec.id.clone(), rec.name.clone());
            choice_map.insert(
                rec.id.clone(),
                PrefixSectionInfo {
                    key: rec.id,
                    name: rec.name,
                    path: Some(canon),
                    is_managed: true,
                    game_count: count,
                },
            );
        }

        for (gid, canon) in game_canon {
            let canon_str = canon.to_string_lossy().into_owned();
            if let Some((mid, mname)) = managed_by_canon.get(&canon) {
                game_section.insert(gid.clone(), mid.clone());
                game_prefix_keys.insert(gid, vec![mid.clone(), canon_str]);
                section_names
                    .entry(mid.clone())
                    .or_insert_with(|| mname.clone());
            } else {
                let count = path_counts.get(&canon).copied().unwrap_or(0);
                game_prefix_keys.insert(gid.clone(), vec![canon_str.clone()]);
                if count >= 2 {
                    let name = folder_name(&canon);
                    game_section.insert(gid, canon_str.clone());
                    section_names
                        .entry(canon_str.clone())
                        .or_insert_with(|| name.clone());
                    choice_map
                        .entry(canon_str.clone())
                        .or_insert(PrefixSectionInfo {
                            key: canon_str,
                            name,
                            path: Some(canon),
                            is_managed: false,
                            game_count: count,
                        });
                } else {
                    game_section.insert(gid, OWN_PREFIX_KEY.to_string());
                }
            }
        }

        let mut choices: Vec<PrefixSectionInfo> = choice_map.into_values().collect();
        util::sort_by_key(&mut choices, |c| (!c.is_managed, c.name.to_lowercase()));

        LibraryPrefixIndex {
            choices,
            game_section,
            section_names,
            game_prefix_keys: Arc::new(game_prefix_keys),
            hidden_tools,
        }
    }
}

#[cfg(test)]
#[path = "grouping_tests.rs"]
mod tests;

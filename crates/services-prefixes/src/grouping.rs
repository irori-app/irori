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
        let app = self.settings.app();
        let reg = self.registry();
        let key = (
            lib.revision,
            Arc::as_ptr(&app) as usize,
            reg.revision(),
            self.settings.game_settings_revision(),
        );
        if let Some(cached) = reg.cached_library_index(key) {
            return cached;
        }
        let fresh = Arc::new(self.library_prefix_index());
        reg.store_library_index(key, Arc::clone(&fresh));
        fresh
    }
    /// Compute the library prefix index in memory (zero disk I/O).
    pub fn library_prefix_index(&self) -> LibraryPrefixIndex {
        self.sync_registry_defaults();
        let app = self.settings.app();
        let lib = self.library();
        let reg = self.registry();
        let managed_list = reg.all();
        let hidden_tools = reg.hidden_tool_ids();

        let mut managed_by_canon: HashMap<PathBuf, (String, String)> = HashMap::new();
        for rec in &managed_list {
            managed_by_canon.insert(
                normalize_prefix_key(&rec.path),
                (rec.id.clone(), rec.name.clone()),
            );
        }

        // First pass: map each eligible Wine game to its canonical prefix path.
        let mut game_canon: Vec<(GameId, PathBuf)> = Vec::new();
        let mut path_counts: HashMap<PathBuf, usize> = HashMap::new();
        for game in lib.all_games() {
            if game.is_dlc || game.browser_url.is_some() {
                continue;
            }
            let gid = game.id();
            if gid.runner == Runner::Steam || gid.runner == Runner::Emulation {
                continue;
            }
            let platform = game
                .installed_platform()
                .unwrap_or(InstallPlatform::Windows);
            if platform != InstallPlatform::Windows {
                continue;
            }
            if !game.is_installed && !self.settings.overrides(&gid).is_overridden("winePrefix") {
                continue;
            }
            let gs = self.settings.game(&gid);
            let canon = normalize_prefix_key(&irori_runtime::prefix_path(&app, &gs, game));
            *path_counts.entry(canon.clone()).or_insert(0) += 1;
            game_canon.push((gid, canon));
        }

        let mut game_section = HashMap::new();
        let mut section_names = HashMap::new();
        let mut game_prefix_keys: HashMap<GameId, Vec<String>> = HashMap::new();
        let mut choice_map: HashMap<String, PrefixSectionInfo> = HashMap::new();

        for rec in &managed_list {
            let canon = normalize_prefix_key(&rec.path);
            let count = path_counts.get(&canon).copied().unwrap_or(0);
            section_names.insert(rec.id.clone(), rec.name.clone());
            choice_map.insert(
                rec.id.clone(),
                PrefixSectionInfo {
                    key: rec.id.clone(),
                    name: rec.name.clone(),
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

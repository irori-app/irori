//! Backups of what the user set up in Irori, as one JSON file, and exports of
//! the game list.
//!
//! A backup holds up to five parts: the app settings, per-game settings,
//! library data (favourites, hidden and removed games, categories, play statuses,
//! backlog goals, custom titles and art, journal notes), playtime with the
//! session history, and where store games were installed. Store sign-ins
//! are never included, nor are the backup and sync settings, which belong
//! to each computer. Restoring replaces settings, but merges library data
//! and playtime into what is already there, so an older backup never erases
//! newer progress.
//!
//! A backup also records where the computer that made it kept its folders,
//! so a restore on another computer, user or system rewrites the paths it
//! holds (`backup_paths`), checks each one on this computer and attaches
//! the installed games it finds again.

pub mod bundle;
mod merge;
mod types;
pub use bundle::LibraryPrefixesEstimate;
use merge::{merge_library, merge_playtime, merge_sessions};
pub use types::{BackupParts, BackupPrefixEntry, InstallRecord, PathCheck, PathKind};

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::game::{GameOverrides, PlaytimeRecord};
use irori_core::util;
use irori_core::{GameId, Runner};
use irori_core_io::json_store;
use irori_settings_schema::{AppSettings, GameSettingsOverrides};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use irori_services::{CategoryLook, LeftOff, SmartCategory, StatusHistory};

use crate::Svc;
use irori_services::backup_paths::{self, BackupOrigin, Remap};
use irori_services::journal::Journal;
use irori_services::play_status::PlayStatusRecord;
use irori_services::sessions::{self, Session};

/// Marks a file as an Irori backup.
const FORMAT: &str = "irori-backup";
/// Newest layout this version reads and writes.
pub(crate) const VERSION: u32 = 1;
/// Maximum plain-JSON library backup size read into memory.
const MAX_BACKUP_JSON_BYTES: u64 = 32 * 1024 * 1024;

/// Favourites, hidden games, categories, play statuses, backlog goals,
/// custom titles and art, ratings and journal notes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryBackup {
    pub favourites: BTreeSet<String>,
    pub hidden: BTreeSet<String>,
    pub categories: BTreeMap<String, BTreeSet<String>>,
    pub overrides: BTreeMap<String, GameOverrides>,
    pub play_status: BTreeMap<String, PlayStatusRecord>,
    /// Every real change of each game's play status.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub status_history: StatusHistory,
    pub backlog_goals: BTreeMap<i32, u32>,
    pub ratings: BTreeMap<String, u8>,
    /// Journal notes, several a day.
    #[serde(rename = "journal_notes")]
    pub journal: Journal,
    /// Where the user left off in each game.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub left_off: BTreeMap<String, LeftOff>,
    /// One note per day: what backups made before several notes a day
    /// hold, and in newer ones the notes' mirror for an older Irori.
    /// Restored as `journal::read` reads a library file.
    #[serde(rename = "journal", skip_serializing_if = "BTreeMap::is_empty")]
    pub legacy_journal: irori_services::journal::LegacyJournal,
    /// Categories filled from rules, by id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub smart_categories: BTreeMap<String, SmartCategory>,
    /// Pins and colours of manual categories.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub category_looks: BTreeMap<String, CategoryLook>,
    /// Genres and companies renamed, merged or removed across the library.
    #[serde(skip_serializing_if = "irori_services::field_rules::FieldRules::is_empty")]
    pub field_rules: irori_services::field_rules::FieldRules,
    /// Store games removed from the library, with their title.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<String, irori_services::RemovedGame>,
}

/// Playtime totals and the session history.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaytimeBackup {
    pub records: BTreeMap<String, PlaytimeRecord>,
    pub sessions: Vec<Session>,
    /// The user's edits of the records' time (`UserData::playtime_adjust`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub adjust: BTreeMap<String, i64>,
}

/// The contents of a backup file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backup {
    pub format: String,
    pub version: u32,
    /// RFC 3339.
    pub created: String,
    pub irori_version: String,
    /// The app settings as written by this version; read leniently, so a
    /// newer or older layout still restores what it can.
    pub settings: Option<Value>,
    /// Per-game setting overrides by `GameId::key()`.
    pub game_settings: BTreeMap<String, Value>,
    /// The game settings' variables, wrappers and programs hold only each
    /// game's own entries (`merged_lists`). Older backups hold whole lists.
    pub merged_lists: bool,
    pub library: Option<LibraryBackup>,
    pub playtime: Option<PlaytimeBackup>,
    /// Where the computer that made it kept its folders; `None` in backups
    /// made before Irori recorded it, which restore their paths as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<BackupOrigin>,
    /// Store games installed then.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub installs: Vec<InstallRecord>,
    /// Wine/Proton prefixes bundled alongside `backup.json` in a `.tar.zst` bundle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wine_prefixes: Vec<BackupPrefixEntry>,
    /// Managed Wine/Proton prefix configs (`config/prefixes.json`), optional for
    /// backward compatibility with earlier backups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefixes: Option<Value>,
}

impl Backup {
    /// Whether this backup bundle includes one or more Wine/Proton prefixes.
    pub fn has_wine_prefixes(&self) -> bool {
        !self.wine_prefixes.is_empty()
    }

    /// Total estimated payload bytes of bundled Wine/Proton prefixes.
    pub fn wine_prefixes_bytes(&self) -> u64 {
        self.wine_prefixes
            .iter()
            .fold(0u64, |acc, p| acc.saturating_add(p.payload_bytes))
    }
    /// The parts this backup holds.
    pub fn parts(&self) -> BackupParts {
        BackupParts {
            settings: self.settings.is_some(),
            game_settings: !self.game_settings.is_empty(),
            library: self.library.is_some(),
            playtime: self.playtime.is_some(),
            installs: !self.installs.is_empty(),
        }
    }

    /// The folders that moved between the computer that made this backup
    /// and this one, which every restore applies.
    pub fn automatic_remaps(&self) -> Vec<Remap> {
        self.origin
            .as_ref()
            .map(|origin| backup_paths::automatic_remaps(origin, &BackupOrigin::here()))
            .unwrap_or_default()
    }

    /// This backup with every path rewritten through `remaps` and the ones
    /// that belong to another system left out (`windows` says which this
    /// one is). Returns how many were left out.
    pub(crate) fn rewritten(&self, remaps: &[Remap], windows: bool) -> (Backup, usize) {
        let mut out = self.clone();
        let mut dropped = 0;
        if let Some(Value::Object(map)) = &mut out.settings {
            for value in map.values_mut() {
                backup_paths::remap_value(value, remaps, windows);
            }
            dropped += backup_paths::drop_foreign(map, false, windows).len();
        }
        for value in out.game_settings.values_mut() {
            backup_paths::remap_value(value, remaps, windows);
            if let Value::Object(map) = value {
                dropped += backup_paths::drop_foreign(map, true, windows).len();
            }
        }
        for record in &mut out.installs {
            record.path = backup_paths::remap_path(&record.path, remaps, windows);
        }
        out.wine_prefixes.retain_mut(|prefix| {
            prefix.original_path = backup_paths::remap_path(&prefix.original_path, remaps, windows);
            let p = prefix.original_path.trim();
            if p.is_empty() || backup_paths::foreign_path(p, windows) || !Path::new(p).is_absolute()
            {
                dropped += 1;
                return false;
            }
            true
        });
        if let Some(prefixes_val) = &mut out.prefixes {
            backup_paths::remap_value(prefixes_val, remaps, windows);
        }
        (out, dropped)
    }
}

/// What a restore changed, for telling the user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoreSummary {
    pub settings: bool,
    pub game_settings: usize,
    pub favourites_added: usize,
    pub categories: usize,
    pub playtime_games: usize,
    /// Installed games attached again from where the backup says they were.
    pub installs_attached: usize,
    /// Wine/Proton prefixes restored from a `.tar.zst` backup bundle.
    pub prefixes_restored: usize,
    /// Paths of another system left out, so the defaults apply.
    pub paths_dropped: usize,
    /// Paths the restore needs that aren't on this computer.
    pub missing: Vec<PathCheck>,
}

/// File format of a game list export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Json,
}

/// One game in an export.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExportedGame {
    pub title: String,
    pub store: String,
    pub app_name: String,
    pub installed: bool,
    pub platform: String,
    pub install_path: String,
    pub size_bytes: u64,
    pub playtime_minutes: u64,
    pub last_played: String,
    pub favourite: bool,
    pub hidden: bool,
    pub categories: Vec<String>,
    pub release_date: String,
    pub score: Option<u8>,
    pub date_added: String,
}

/// The game a `GameId::key()` names.
pub(crate) fn game_id(key: &str) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

/// Scan `<config>/games/<runner>/<stem>.json` once so backup creation skips
/// probing nonexistent per-game settings files across large libraries.
fn existing_game_settings_files()
-> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut out: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    let root = irori_core::Paths::get().config.join("games");
    let Ok(runners) = std::fs::read_dir(&root) else {
        return out;
    };
    for runner_entry in runners.flatten() {
        let Ok(files) = std::fs::read_dir(runner_entry.path()) else {
            continue;
        };
        let runner_name = runner_entry.file_name().to_string_lossy().into_owned();
        let mut stems = std::collections::HashSet::new();
        for file_entry in files.flatten() {
            let path = file_entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            {
                stems.insert(stem.to_owned());
            }
        }
        if !stems.is_empty() {
            out.insert(runner_name, stems);
        }
    }
    out
}

impl Svc {
    /// Setting overrides of every game in the library, or ever seen in it
    /// (the library is still empty while Irori starts).
    fn all_game_overrides(&self) -> Vec<(GameId, GameSettingsOverrides)> {
        let cached: std::collections::HashSet<GameId> =
            self.settings.cached_game_ids().into_iter().collect();
        let disk_files = existing_game_settings_files();
        if cached.is_empty() && disk_files.is_empty() {
            return Vec::new();
        }
        let mut ids: BTreeSet<GameId> = cached.iter().cloned().collect();
        let has_override = |id: &GameId| {
            cached.contains(id)
                || disk_files.get(id.runner.id()).is_some_and(|stems| {
                    stems.contains(irori_core::paths::sanitize(&id.app_name).as_str())
                })
        };
        for g in self.library().all_games() {
            let id = g.id();
            if has_override(&id) {
                ids.insert(id);
            }
        }
        for k in self.userdata.snapshot().first_seen.keys() {
            if let Some(id) = game_id(k)
                && has_override(&id)
            {
                ids.insert(id);
            }
        }
        ids.into_iter()
            .map(|id| {
                let o = self.settings.overrides(&id);
                (id, o)
            })
            .collect()
    }

    /// A backup of the chosen parts, as of now.
    pub fn create_backup(&self, parts: BackupParts) -> Result<Backup> {
        let user = self.userdata.snapshot();
        let game_settings = if parts.game_settings {
            self.all_game_overrides()
                .into_iter()
                .filter(|(_, o)| !o.0.is_empty())
                .map(|(id, o)| (id.key(), Value::Object(o.0)))
                .collect()
        } else {
            BTreeMap::new()
        };
        Ok(Backup {
            format: FORMAT.into(),
            version: VERSION,
            created: util::now_rfc3339(),
            irori_version: env!("CARGO_PKG_VERSION").into(),
            settings: parts.settings.then(|| self.backup_settings()).transpose()?,
            game_settings,
            merged_lists: true,
            origin: Some(BackupOrigin::here()),
            installs: if parts.installs {
                self.install_records()
            } else {
                Vec::new()
            },
            library: parts.library.then(|| LibraryBackup {
                favourites: user.favourites.clone(),
                hidden: user.hidden.clone(),
                removed: user.removed.clone(),
                categories: user.categories.clone(),
                overrides: user.overrides.clone(),
                play_status: user.play_status.clone(),
                status_history: user.status_history.clone(),
                backlog_goals: user.backlog_goals.clone(),
                ratings: user.ratings.clone(),
                journal: user.journal.clone(),
                left_off: user.left_off.clone(),
                legacy_journal: irori_services::journal::mirror(&user.journal),
                smart_categories: user.smart_categories.clone(),
                category_looks: user.category_looks.clone(),
                field_rules: user.field_rules.clone(),
            }),
            playtime: parts.playtime.then(|| PlaytimeBackup {
                records: user.playtime.clone(),
                adjust: user.playtime_adjust.clone(),
                sessions: sessions::read_all(),
            }),
            wine_prefixes: Vec::new(),
            prefixes: parts
                .settings
                .then(|| {
                    self.extension::<irori_services::extensions::PrefixHooks>()
                        .and_then(|h| (h.export_store)())
                })
                .flatten(),
        })
    }

    /// The app settings for a backup, which travels: without the API key,
    /// and without where this computer backs up, syncs and streams from.
    fn backup_settings(&self) -> Result<Value> {
        let mut settings = serde_json::to_value(&*self.settings.app())?;
        if let Some(map) = settings.as_object_mut() {
            for key in [
                "steamGridDbApiKey",
                "iroriBackups",
                "iroriSync",
                "iroriSunshine",
            ] {
                map.remove(key);
            }
        }
        Ok(settings)
    }

    /// Write a pretty-printed backup of the chosen parts to `path`.
    pub fn write_backup(&self, path: &Path, parts: BackupParts) -> Result<()> {
        let backup = self.create_backup(parts)?;
        json_store::write(path, &backup).with_context(|| format!("Cannot write {}", path.display()))
    }

    /// Write a compact-JSON backup (used for automatic scheduled backups) while
    /// preserving full schema and restore compatibility with [`Self::read_backup`].
    pub(crate) fn write_backup_compact(&self, path: &Path, parts: BackupParts) -> Result<()> {
        let backup = self.create_backup(parts)?;
        json_store::write_compact(path, &backup)
            .with_context(|| format!("Cannot write {}", path.display()))
    }

    /// Read and check a backup file (plain `.json` or `.tar.zst` library bundle).
    pub fn read_backup(path: &Path) -> Result<Backup> {
        let text = if irori_runtime::prefix::is_zstd_archive(path) {
            irori_runtime::prefix::read_bundle_json(path)?
        } else {
            let file = std::fs::File::open(path)
                .with_context(|| format!("Cannot read {}", path.display()))?;
            let mut buf = Vec::new();
            file.take(MAX_BACKUP_JSON_BYTES + 1)
                .read_to_end(&mut buf)
                .with_context(|| format!("Cannot read {}", path.display()))?;
            if buf.len() as u64 > MAX_BACKUP_JSON_BYTES {
                bail!("This backup file exceeds the maximum supported JSON size");
            }
            String::from_utf8(buf).context("This file is not valid UTF-8 JSON")?
        };
        let backup: Backup = irori_core_io::json_store::from_str(&text)
            .context("This file is not an Irori backup")?;
        if backup.format != FORMAT {
            bail!("This file is not an Irori backup");
        }
        if backup.version > VERSION {
            bail!("This backup was made by a newer Irori; update Irori to restore it");
        }
        Ok(backup)
    }

    /// The store games installed now, for a backup. Steam's and the
    /// launchers' games are their clients', ROMs are found by the folder
    /// scan, and added games keep their own records.
    pub(crate) fn install_records(&self) -> Vec<InstallRecord> {
        self.library()
            .all_games()
            .filter(|g| !g.is_dlc && crate::backup_restore::reattachable(g.runner()))
            .filter_map(|g| {
                let install = g.install.as_ref().filter(|_| g.is_installed)?;
                Some(InstallRecord {
                    game: g.id().key(),
                    title: g.title.clone(),
                    path: install.install_path.clone(),
                    platform: install.platform,
                })
            })
            .collect()
    }

    /// Restore the chosen parts of `backup` (see the module notes on what is
    /// replaced and what is merged), with its paths moved to this computer
    /// by the automatic remaps.
    pub fn restore_backup(&self, backup: &Backup, parts: BackupParts) -> Result<RestoreSummary> {
        let (rewritten, dropped) = backup.rewritten(&backup.automatic_remaps(), cfg!(windows));
        let mut summary = self.restore_rewritten(&rewritten, parts)?;
        summary.paths_dropped = dropped;
        Ok(summary)
    }

    pub(crate) fn restore_rewritten(
        &self,
        backup: &Backup,
        parts: BackupParts,
    ) -> Result<RestoreSummary> {
        let mut summary = RestoreSummary::default();
        if parts.settings
            && let Some(value) = &backup.settings
        {
            let mut settings: AppSettings = serde_json::to_vec(value)
                .and_then(|b| serde_json::from_slice(&b))
                .context("The settings in this backup could not be read")?;
            let cur = self.settings.app();
            if value.get("steamGridDbApiKey").is_none() {
                settings.legacy_steam_grid_db_api_key = cur.legacy_steam_grid_db_api_key.clone();
            }
            settings.backups = cur.backups.clone();
            settings.sync = cur.sync.clone();
            settings.sunshine = cur.sunshine.clone();
            self.settings.replace_app(settings);
            summary.settings = true;
        }
        if parts.settings
            && let Some(prefixes_val) = &backup.prefixes
            && let Some(hooks) = self.extension::<irori_services::extensions::PrefixHooks>()
        {
            let _imported = (hooks.import_store)(prefixes_val);
            self.bus.emit(irori_core::Event::PrefixesChanged);
        }
        if parts.game_settings {
            for (key, value) in &backup.game_settings {
                let (Some(id), Value::Object(map)) = (game_id(key), value) else {
                    continue;
                };
                let mut overrides = GameSettingsOverrides(map.clone());
                if !backup.merged_lists {
                    irori_services::settings_migration::keep_whole_lists(
                        &mut overrides,
                        &self.settings.app().game,
                    );
                }
                self.settings.replace_overrides_silent(&id, overrides);
                summary.game_settings += 1;
            }
        }
        if parts.library
            && let Some(lib) = &backup.library
        {
            let before = self.userdata.snapshot().favourites.len();
            self.userdata.update(None, |d| merge_library(d, lib));
            summary.favourites_added = self.userdata.snapshot().favourites.len() - before;
            summary.categories = lib.categories.len() + lib.smart_categories.len();
        }
        if parts.playtime
            && let Some(pt) = &backup.playtime
        {
            let sync = self.sync();
            let _playtime = sync.playtime_guard();
            self.userdata.update(None, |d| merge_playtime(d, pt));
            summary.playtime_games = pt.records.len();
            let merged = merge_sessions(sessions::read_all(), &pt.sessions);
            sessions::replace_all(&merged)?;
        }
        if summary.favourites_added > 0 || summary.categories > 0 || summary.playtime_games > 0 {
            self.rebuild_library();
        }
        Ok(summary)
    }

    /// Every game in the library, for an export.
    pub fn exported_games(&self) -> Vec<ExportedGame> {
        let library = self.library();
        let user = self.userdata.snapshot();
        // `user.categories` is a `BTreeMap`, so pre-indexed lists are already sorted.
        let mut categories_by_game: std::collections::HashMap<&str, Vec<&str>> =
            std::collections::HashMap::new();
        for (name, games) in &user.categories {
            for key in games {
                categories_by_game
                    .entry(key.as_str())
                    .or_default()
                    .push(name.as_str());
            }
        }
        library
            .games
            .iter()
            .map(|g| {
                let key = g.key_str();
                let record = user.playtime.get(key.as_str());
                let categories: Vec<String> = categories_by_game
                    .get(key.as_str())
                    .map(|cats| cats.iter().map(|c| (*c).to_string()).collect())
                    .unwrap_or_default();
                ExportedGame {
                    title: g.title.clone(),
                    store: g.runner().store_name().to_string(),
                    app_name: g.app_name.clone(),
                    installed: g.is_installed,
                    platform: g
                        .install
                        .as_ref()
                        .map(|i| i.platform.label().to_string())
                        .unwrap_or_default(),
                    install_path: g
                        .install
                        .as_ref()
                        .map(|i| i.install_path.clone())
                        .unwrap_or_default(),
                    size_bytes: g.install.as_ref().map_or(0, |i| i.install_size_bytes),
                    playtime_minutes: record.map_or(0, |r| r.total_minutes),
                    last_played: record
                        .and_then(|r| r.last_played.clone())
                        .unwrap_or_default(),
                    favourite: user.favourites.contains(key.as_str()),
                    hidden: user.hidden.contains(key.as_str()),
                    categories,
                    release_date: library
                        .release_date(g)
                        .map(str::to_owned)
                        .unwrap_or_default(),
                    score: library.rating(g),
                    date_added: g
                        .date_added
                        .clone()
                        .or_else(|| user.first_seen.get(key.as_str()).cloned())
                        .unwrap_or_default(),
                }
            })
            .collect()
    }

    /// Write the game list to `path`. Returns how many games it holds.
    pub fn export_games(&self, path: &Path, format: ExportFormat) -> Result<usize> {
        let games = self.exported_games();
        let text = match format {
            ExportFormat::Csv => to_csv(&games),
            ExportFormat::Json => serde_json::to_string_pretty(&games)?,
        };
        json_store::write_bytes(path, text.as_bytes())
            .with_context(|| format!("Cannot write {}", path.display()))?;
        Ok(games.len())
    }
}

/// The games as CSV with a header row (RFC 4180 quoting; categories joined
/// by `; `).
pub fn to_csv(games: &[ExportedGame]) -> String {
    use std::fmt::Write as _;

    fn field(out: &mut String, value: &str) {
        if value.contains([',', '"', '\n', '\r']) {
            out.push('"');
            for ch in value.chars() {
                if ch == '"' {
                    out.push_str("\"\"");
                } else {
                    out.push(ch);
                }
            }
            out.push('"');
        } else {
            out.push_str(value);
        }
    }
    let mut out = String::with_capacity(140 + games.len() * 128);
    out.push_str(
        "title,store,app_name,installed,platform,install_path,size_bytes,playtime_minutes,\
         last_played,favourite,hidden,categories,release_date,score,date_added\r\n",
    );
    let mut cats_buf = String::new();
    for g in games {
        field(&mut out, &g.title);
        out.push(',');
        field(&mut out, &g.store);
        out.push(',');
        field(&mut out, &g.app_name);
        let _ = write!(out, ",{},", g.installed);
        field(&mut out, &g.platform);
        out.push(',');
        field(&mut out, &g.install_path);
        let _ = write!(out, ",{},{},", g.size_bytes, g.playtime_minutes);
        field(&mut out, &g.last_played);
        let _ = write!(out, ",{},{},", g.favourite, g.hidden);
        cats_buf.clear();
        for (ix, cat) in g.categories.iter().enumerate() {
            if ix > 0 {
                cats_buf.push_str("; ");
            }
            cats_buf.push_str(cat);
        }
        field(&mut out, &cats_buf);
        out.push(',');
        field(&mut out, &g.release_date);
        out.push(',');
        if let Some(score) = g.score {
            let _ = write!(out, "{score}");
        }
        out.push(',');
        field(&mut out, &g.date_added);
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests;

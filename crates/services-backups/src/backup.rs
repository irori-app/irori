//! Backups of what the user set up in Irori, as one JSON file, and exports of
//! the game list.
//!
//! A backup holds up to five parts: the app settings, per-game settings,
//! library data (favourites, hidden games, categories, play statuses,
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
pub use bundle::LibraryPrefixesEstimate;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::game::{GameOverrides, PlaytimeRecord};
use irori_core::{
    AppSettings, GameId, GameSettingsOverrides, InstallPlatform, Runner, json_store, util,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use irori_services::{CategoryLook, LeftOff, SmartCategory, StatusHistory, UserData};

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

/// Which parts of a backup to write or restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupParts {
    pub settings: bool,
    pub game_settings: bool,
    pub library: bool,
    pub playtime: bool,
    /// Where store games were installed, to attach them again.
    pub installs: bool,
}

impl BackupParts {
    pub const ALL: BackupParts = BackupParts {
        settings: true,
        game_settings: true,
        library: true,
        playtime: true,
        installs: true,
    };

    pub fn any(self) -> bool {
        self.settings || self.game_settings || self.library || self.playtime || self.installs
    }
}

/// A store game installed when the backup was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstallRecord {
    /// `GameId::key()`.
    pub game: String,
    pub title: String,
    pub path: String,
    pub platform: InstallPlatform,
}

/// What a path a restore needs is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// A game's install folder.
    Install,
    /// A game's (or the defaults') Wine prefix.
    Prefix,
    /// A game's (or the defaults') Wine or Proton build.
    WineBuild,
}

/// One path a restore needs, checked on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCheck {
    pub kind: PathKind,
    /// The game it belongs to; `None` for the defaults.
    pub game: Option<GameId>,
    pub title: String,
    /// As the backup wrote it.
    pub original: String,
    /// After the remaps (for a Wine build, its name).
    pub path: String,
    pub found: bool,
}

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

/// One Wine/Proton prefix included inside a `.tar.zst` library backup bundle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupPrefixEntry {
    /// Entry path inside the `.tar.zst` bundle (`prefixes/<slug>.tar.zst`).
    pub archive_entry: String,
    /// Human-readable folder name.
    pub name: String,
    /// Original prefix path on the source machine (remapped on restore).
    pub original_path: String,
    /// Estimated uncompressed payload bytes when packed.
    pub payload_bytes: u64,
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

impl Svc {
    /// Setting overrides of every game in the library, or ever seen in it
    /// (the library is still empty while Irori starts).
    fn all_game_overrides(&self) -> Vec<(GameId, GameSettingsOverrides)> {
        let mut ids: BTreeSet<GameId> = self.library().all_games().map(|g| g.id()).collect();
        ids.extend(
            self.userdata
                .snapshot()
                .first_seen
                .keys()
                .filter_map(|k| game_id(k)),
        );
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

    /// Write a backup of the chosen parts to `path`.
    pub fn write_backup(&self, path: &Path, parts: BackupParts) -> Result<()> {
        let backup = self.create_backup(parts)?;
        let text = serde_json::to_string_pretty(&backup)?;
        json_store::write_bytes(path, text.as_bytes())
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
        let backup: Backup =
            irori_core::json_store::from_str(&text).context("This file is not an Irori backup")?;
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

/// Add a backup's library data: favourites, hidden games and category
/// members are added to what is there; custom titles, art and ratings from
/// the backup replace the current ones of the same game. A play status is
/// taken when it was set later than the current one, and a goal only for a
/// year without one. A journal note is taken when it was written later than
/// the current one of its id. Smart categories and the looks of manual ones come
/// back where none of that id or name is left; ones edited since are kept.
fn merge_library(d: &mut UserData, lib: &LibraryBackup) {
    d.favourites.extend(lib.favourites.iter().cloned());
    d.hidden.extend(lib.hidden.iter().cloned());
    for (name, games) in &lib.categories {
        d.categories
            .entry(name.clone())
            .or_default()
            .extend(games.iter().cloned());
    }
    for (key, o) in &lib.overrides {
        if !o.is_empty() {
            d.overrides.insert(key.clone(), o.clone());
        }
    }
    for (key, record) in &lib.play_status {
        let newer = d
            .play_status
            .get(key)
            .is_none_or(|current| later(&record.since, &current.since));
        if newer {
            d.play_status.insert(key.clone(), record.clone());
        }
    }
    irori_services::play_status::merge_history(&mut d.status_history, &lib.status_history);
    for (year, goal) in &lib.backlog_goals {
        d.backlog_goals.entry(*year).or_insert(*goal);
    }
    for (key, stars) in &lib.ratings {
        if *stars > 0 {
            d.ratings.insert(
                key.clone(),
                (*stars).min(irori_services::userdata::MAX_RATING),
            );
        }
    }
    let notes = irori_services::journal::read(lib.journal.clone(), lib.legacy_journal.clone());
    irori_services::journal::merge(&mut d.journal, &notes);
    for (key, left) in &lib.left_off {
        let newer = d
            .left_off
            .get(key)
            .is_none_or(|current| later(&left.updated, &current.updated));
        if newer && !left.text.trim().is_empty() {
            d.left_off.insert(key.clone(), left.clone());
        }
    }
    for (id, smart) in &lib.smart_categories {
        d.smart_categories
            .entry(id.clone())
            .or_insert_with(|| smart.clone());
    }
    for (name, look) in &lib.category_looks {
        if d.categories.contains_key(name) {
            d.category_looks
                .entry(name.clone())
                .or_insert_with(|| look.clone());
        }
    }
    // A rule made since the backup stays as it is now.
    d.field_rules.merge_missing(&lib.field_rules);
}

/// Whether RFC 3339 time `a` is after `b`; unreadable times are never later.
pub(crate) fn later(a: &str, b: &str) -> bool {
    let parse = |t: &str| chrono::DateTime::parse_from_rfc3339(t).ok();
    match (parse(a), parse(b)) {
        (Some(a), Some(b)) => a > b,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Keep, per game, the larger counted time and the widest first/last
/// played span. The user's own edit of a game's time stays as it is here,
/// else the backup's comes back; it is applied to the counted time, so it
/// never counts twice.
fn merge_playtime(user: &mut irori_services::userdata::UserData, backup: &PlaytimeBackup) {
    use irori_services::userdata::{adjusted, record_seconds};
    for (key, b) in &backup.records {
        let backup_adjust = backup.adjust.get(key).copied().unwrap_or(0);
        let counted_backup = adjusted(record_seconds(b), -backup_adjust);
        let counted = user.counted_seconds(key).max(counted_backup);
        let adjust = *user
            .playtime_adjust
            .entry(key.clone())
            .or_insert(backup_adjust);
        if adjust == 0 {
            user.playtime_adjust.remove(key);
        }
        let c = user.playtime.entry(key.clone()).or_default();
        let seconds = adjusted(counted, adjust);
        irori_services::playtime_sync::merge_backup_playtime_record(c, b, seconds);
    }
}

/// Both histories without duplicates, oldest first.
fn merge_sessions(mut current: Vec<Session>, backup: &[Session]) -> Vec<Session> {
    let to_add: Vec<usize> = {
        let mut seen: std::collections::HashSet<(&str, &str)> = current
            .iter()
            .map(|s| (s.game.as_str(), s.started.as_str()))
            .collect();
        backup
            .iter()
            .enumerate()
            .filter_map(|(ix, s)| {
                seen.insert((s.game.as_str(), s.started.as_str()))
                    .then_some(ix)
            })
            .collect()
    };
    current.reserve(to_add.len());
    for ix in to_add {
        if let Some(s) = backup.get(ix) {
            current.push(s.clone());
        }
    }
    irori_core::util::sort_by(&mut current, |a, b| a.started.cmp(&b.started));
    current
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

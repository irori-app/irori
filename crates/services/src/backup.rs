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

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::game::{GameOverrides, PlaytimeRecord};
use irori_core::{
    AppSettings, GameId, GameSettingsOverrides, InstallPlatform, Runner, json_store, util,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Backend;
use crate::backup_paths::{self, BackupOrigin, Remap};
use crate::journal::Journal;
use crate::play_status::PlayStatusRecord;
use crate::sessions::{self, Session};

/// Marks a file as an Irori backup.
const FORMAT: &str = "irori-backup";
/// Newest layout this version reads and writes.
const VERSION: u32 = 1;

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
    pub status_history: crate::StatusHistory,
    pub backlog_goals: BTreeMap<i32, u32>,
    pub ratings: BTreeMap<String, u8>,
    /// Journal notes, several a day.
    #[serde(rename = "journal_notes")]
    pub journal: Journal,
    /// Where the user left off in each game.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub left_off: BTreeMap<String, crate::LeftOff>,
    /// One note per day: what backups made before several notes a day
    /// hold, and in newer ones the notes' mirror for an older Irori.
    /// Restored as `journal::read` reads a library file.
    #[serde(rename = "journal", skip_serializing_if = "BTreeMap::is_empty")]
    pub legacy_journal: crate::journal::LegacyJournal,
    /// Categories filled from rules, by id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub smart_categories: BTreeMap<String, crate::SmartCategory>,
    /// Pins and colours of manual categories.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub category_looks: BTreeMap<String, crate::CategoryLook>,
    /// Genres and companies renamed, merged or removed across the library.
    #[serde(skip_serializing_if = "crate::field_rules::FieldRules::is_empty")]
    pub field_rules: crate::field_rules::FieldRules,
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
}

impl Backup {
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

impl Backend {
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
                legacy_journal: crate::journal::mirror(&user.journal),
                smart_categories: user.smart_categories.clone(),
                category_looks: user.category_looks.clone(),
                field_rules: user.field_rules.clone(),
            }),
            playtime: parts.playtime.then(|| PlaytimeBackup {
                records: user.playtime.clone(),
                adjust: user.playtime_adjust.clone(),
                sessions: sessions::read_all(),
            }),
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

    /// Read and check a backup file.
    pub fn read_backup(path: &Path) -> Result<Backup> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        let backup: Backup =
            serde_json::from_str(&text).context("This file is not an Irori backup")?;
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
            let mut settings: AppSettings = serde_json::from_value(value.clone())
                .context("The settings in this backup could not be read")?;
            let current = self.settings.app();
            if value.get("steamGridDbApiKey").is_none() {
                settings.legacy_steam_grid_db_api_key =
                    current.legacy_steam_grid_db_api_key.clone();
            }
            settings.backups = current.backups.clone();
            settings.sync = current.sync.clone();
            settings.sunshine = current.sunshine.clone();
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
                    crate::settings_migration::keep_whole_lists(
                        &mut overrides,
                        &self.settings.app().game,
                    );
                }
                self.settings.replace_overrides(&id, overrides);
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
            let _playtime = self.sync.playtime_guard();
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
        library
            .games
            .iter()
            .map(|g| {
                let key = g.id().key();
                let record = user.playtime.get(&key);
                let mut categories: Vec<String> = user
                    .categories
                    .iter()
                    .filter(|(_, games)| games.contains(&key))
                    .map(|(name, _)| name.clone())
                    .collect();
                categories.sort();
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
                    favourite: user.favourites.contains(&key),
                    hidden: user.hidden.contains(&key),
                    categories,
                    release_date: g.release_date.clone().unwrap_or_default(),
                    score: g.rating,
                    date_added: g
                        .date_added
                        .clone()
                        .or_else(|| user.first_seen.get(&key).cloned())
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
fn merge_library(d: &mut crate::UserData, lib: &LibraryBackup) {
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
    crate::play_status::merge_history(&mut d.status_history, &lib.status_history);
    for (year, goal) in &lib.backlog_goals {
        d.backlog_goals.entry(*year).or_insert(*goal);
    }
    for (key, stars) in &lib.ratings {
        if *stars > 0 {
            d.ratings
                .insert(key.clone(), (*stars).min(crate::userdata::MAX_RATING));
        }
    }
    let notes = crate::journal::read(lib.journal.clone(), lib.legacy_journal.clone());
    crate::journal::merge(&mut d.journal, &notes);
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
fn merge_playtime(user: &mut crate::userdata::UserData, backup: &PlaytimeBackup) {
    use crate::userdata::{adjusted, record_seconds};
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
        c.total_minutes = seconds / 60;
        c.extra_seconds = seconds % 60;
        c.last_played = c.last_played.clone().max(b.last_played.clone());
        c.first_played = match (c.first_played.clone(), b.first_played.clone()) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        };
    }
}

/// Both histories without duplicates, oldest first.
fn merge_sessions(current: Vec<Session>, backup: &[Session]) -> Vec<Session> {
    let mut seen: BTreeSet<(String, String)> = current
        .iter()
        .map(|s| (s.game.clone(), s.started.clone()))
        .collect();
    let mut all = current;
    for s in backup {
        if seen.insert((s.game.clone(), s.started.clone())) {
            all.push(s.clone());
        }
    }
    all.sort_by(|a, b| a.started.cmp(&b.started));
    all
}

/// The games as CSV with a header row (RFC 4180 quoting; categories joined
/// by `; `).
pub fn to_csv(games: &[ExportedGame]) -> String {
    fn field(out: &mut String, value: &str) {
        if value.contains([',', '"', '\n', '\r']) {
            out.push('"');
            out.push_str(&value.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(value);
        }
    }
    let mut out = String::from(
        "title,store,app_name,installed,platform,install_path,size_bytes,playtime_minutes,\
         last_played,favourite,hidden,categories,release_date,score,date_added\r\n",
    );
    for g in games {
        let values = [
            g.title.clone(),
            g.store.clone(),
            g.app_name.clone(),
            g.installed.to_string(),
            g.platform.clone(),
            g.install_path.clone(),
            g.size_bytes.to_string(),
            g.playtime_minutes.to_string(),
            g.last_played.clone(),
            g.favourite.to_string(),
            g.hidden.to_string(),
            g.categories.join("; "),
            g.release_date.clone(),
            g.score.map(|s| s.to_string()).unwrap_or_default(),
            g.date_added.clone(),
        ];
        for (ix, v) in values.iter().enumerate() {
            if ix > 0 {
                out.push(',');
            }
            field(&mut out, v);
        }
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(game: &str, started: &str) -> Session {
        Session {
            game: game.into(),
            started: started.into(),
            seconds: 60,
            crashed: false,
            exit_code: None,
        }
    }

    #[test]
    fn library_merges_without_losing_current_data() {
        let mut d = crate::UserData::default();
        d.favourites.insert("gog:1".into());
        d.categories
            .entry("RPG".into())
            .or_default()
            .insert("gog:1".into());
        let lib = LibraryBackup {
            favourites: ["gog:2".to_string()].into(),
            categories: [("RPG".to_string(), ["gog:3".to_string()].into())].into(),
            overrides: [(
                "gog:1".to_string(),
                GameOverrides {
                    title: Some("Mine".into()),
                    ..Default::default()
                },
            )]
            .into(),
            ratings: [("gog:1".to_string(), 4), ("gog:2".to_string(), 9)].into(),
            ..Default::default()
        };
        merge_library(&mut d, &lib);
        assert_eq!(d.favourites.len(), 2);
        assert_eq!(d.categories["RPG"].len(), 2);
        assert_eq!(d.overrides["gog:1"].title.as_deref(), Some("Mine"));
        assert_eq!(d.ratings["gog:1"], 4);
        assert_eq!(d.ratings["gog:2"], crate::userdata::MAX_RATING);
    }

    #[test]
    fn smart_categories_and_looks_survive_a_backup_and_restore() {
        let smart: crate::SmartCategory = serde_json::from_str(
            r#"{"name": "Short", "match": "any", "colour": "blue",
                "rules": [{"rule": "hltb", "maxHours": 8},
                          {"rule": "moonPhase", "phase": "full"}],
                "leaveOut": [], "sharedWith": ["friend"]}"#,
        )
        .unwrap();
        let mut user = crate::UserData::default();
        user.categories.insert("RPG".into(), BTreeSet::new());
        user.smart_categories.insert("s-1".into(), smart.clone());
        let look = crate::CategoryLook {
            pinned: true,
            ..Default::default()
        };
        user.category_looks.insert("RPG".into(), look.clone());
        let lib = LibraryBackup {
            categories: user.categories.clone(),
            smart_categories: user.smart_categories.clone(),
            category_looks: user.category_looks.clone(),
            ..Default::default()
        };
        let text = serde_json::to_string(&lib).unwrap();
        let back: LibraryBackup = serde_json::from_str(&text).unwrap();
        assert_eq!(back, lib);

        let mut d = crate::UserData::default();
        // One edited since the backup stays as it is now.
        let mut edited = smart.clone();
        edited.name = "Shorter".into();
        d.smart_categories.insert("s-1".into(), edited.clone());
        merge_library(&mut d, &back);
        assert_eq!(d.smart_categories["s-1"], edited);
        assert_eq!(d.category_looks["RPG"], look);

        let mut d = crate::UserData::default();
        merge_library(&mut d, &back);
        assert_eq!(d.smart_categories["s-1"], smart);
        let again = serde_json::to_value(&d.smart_categories["s-1"]).unwrap();
        assert_eq!(again["sharedWith"][0], "friend");
        assert_eq!(again["rules"][1]["phase"], "full");
    }

    #[test]
    fn field_rules_survive_a_backup_and_restore() {
        use crate::field_rules::Field;
        let mut user = crate::UserData::default();
        user.field_rules
            .set(Field::Genre, "Role-playing (RPG)", Some("RPG"));
        user.field_rules.set(Field::Company, "Unknown", Some(""));
        let lib = LibraryBackup {
            field_rules: user.field_rules.clone(),
            ..Default::default()
        };
        let back: LibraryBackup =
            serde_json::from_str(&serde_json::to_string(&lib).unwrap()).unwrap();
        assert_eq!(back, lib);

        let mut d = crate::UserData::default();
        // A rule changed since the backup keeps its current value.
        d.field_rules
            .set(Field::Genre, "Role-playing (RPG)", Some("Role-playing"));
        merge_library(&mut d, &back);
        assert_eq!(
            d.field_rules.rule(Field::Genre, "Role-playing (RPG)"),
            Some("Role-playing")
        );
        assert_eq!(d.field_rules.rule(Field::Company, "unknown"), Some(""));
    }

    #[test]
    fn journal_notes_travel_with_the_library_part() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 2).unwrap();
        let mut journal = Journal::new();
        journal.entry("gog:1".into()).or_default().insert(
            day,
            vec![crate::JournalEntry {
                id: "n1".into(),
                text: "Found the hidden lift".into(),
                updated: "2026-11-02T20:00:00Z".into(),
                ..Default::default()
            }],
        );
        let backup = Backup {
            library: Some(LibraryBackup {
                journal: journal.clone(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let text = serde_json::to_string(&backup).unwrap();
        let back: Backup = serde_json::from_str(&text).unwrap();
        let mut d = crate::UserData::default();
        merge_library(&mut d, back.library.as_ref().unwrap());
        assert_eq!(d.journal, journal);
        // Backups from before the journal restore without notes.
        let old: LibraryBackup = serde_json::from_str(r#"{"favourites":["gog:1"]}"#).unwrap();
        assert!(old.journal.is_empty());
        // Backups from before several notes a day restore their day notes.
        let old: LibraryBackup = serde_json::from_str(
            r#"{"journal":{"gog:2":{"2026-11-01":{"text":"Old note","updated":"2026-11-01T20:00:00Z"}}}}"#,
        )
        .unwrap();
        merge_library(&mut d, &old);
        let notes = d.journal_day(
            "gog:2",
            chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
        );
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].text, "Old note");
        assert_eq!(d.journal["gog:1"], journal["gog:1"]);
    }

    #[test]
    fn play_statuses_merge_by_date_and_goals_never_replace_current_ones() {
        use crate::play_status::PlayStatus;
        let record = |status, since: &str| PlayStatusRecord {
            status,
            since: since.into(),
        };
        let mut d = crate::UserData::default();
        d.play_status.insert(
            "gog:1".into(),
            record(PlayStatus::Beaten, "2026-10-01T10:00:00Z"),
        );
        d.play_status.insert(
            "gog:2".into(),
            record(PlayStatus::Playing, "2026-01-01T10:00:00Z"),
        );
        d.backlog_goals.insert(2026, 12);
        let lib = LibraryBackup {
            play_status: [
                (
                    "gog:1".to_string(),
                    record(PlayStatus::Playing, "2026-09-01T10:00:00+02:00"),
                ),
                (
                    "gog:2".to_string(),
                    record(PlayStatus::Abandoned, "2026-03-01T10:00:00Z"),
                ),
                (
                    "gog:3".to_string(),
                    record(PlayStatus::PlanToPlay, "2025-03-01T10:00:00Z"),
                ),
            ]
            .into(),
            backlog_goals: [(2026, 4), (2025, 6)].into(),
            ..Default::default()
        };
        merge_library(&mut d, &lib);
        assert_eq!(d.play_status["gog:1"].status, PlayStatus::Beaten);
        assert_eq!(d.play_status["gog:2"].status, PlayStatus::Abandoned);
        assert_eq!(d.play_status["gog:3"].status, PlayStatus::PlanToPlay);
        assert_eq!(d.backlog_goals, [(2025, 6), (2026, 12)].into());
    }

    #[test]
    fn playtime_keeps_the_larger_total_and_the_full_span() {
        let current = BTreeMap::from([(
            "gog:1".to_string(),
            PlaytimeRecord {
                total_minutes: 120,
                extra_seconds: 0,
                last_played: Some("2026-10-23T10:00:00Z".into()),
                first_played: Some("2026-05-01T10:00:00Z".into()),
            },
        )]);
        let backup = BTreeMap::from([
            (
                "gog:1".to_string(),
                PlaytimeRecord {
                    total_minutes: 90,
                    extra_seconds: 30,
                    last_played: Some("2026-09-01T10:00:00Z".into()),
                    first_played: Some("2025-01-01T10:00:00Z".into()),
                },
            ),
            (
                "gog:2".to_string(),
                PlaytimeRecord {
                    total_minutes: 5,
                    ..Default::default()
                },
            ),
        ]);
        let mut user = crate::userdata::UserData {
            playtime: current,
            ..Default::default()
        };
        merge_playtime(
            &mut user,
            &PlaytimeBackup {
                records: backup,
                ..Default::default()
            },
        );
        let one = &user.playtime["gog:1"];
        assert_eq!(one.total_minutes, 120);
        assert_eq!(one.last_played.as_deref(), Some("2026-10-23T10:00:00Z"));
        assert_eq!(one.first_played.as_deref(), Some("2025-01-01T10:00:00Z"));
        assert_eq!(user.playtime["gog:2"].total_minutes, 5);
    }

    #[test]
    fn an_edited_playtime_restores_without_counting_twice() {
        // The backup: 60 counted minutes the user set to 600.
        let mut saved = crate::userdata::UserData::default();
        saved.playtime.insert(
            "gog:1".into(),
            PlaytimeRecord {
                total_minutes: 60,
                ..Default::default()
            },
        );
        saved.set_playtime("gog:1", Some(600 * 60));
        let backup = PlaytimeBackup {
            records: saved.playtime.clone(),
            adjust: saved.playtime_adjust.clone(),
            ..Default::default()
        };
        // Restored on a computer that counted 90 minutes itself.
        let mut user = crate::userdata::UserData::default();
        user.playtime.insert(
            "gog:1".into(),
            PlaytimeRecord {
                total_minutes: 90,
                ..Default::default()
            },
        );
        merge_playtime(&mut user, &backup);
        assert_eq!(user.playtime["gog:1"].total_minutes, 90 + 540);
        assert_eq!(user.counted_seconds("gog:1"), 90 * 60);
        // Restoring twice changes nothing.
        merge_playtime(&mut user, &backup);
        assert_eq!(user.playtime["gog:1"].total_minutes, 90 + 540);
    }

    #[test]
    fn sessions_merge_without_duplicates_in_order() {
        let merged = merge_sessions(
            vec![
                session("gog:1", "2026-10-02"),
                session("gog:1", "2026-10-03"),
            ],
            &[
                session("gog:1", "2026-10-02"),
                session("gog:2", "2026-10-01"),
            ],
        );
        let starts: Vec<&str> = merged.iter().map(|s| s.started.as_str()).collect();
        assert_eq!(starts, ["2026-10-01", "2026-10-02", "2026-10-03"]);
    }

    #[test]
    fn csv_quotes_what_needs_it() {
        let game = ExportedGame {
            title: "Baldur's Gate: \"Enhanced\", Edition".into(),
            store: "GOG".into(),
            app_name: "1".into(),
            installed: true,
            platform: "Windows".into(),
            install_path: "/games/bg".into(),
            size_bytes: 10,
            playtime_minutes: 61,
            last_played: String::new(),
            favourite: true,
            hidden: false,
            categories: vec!["RPG".into(), "Classics".into()],
            release_date: "1998-12-21".into(),
            score: Some(91),
            date_added: String::new(),
        };
        let csv = to_csv(&[game]);
        let row = csv.lines().nth(1).unwrap();
        assert!(row.starts_with("\"Baldur's Gate: \"\"Enhanced\"\", Edition\",GOG,1,true,"));
        assert!(row.contains(",RPG; Classics,1998-12-21,91,"));
        assert_eq!(csv.lines().count(), 2);
    }

    #[test]
    fn backups_round_trip_and_reject_other_files() {
        let backup = Backup {
            format: FORMAT.into(),
            version: VERSION,
            library: Some(LibraryBackup::default()),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.json");
        std::fs::write(&path, serde_json::to_string(&backup).unwrap()).unwrap();
        let read = Backend::read_backup(&path).unwrap();
        assert_eq!(read, backup);
        assert!(read.parts().library && !read.parts().settings);
        std::fs::write(&path, "{\"format\": \"something\"}").unwrap();
        assert!(Backend::read_backup(&path).is_err());
        let newer = Backup {
            version: VERSION + 1,
            ..backup
        };
        std::fs::write(&path, serde_json::to_string(&newer).unwrap()).unwrap();
        assert!(Backend::read_backup(&path).is_err());
    }
}

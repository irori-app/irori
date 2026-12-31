//! History of play sessions: one JSON object per line in
//! `state/sessions.jsonl`. Appending keeps a long history cheap to write; the
//! totals in `library.json` stay the source of truth for playtime.
//!
//! How often and how long each game was played ([`SessionStats`]) is read
//! from the history once (`load_stats`, off the UI thread) and then kept
//! in step by every append and replace, so sorting and smart categories
//! read it from memory.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::Paths;
use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

/// How precisely a session's start time is known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionPrecision {
    #[default]
    Exact,
    Day,
    Month,
}

impl SessionPrecision {
    fn is_exact(&self) -> bool {
        *self == Self::Exact
    }
}

/// One finished session of one game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// `GameId::key()` of the game.
    pub game: String,
    /// RFC 3339 time the game was launched.
    pub started: String,
    /// How long it ran.
    pub seconds: u64,
    /// It exited with an error within seconds of starting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub crashed: bool,
    /// Exit code of a crashed session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Logged manually rather than tracked from a launch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
    /// Date granularity of `started`.
    #[serde(default, skip_serializing_if = "SessionPrecision::is_exact")]
    pub precision: SessionPrecision,
    /// Stable identifier for manual entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_id: Option<String>,
}

fn file() -> PathBuf {
    Paths::get().state_dir().join("sessions.jsonl")
}

/// Add a session to the history.
pub fn append(session: &Session) -> Result<()> {
    let _held = STATS_WRITE.lock();
    append_to(&file(), session)?;
    let current = stats();
    if current.loaded {
        let mut next = (*current).clone();
        next.add(session);
        publish(next);
    }
    Ok(())
}

/// Every recorded session, oldest first. Lines that do not parse (a write
/// cut short) are skipped.
pub fn read_all() -> Vec<Session> {
    read_from(&file())
}

/// Replace the whole history (a restore merged another one into it).
pub fn replace_all(list: &[Session]) -> Result<()> {
    let _held = STATS_WRITE.lock();
    save_locked(list)
}

fn save_locked(list: &[Session]) -> Result<()> {
    let mut text = String::new();
    for s in list {
        text.push_str(&serde_json::to_string(s)?);
        text.push('\n');
    }
    irori_core_io::json_store::write_bytes(&file(), text.as_bytes())?;
    publish(SessionStats::from_sessions(list));
    Ok(())
}

/// Newest first, keeping only the requested rows in memory alongside the log.
pub(crate) fn history_page(key: &str, start: usize, count: usize) -> Result<(usize, Vec<Session>)> {
    let text = match std::fs::read_to_string(file()) {
        Ok(s) => s,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok((0, Vec::new())),
        Err(err) => return Err(err.into()),
    };
    let mut items = Vec::new();
    let mut total = 0;
    for row in text
        .lines()
        .rev()
        .filter_map(|line| irori_core_io::json_store::from_str::<Session>(line).ok())
        .filter(|row| row.game == key)
    {
        if total >= start && items.len() < count {
            items.push(row);
        }
        total += 1;
    }
    Ok((total, items))
}

/// Insert one extension-supplied manual session under the same writer lock
/// as local launches. Preserve chronological order and refuse to rewrite
/// partially damaged logs. A repeated id never increases play time twice.
pub(crate) fn insert_import(record: &Session) -> Result<bool> {
    let _held = STATS_WRITE.lock();
    anyhow::ensure!(
        record.manual
            && record
                .manual_id
                .as_ref()
                .is_some_and(|id| id.starts_with("ext-")),
        "manual id required"
    );
    let text = match std::fs::read_to_string(file()) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    let mut list = text
        .lines()
        .filter(|s| !s.trim().is_empty())
        .map(irori_core_io::json_store::from_str::<Session>)
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(old) = list.iter().find(|r| r.manual_id == record.manual_id) {
        anyhow::ensure!(old == record, "session id conflict");
        return Ok(false);
    }
    let stamp = irori_core::util::parse_rfc3339(&record.started);
    let at = list.partition_point(|r| irori_core::util::parse_rfc3339(&r.started) <= stamp);
    list.insert(at, record.clone());
    save_locked(&list)?;
    Ok(true)
}

/// Give the sessions of the game `from` to the game `to` (keys of
/// [`irori_core::GameId`]), for one game that now has another library entry.
/// Leaves the file alone when `from` has none.
pub fn move_game(from: &str, to: &str) -> Result<()> {
    let mut list = read_all();
    if rekey(&mut list, from, to) {
        replace_all(&list)?;
    }
    Ok(())
}

/// Point the sessions of `from` at `to`; whether any was.
fn rekey(list: &mut [Session], from: &str, to: &str) -> bool {
    let mut moved = false;
    for s in list.iter_mut().filter(|s| s.game == from) {
        s.game = to.to_string();
        moved = true;
    }
    moved
}

/// How often and how long one game was played.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Plays {
    /// Sessions, not counting starts that failed within seconds.
    pub count: u32,
    /// Seconds those sessions lasted.
    pub seconds: u64,
    /// Whether the most recently recorded session crashed on start.
    pub last_crashed: bool,
}

impl Plays {
    /// The average session in whole minutes; `None` before the first.
    pub(crate) fn average_minutes(&self) -> Option<u64> {
        (self.count > 0).then(|| self.seconds / u64::from(self.count) / 60)
    }
}

/// [`Plays`] per game key, from the whole history.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionStats {
    /// Changes with every change, so cached answers know to look again.
    pub revision: u64,
    /// Whether the history was read; before that no game's plays are
    /// known, which isn't "never played".
    pub loaded: bool,
    games: HashMap<String, Plays>,
}

impl SessionStats {
    /// The stats of `list`, as read.
    pub fn from_sessions(list: &[Session]) -> Self {
        let mut stats = SessionStats {
            loaded: true,
            ..Default::default()
        };
        for s in list {
            stats.add(s);
        }
        stats
    }

    fn add(&mut self, session: &Session) {
        if session.manual {
            return;
        }
        // A start that failed isn't a time the game was played, but remember
        // that the last attempt crashed so first-launch setup stays offered.
        let plays = self.games.entry(session.game.clone()).or_default();
        if session.crashed {
            plays.last_crashed = true;
            return;
        }
        plays.count += 1;
        plays.seconds += session.seconds;
        plays.last_crashed = false;
    }

    /// The plays of game `key`: zero for a game never played, `None` while
    /// the history isn't read.
    pub fn get(&self, key: &str) -> Option<Plays> {
        self.loaded
            .then(|| self.games.get(key).copied().unwrap_or_default())
    }
}

static STATS: Lazy<RwLock<Arc<SessionStats>>> = Lazy::new(Default::default);
/// Held while the history file and the stats change together.
static STATS_WRITE: Lazy<Mutex<()>> = Lazy::new(Default::default);

fn publish(mut stats: SessionStats) {
    let mut current = STATS.write();
    stats.revision = current.revision + 1;
    *current = Arc::new(stats);
}

/// The stats as last read or kept; empty and not `loaded` until
/// `load_stats` ran. Reads nothing from disk.
pub fn stats() -> Arc<SessionStats> {
    STATS.read().clone()
}

/// Read the history into [`stats`]. Blocking: call it off the UI thread
/// and the async runtime.
pub fn load_stats() {
    let _held = STATS_WRITE.lock();
    publish(SessionStats::from_sessions(&read_all()));
}

fn append_to(path: &Path, session: &Session) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_string(session)?;
    line.push('\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())?;
    Ok(())
}

fn read_from(path: &Path) -> Vec<Session> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| irori_core_io::json_store::from_str(line).ok())
        .collect()
}

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod tests;

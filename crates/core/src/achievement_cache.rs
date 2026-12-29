//! A store's achievement answers kept on disk in a SQLite WAL database keyed
//! by `(app, language)`, each with the Unix timestamp it was fetched.
//!
//! Fresh entries are served without asking the store; stale ones stand in while
//! it can't be reached. All SQLite I/O runs on `spawn_blocking`. Existing
//! legacy JSON cache files (`<name>.json`) are migrated once automatically into
//! `<name>.sqlite` on first open so users lose no cached data.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use parking_lot::Mutex;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use crate::game::Achievement;
use crate::{json_store, util};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct LegacyEntry {
    at: u64,
    list: Vec<Achievement>,
}

/// A cached answer and whether it is younger than the cache's age limit.
#[derive(Debug, Clone, PartialEq)]
pub struct Cached {
    pub list: Vec<Achievement>,
    pub fresh: bool,
}

/// The achievement cache of one store, backed by SQLite in WAL mode.
#[derive(Clone)]
pub struct AchievementCache {
    path: PathBuf,
    db_path: PathBuf,
    max_age_secs: u64,
    conn: Arc<Mutex<Option<Connection>>>,
}

impl fmt::Debug for AchievementCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AchievementCache")
            .field("path", &self.path)
            .field("db_path", &self.db_path)
            .field("max_age_secs", &self.max_age_secs)
            .finish()
    }
}

fn db_path_for(path: &Path) -> PathBuf {
    let is_sqlite = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("sqlite") || e.eq_ignore_ascii_case("db"));
    if is_sqlite {
        path.to_path_buf()
    } else {
        path.with_extension("sqlite")
    }
}

fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(base.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn remove_if_present(path: &Path) {
    if let Err(e) = std::fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing achievement cache file {}: {e}", path.display());
    }
}

fn open_and_init(legacy_path: &Path, db_path: &Path) -> anyhow::Result<Connection> {
    if let Some(parent) = db_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating achievement cache dir {}", parent.display()))?;
    }
    let mut conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )
    .with_context(|| format!("opening achievement cache {}", db_path.display()))?;

    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;
         CREATE TABLE IF NOT EXISTS achievement_cache (
             app TEXT NOT NULL,
             language TEXT NOT NULL,
             fetched_at INTEGER NOT NULL,
             payload TEXT NOT NULL,
             PRIMARY KEY (app, language)
         );
         CREATE TABLE IF NOT EXISTS cache_meta (
             key TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );",
    )
    .context("initializing achievement cache schema")?;

    let migrated: Option<String> = conn
        .query_row(
            "SELECT value FROM cache_meta WHERE key = 'migrated_json'",
            [],
            |row| row.get(0),
        )
        .optional()
        .context("checking achievement cache migration state")?;

    if migrated.is_none() {
        let tx = conn
            .transaction()
            .context("starting achievement cache migration transaction")?;
        if legacy_path != db_path && legacy_path.is_file() {
            let legacy: HashMap<String, LegacyEntry> = json_store::read_or_default(legacy_path);
            let mut stmt = tx
                .prepare(
                    "INSERT OR IGNORE INTO achievement_cache (app, language, fetched_at, payload)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .context("preparing legacy achievement cache insert")?;
            for (compound, entry) in legacy {
                let Some((app, lang)) = compound.rsplit_once(':') else {
                    continue;
                };
                if let Ok(payload) = serde_json::to_string(&entry.list) {
                    let fetched_at = i64::try_from(entry.at).unwrap_or(i64::MAX);
                    if let Err(e) = stmt.execute(params![app, lang, fetched_at, payload]) {
                        tracing::warn!("migrating achievement cache entry {app}:{lang}: {e:#}");
                    }
                }
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO cache_meta (key, value) VALUES ('migrated_json', '1')",
            [],
        )
        .context("recording achievement cache migration marker")?;
        tx.commit()
            .context("committing achievement cache migration")?;
    }

    Ok(conn)
}

fn with_conn<T>(
    slot: &Mutex<Option<Connection>>,
    legacy_path: &Path,
    db_path: &Path,
    f: impl FnOnce(&mut Connection) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let mut guard = slot.lock();
    if guard.is_none() {
        *guard = Some(open_and_init(legacy_path, db_path)?);
    }
    let Some(conn) = guard.as_mut() else {
        anyhow::bail!("achievement cache connection unavailable");
    };
    match f(conn) {
        Ok(v) => Ok(v),
        Err(e) => {
            *guard = None;
            Err(e)
        }
    }
}

impl AchievementCache {
    pub fn new(path: impl Into<PathBuf>, max_age_secs: u64) -> Self {
        let path = path.into();
        let db_path = db_path_for(&path);
        Self {
            path,
            db_path,
            max_age_secs,
            conn: Arc::new(Mutex::new(None)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// The cached list of `app` in `language`, if any.
    pub async fn get(&self, app: &str, language: &str) -> Option<Cached> {
        let slot = self.conn.clone();
        let legacy_path = self.path.clone();
        let db_path = self.db_path.clone();
        let app = app.to_owned();
        let language = language.to_owned();
        let max_age_secs = self.max_age_secs;

        let res = crate::task::spawn_blocking(move || {
            with_conn(&slot, &legacy_path, &db_path, |conn| {
                let row: Option<(i64, String)> = conn
                    .query_row(
                        "SELECT fetched_at, payload FROM achievement_cache
                         WHERE app = ?1 AND language = ?2",
                        params![app, language],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .context("reading achievement cache entry")?;
                let Some((fetched_at, payload)) = row else {
                    return Ok(None);
                };
                let list: Vec<Achievement> =
                    crate::json_store::from_str(&payload).context("parsing cached achievements")?;
                let at = u64::try_from(fetched_at).unwrap_or(0);
                Ok(Some(Cached {
                    fresh: util::unix_now().saturating_sub(at) < max_age_secs,
                    list,
                }))
            })
        })
        .await;

        match res {
            Ok(Ok(cached)) => cached,
            Ok(Err(e)) => {
                tracing::warn!("reading achievement cache: {e:#}");
                None
            }
            Err(e) => {
                tracing::warn!("achievement cache task failed: {e:#}");
                None
            }
        }
    }

    /// Keep `list` as the answer for `app` in `language`.
    pub async fn put(&self, app: &str, language: &str, list: &[Achievement]) {
        let slot = self.conn.clone();
        let legacy_path = self.path.clone();
        let db_path = self.db_path.clone();
        let app = app.to_owned();
        let language = language.to_owned();
        let list = list.to_vec();

        let res = crate::task::spawn_blocking(move || {
            let payload =
                serde_json::to_string(&list).context("serializing achievement cache entry")?;
            let now = i64::try_from(util::unix_now()).unwrap_or(i64::MAX);
            with_conn(&slot, &legacy_path, &db_path, |conn| {
                conn.execute(
                    "INSERT OR REPLACE INTO achievement_cache (app, language, fetched_at, payload)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![app, language, now, payload],
                )
                .context("writing achievement cache entry")?;
                Ok(())
            })
        })
        .await;

        if let Ok(Err(e)) = res {
            tracing::warn!("saving achievements: {e:#}");
        }
    }

    /// Mark every cached answer of `app` stale, keeping it as a stand-in.
    pub async fn forget(&self, app: &str) {
        let slot = self.conn.clone();
        let legacy_path = self.path.clone();
        let db_path = self.db_path.clone();
        let app = app.to_owned();

        let res = crate::task::spawn_blocking(move || {
            with_conn(&slot, &legacy_path, &db_path, |conn| {
                conn.execute(
                    "UPDATE achievement_cache SET fetched_at = 0 WHERE app = ?1",
                    params![app],
                )
                .context("invalidating achievement cache entries")?;
                Ok(())
            })
        })
        .await;

        if let Ok(Err(e)) = res {
            tracing::warn!("invalidating achievements: {e:#}");
        }
    }

    /// Close the database handle and remove the SQLite files (including WAL/SHM
    /// sidecars) and any legacy JSON file from disk.
    pub async fn clear(&self) {
        let slot = self.conn.clone();
        let legacy_path = self.path.clone();
        let db_path = self.db_path.clone();

        let res = crate::task::spawn_blocking(move || {
            let mut guard = slot.lock();
            *guard = None;
            remove_if_present(&db_path);
            remove_if_present(&sidecar_path(&db_path, "-wal"));
            remove_if_present(&sidecar_path(&db_path, "-shm"));
            if legacy_path != db_path {
                remove_if_present(&legacy_path);
            }
        })
        .await;

        if let Err(e) = res {
            tracing::warn!("clearing achievement cache task failed: {e:#}");
        }
    }
}

#[cfg(test)]
#[path = "achievement_cache_tests.rs"]
mod tests;

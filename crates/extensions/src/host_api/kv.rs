//! Mediated `host.kv.*` persistent SQLite storage isolated strictly per
//! `(ext_id, slot_id)`.
//!
//! Security and lifecycle invariants:
//! - Each `(ext_id, slot_id)` owns its own `kv.sqlite` inside a `0o700`
//!   directory (`<slot_config_dir>/kv/kv.sqlite`, mitigating
//!   `RUSTSEC-2026-0459` local WAL attacks).
//! - For multi-account store extensions, `<slot_config_dir>` is
//!   `SlotDirs.config` so `MultiAccountStore::remove_slot_dirs` wipes both
//!   `kv.sqlite` and `secrets.json` automatically on logout.
//! - Enforces `PRAGMA max_page_count` so the database cannot exceed 4 MiB
//!   ([`MAX_KV_DB_BYTES`]).
//! - Connections are closed deterministically when a worker hibernates or
//!   unloads via [`KvStore::close_connection`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::ExtensionStorageLayout;
use crate::ext_host::WorkerKey;

/// Maximum SQLite database size per `(ext_id, slot_id)` (4 MiB).
pub const MAX_KV_DB_BYTES: u64 = 4 * 1024 * 1024;
/// Default SQLite page size (4 KiB -> 1,024 pages = 4 MiB).
pub const KV_PAGE_SIZE: u64 = 4096;
/// Maximum KV key length in bytes.
pub const MAX_KV_KEY_BYTES: usize = 256;
/// Maximum KV value length in bytes (512 KiB).
pub const MAX_KV_VALUE_BYTES: usize = 512 * 1024;
/// Maximum entries returned by `host.kv.list`.
pub const MAX_KV_LIST_KEYS: usize = 1_000;

/// Per-`(ext_id, slot_id)` SQLite key-value store with hibernation-aware
/// connection management.
pub struct KvStore {
    layout: Arc<ExtensionStorageLayout>,
    conns: Mutex<BTreeMap<WorkerKey, Connection>>,
}

impl KvStore {
    pub fn new(layout: Arc<ExtensionStorageLayout>) -> Self {
        Self {
            layout,
            conns: Mutex::new(BTreeMap::new()),
        }
    }

    /// Return the on-disk path of `kv.sqlite` for `key`.
    pub fn db_path(&self, key: &WorkerKey) -> PathBuf {
        self.layout.kv_db_path(key)
    }

    /// Close and drop the open SQLite connection for `key` (called on worker
    /// hibernation or slot unload). Returns `true` if a connection was open.
    pub fn close_connection(&self, key: &WorkerKey) -> bool {
        self.conns.lock().remove(key).is_some()
    }

    /// Close all open SQLite connections belonging to `ext_id` (called before
    /// extension unload or uninstall).
    pub fn close_ext_connections(&self, ext_id: &str) -> usize {
        let mut conns = self.conns.lock();
        let keys: Vec<WorkerKey> = conns
            .keys()
            .filter(|k| k.ext_id == ext_id)
            .cloned()
            .collect();
        for key in &keys {
            conns.remove(key);
        }
        keys.len()
    }

    /// Close every open SQLite connection across all extensions.
    pub fn close_all(&self) -> usize {
        let mut conns = self.conns.lock();
        let count = conns.len();
        conns.clear();
        count
    }

    /// Whether an active SQLite connection is currently cached for `key`.
    pub fn has_open_connection(&self, key: &WorkerKey) -> bool {
        self.conns.lock().contains_key(key)
    }

    /// Total number of open SQLite connections currently cached.
    pub fn open_connection_count(&self) -> usize {
        self.conns.lock().len()
    }

    /// Read a key from `(key.ext_id, key.slot_id)`.
    pub fn get(&self, worker: &WorkerKey, k: &str) -> Result<Option<String>> {
        validate_key(k)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        conn.query_row("SELECT v FROM kv WHERE k = ?1", params![k], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .context("read host.kv entry")
    }

    /// Insert or update a key in `(worker.ext_id, worker.slot_id)`.
    pub fn set(&self, worker: &WorkerKey, k: &str, v: &str) -> Result<()> {
        validate_key(k)?;
        if v.len() > MAX_KV_VALUE_BYTES {
            bail!("host.kv value exceeds {MAX_KV_VALUE_BYTES} byte limit");
        }
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        conn.execute(
            "INSERT INTO kv (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![k, v],
        )
        .context("write host.kv entry (storage quota may be full)")?;
        Ok(())
    }

    /// Delete a key from `(worker.ext_id, worker.slot_id)`.
    pub fn delete(&self, worker: &WorkerKey, k: &str) -> Result<bool> {
        validate_key(k)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        let rows = conn
            .execute("DELETE FROM kv WHERE k = ?1", params![k])
            .context("delete host.kv entry")?;
        Ok(rows > 0)
    }

    /// List sorted keys in `(worker.ext_id, worker.slot_id)`, optionally filtered
    /// by `prefix` (capped at [`MAX_KV_LIST_KEYS`]).
    pub fn list(&self, worker: &WorkerKey, prefix: Option<&str>) -> Result<Vec<String>> {
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        let mut stmt = conn
            .prepare("SELECT k FROM kv ORDER BY k ASC")
            .context("prepare host.kv list query")?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .context("query host.kv keys")?;
        let mut out = Vec::new();
        for row in rows {
            let key = row.context("decode host.kv key")?;
            if let Some(p) = prefix
                && !key.starts_with(p)
            {
                continue;
            }
            out.push(key);
            if out.len() >= MAX_KV_LIST_KEYS {
                break;
            }
        }
        Ok(out)
    }

    pub fn game_get(&self, worker: &WorkerKey, game_key: &str, k: &str) -> Result<Option<String>> {
        validate_key(game_key)?;
        validate_key(k)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        conn.query_row(
            "SELECT v FROM game_kv WHERE game_key = ?1 AND k = ?2",
            params![game_key, k],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .context("read host.storage.game entry")
    }

    pub fn game_set(&self, worker: &WorkerKey, game_key: &str, k: &str, v: &str) -> Result<()> {
        validate_key(game_key)?;
        validate_key(k)?;
        if v.len() > MAX_KV_VALUE_BYTES {
            bail!("host.storage.game value exceeds {MAX_KV_VALUE_BYTES} byte limit");
        }
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        conn.execute(
            "INSERT INTO game_kv (game_key, k, v) VALUES (?1, ?2, ?3) \
             ON CONFLICT(game_key, k) DO UPDATE SET v = excluded.v",
            params![game_key, k, v],
        )
        .context("write host.storage.game entry")?;
        Ok(())
    }

    pub fn game_delete(&self, worker: &WorkerKey, game_key: &str, k: &str) -> Result<bool> {
        validate_key(game_key)?;
        validate_key(k)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        let rows = conn
            .execute(
                "DELETE FROM game_kv WHERE game_key = ?1 AND k = ?2",
                params![game_key, k],
            )
            .context("delete host.storage.game entry")?;
        Ok(rows > 0)
    }

    pub fn game_list(
        &self,
        worker: &WorkerKey,
        game_key: &str,
        prefix: Option<&str>,
    ) -> Result<Vec<String>> {
        validate_key(game_key)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        let mut stmt = conn
            .prepare("SELECT k FROM game_kv WHERE game_key = ?1 ORDER BY k ASC")
            .context("prepare host.storage.game list query")?;
        let rows = stmt
            .query_map(params![game_key], |row| row.get::<_, String>(0))
            .context("query host.storage.game keys")?;
        let mut out = Vec::new();
        for row in rows {
            let key = row.context("decode host.storage.game key")?;
            if let Some(p) = prefix
                && !key.starts_with(p)
            {
                continue;
            }
            out.push(key);
            if out.len() >= MAX_KV_LIST_KEYS {
                break;
            }
        }
        Ok(out)
    }

    pub fn id_get(&self, worker: &WorkerKey, game_key: &str) -> Result<Option<String>> {
        validate_key(game_key)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        conn.query_row(
            "SELECT ext_id FROM ext_ids WHERE game_key = ?1",
            params![game_key],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .context("read host.ids entry")
    }

    pub fn id_set(&self, worker: &WorkerKey, game_key: &str, external_id: &str) -> Result<()> {
        validate_key(game_key)?;
        validate_key(external_id)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        conn.execute(
            "INSERT INTO ext_ids (game_key, ext_id) VALUES (?1, ?2) \
             ON CONFLICT(game_key) DO UPDATE SET ext_id = excluded.ext_id",
            params![game_key, external_id],
        )
        .context("write host.ids entry")?;
        Ok(())
    }

    pub fn id_delete(&self, worker: &WorkerKey, game_key: &str) -> Result<bool> {
        validate_key(game_key)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        let rows = conn
            .execute("DELETE FROM ext_ids WHERE game_key = ?1", params![game_key])
            .context("delete host.ids entry")?;
        Ok(rows > 0)
    }

    pub fn id_find(&self, worker: &WorkerKey, external_id: &str) -> Result<Vec<String>> {
        validate_key(external_id)?;
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        let mut stmt = conn
            .prepare("SELECT game_key FROM ext_ids WHERE ext_id = ?1 ORDER BY game_key ASC")
            .context("prepare host.ids find query")?;
        let rows = stmt
            .query_map(params![external_id], |row| row.get::<_, String>(0))
            .context("query host.ids find")?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.context("decode host.ids game_key")?);
            if out.len() >= MAX_KV_LIST_KEYS {
                break;
            }
        }
        Ok(out)
    }

    pub fn id_list(&self, worker: &WorkerKey) -> Result<Vec<(String, String)>> {
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        let mut stmt = conn
            .prepare("SELECT game_key, ext_id FROM ext_ids ORDER BY game_key ASC")
            .context("prepare host.ids list query")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .context("query host.ids list")?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.context("decode host.ids pair")?);
            if out.len() >= MAX_KV_LIST_KEYS {
                break;
            }
        }
        Ok(out)
    }

    /// Query the active `(page_size, max_page_count)` pragmas for `worker`.
    pub fn inspect_limits(&self, worker: &WorkerKey) -> Result<(u64, u64)> {
        let mut conns = self.conns.lock();
        let conn = self.get_or_open(&mut conns, worker)?;
        let page_size_i64: i64 = conn
            .query_row("PRAGMA page_size", [], |r| r.get(0))
            .context("query SQLite page_size")?;
        let max_pages_i64: i64 = conn
            .query_row("PRAGMA max_page_count", [], |r| r.get(0))
            .context("query SQLite max_page_count")?;
        Ok((
            u64::try_from(page_size_i64).unwrap_or(0),
            u64::try_from(max_pages_i64).unwrap_or(0),
        ))
    }

    fn get_or_open<'a>(
        &self,
        conns: &'a mut BTreeMap<WorkerKey, Connection>,
        worker: &WorkerKey,
    ) -> Result<&'a mut Connection> {
        if !conns.contains_key(worker) {
            let path = self.layout.kv_db_path(worker);
            let conn = open_hardened_kv_db(&path)?;
            conns.insert(worker.clone(), conn);
        }
        conns
            .get_mut(worker)
            .context("kv connection missing after open")
    }
}

fn validate_key(key: &str) -> Result<()> {
    if key.is_empty() {
        bail!("host.kv key must not be empty");
    }
    if key.len() > MAX_KV_KEY_BYTES {
        bail!("host.kv key exceeds {MAX_KV_KEY_BYTES} byte limit");
    }
    Ok(())
}

/// Create `dir` (and any missing parents) and restrict `dir` to mode `0o700` on
/// Unix to mitigate local WAL/temp file attacks (`RUSTSEC-2026-0459`).
pub(crate) fn ensure_private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("create private directory {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("chmod 0700 on {}", dir.display()))?;
    }
    Ok(())
}

fn open_hardened_kv_db(db_path: &Path) -> Result<Connection> {
    let parent = db_path
        .parent()
        .context("kv.sqlite path has no parent directory")?;
    ensure_private_dir(parent)?;

    let conn = Connection::open(db_path)
        .with_context(|| format!("open extension kv database {}", db_path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Err(err) = std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600))
        {
            tracing::warn!(
                path = %db_path.display(),
                "failed to chmod 0600 on extension kv.sqlite: {err}"
            );
        }
    }

    // Use DELETE journal mode inside the 0o700 directory so no persistent
    // `-wal`/`-shm` sidecars remain exposed.
    conn.execute_batch(&format!(
        "PRAGMA page_size = {KV_PAGE_SIZE};
         PRAGMA journal_mode = DELETE;
         PRAGMA secure_delete = ON;
         PRAGMA foreign_keys = ON;"
    ))
    .context("configure extension kv SQLite pragmas")?;

    let actual_page_size: u64 = conn
        .query_row("PRAGMA page_size", [], |r| r.get::<_, i64>(0))
        .ok()
        .and_then(|v| u64::try_from(v).ok())
        .unwrap_or(KV_PAGE_SIZE)
        .max(512);
    let max_pages = (MAX_KV_DB_BYTES / actual_page_size).max(1);
    let applied_max_i64: i64 = conn
        .query_row(&format!("PRAGMA max_page_count = {max_pages}"), [], |r| {
            r.get(0)
        })
        .context("set SQLite max_page_count")?;
    let applied_max = u64::try_from(applied_max_i64).unwrap_or(u64::MAX);
    if applied_max.saturating_mul(actual_page_size) > MAX_KV_DB_BYTES {
        bail!("failed to cap kv.sqlite size at {MAX_KV_DB_BYTES} bytes");
    }

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS game_kv (game_key TEXT NOT NULL, k TEXT NOT NULL, v TEXT NOT NULL, PRIMARY KEY (game_key, k));
         CREATE TABLE IF NOT EXISTS ext_ids (game_key TEXT PRIMARY KEY, ext_id TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS idx_ext_ids_ext_id ON ext_ids (ext_id);",
    )
    .context("initialize host.kv schema")?;

    Ok(conn)
}

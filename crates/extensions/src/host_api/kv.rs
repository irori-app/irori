//! Mediated `host.kv.*`, `host.storage.game.*`, and `host.ids.*` SQLite storage
//! isolated per `(ext_id, slot_id)` with `PRAGMA max_page_count` enforcing 4 MiB.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::ExtensionStorageLayout;
use crate::ext_host::WorkerKey;

pub const MAX_KV_DB_BYTES: u64 = 4 * 1024 * 1024;
pub const KV_PAGE_SIZE: u64 = 4096;
pub const MAX_KV_KEY_BYTES: usize = 256;
pub const MAX_KV_VALUE_BYTES: usize = 512 * 1024;
pub const MAX_KV_LIST_KEYS: usize = 1_000;

pub struct KvStore {
    layout: Arc<ExtensionStorageLayout>,
    conns: Mutex<BTreeMap<WorkerKey, Connection>>,
}

impl KvStore {
    pub fn new(layout: Arc<ExtensionStorageLayout>) -> Self {
        Self {
            layout,
            conns: Mutex::default(),
        }
    }
    pub fn db_path(&self, key: &WorkerKey) -> PathBuf {
        self.layout.kv_db_path(key)
    }
    pub fn close_connection(&self, key: &WorkerKey) -> bool {
        self.conns.lock().remove(key).is_some()
    }
    pub fn close_ext_connections(&self, ext_id: &str) -> usize {
        let mut c = self.conns.lock();
        let n = c.len();
        c.retain(|k, _| k.ext_id != ext_id);
        n - c.len()
    }
    pub fn close_all(&self) -> usize {
        let mut c = self.conns.lock();
        let n = c.len();
        c.clear();
        n
    }
    pub fn has_open_connection(&self, key: &WorkerKey) -> bool {
        self.conns.lock().contains_key(key)
    }
    pub fn open_connection_count(&self) -> usize {
        self.conns.lock().len()
    }

    fn with_conn<T>(
        &self,
        worker: &WorkerKey,
        f: impl FnOnce(&mut Connection) -> Result<T>,
    ) -> Result<T> {
        let mut conns = self.conns.lock();
        if !conns.contains_key(worker) {
            conns.insert(
                worker.clone(),
                open_hardened_kv_db(&self.layout.kv_db_path(worker))?,
            );
        }
        f(conns.get_mut(worker).context("kv connection missing")?)
    }

    fn query_opt<P: rusqlite::Params>(
        &self,
        w: &WorkerKey,
        sql: &str,
        p: P,
    ) -> Result<Option<String>> {
        self.with_conn(w, |c| Ok(c.query_row(sql, p, |r| r.get(0)).optional()?))
    }
    fn exec_sql<P: rusqlite::Params>(&self, w: &WorkerKey, sql: &str, p: P) -> Result<usize> {
        self.with_conn(w, |c| Ok(c.execute(sql, p)?))
    }
    fn list_col<P: rusqlite::Params>(
        &self,
        w: &WorkerKey,
        sql: &str,
        p: P,
        prefix: Option<&str>,
    ) -> Result<Vec<String>> {
        self.with_conn(w, |c| {
            let mut stmt = c.prepare(sql)?;
            let mut out = Vec::new();
            for row in stmt.query_map(p, |r| r.get::<_, String>(0))? {
                let key = row?;
                if prefix.is_none_or(|pfx| key.starts_with(pfx)) {
                    out.push(key);
                    if out.len() >= MAX_KV_LIST_KEYS {
                        break;
                    }
                }
            }
            Ok(out)
        })
    }

    pub fn get(&self, w: &WorkerKey, k: &str) -> Result<Option<String>> {
        validate_key(k)?;
        self.query_opt(w, "SELECT v FROM kv WHERE k = ?1", params![k])
    }
    pub fn set(&self, w: &WorkerKey, k: &str, v: &str) -> Result<()> {
        validate_key(k)?;
        ensure!(v.len() <= MAX_KV_VALUE_BYTES, "host.kv value > 512 KiB");
        self.exec_sql(
            w,
            "INSERT INTO kv (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![k, v],
        )
        .context("write host.kv (storage quota may be full)")?;
        Ok(())
    }
    pub fn delete(&self, w: &WorkerKey, k: &str) -> Result<bool> {
        validate_key(k)?;
        Ok(self.exec_sql(w, "DELETE FROM kv WHERE k = ?1", params![k])? > 0)
    }
    pub fn list(&self, w: &WorkerKey, prefix: Option<&str>) -> Result<Vec<String>> {
        self.list_col(w, "SELECT k FROM kv ORDER BY k ASC", [], prefix)
    }

    pub fn game_get(&self, w: &WorkerKey, gk: &str, k: &str) -> Result<Option<String>> {
        validate_key(gk)?;
        validate_key(k)?;
        self.query_opt(
            w,
            "SELECT v FROM game_kv WHERE game_key = ?1 AND k = ?2",
            params![gk, k],
        )
    }
    pub fn game_set(&self, w: &WorkerKey, gk: &str, k: &str, v: &str) -> Result<()> {
        validate_key(gk)?;
        validate_key(k)?;
        ensure!(v.len() <= MAX_KV_VALUE_BYTES, "game_kv value > 512 KiB");
        self.exec_sql(w, "INSERT INTO game_kv (game_key, k, v) VALUES (?1, ?2, ?3) ON CONFLICT(game_key, k) DO UPDATE SET v = excluded.v", params![gk, k, v])?;
        Ok(())
    }
    pub fn game_delete(&self, w: &WorkerKey, gk: &str, k: &str) -> Result<bool> {
        validate_key(gk)?;
        validate_key(k)?;
        Ok(self.exec_sql(
            w,
            "DELETE FROM game_kv WHERE game_key = ?1 AND k = ?2",
            params![gk, k],
        )? > 0)
    }
    pub fn game_list(&self, w: &WorkerKey, gk: &str, pfx: Option<&str>) -> Result<Vec<String>> {
        validate_key(gk)?;
        self.list_col(
            w,
            "SELECT k FROM game_kv WHERE game_key = ?1 ORDER BY k ASC",
            params![gk],
            pfx,
        )
    }

    pub fn id_get(&self, w: &WorkerKey, gk: &str) -> Result<Option<String>> {
        validate_key(gk)?;
        self.query_opt(
            w,
            "SELECT ext_id FROM ext_ids WHERE game_key = ?1",
            params![gk],
        )
    }
    pub fn id_set(&self, w: &WorkerKey, gk: &str, ext_id: &str) -> Result<()> {
        validate_key(gk)?;
        validate_key(ext_id)?;
        self.exec_sql(w, "INSERT INTO ext_ids (game_key, ext_id) VALUES (?1, ?2) ON CONFLICT(game_key) DO UPDATE SET ext_id = excluded.ext_id", params![gk, ext_id])?;
        Ok(())
    }
    pub fn id_delete(&self, w: &WorkerKey, gk: &str) -> Result<bool> {
        validate_key(gk)?;
        Ok(self.exec_sql(w, "DELETE FROM ext_ids WHERE game_key = ?1", params![gk])? > 0)
    }
    pub fn id_find(&self, w: &WorkerKey, ext_id: &str) -> Result<Vec<String>> {
        validate_key(ext_id)?;
        self.list_col(
            w,
            "SELECT game_key FROM ext_ids WHERE ext_id = ?1 ORDER BY game_key ASC",
            params![ext_id],
            None,
        )
    }
    pub fn id_list(&self, w: &WorkerKey) -> Result<Vec<(String, String)>> {
        self.with_conn(w, |c| {
            let mut stmt =
                c.prepare("SELECT game_key, ext_id FROM ext_ids ORDER BY game_key ASC")?;
            let mut out = Vec::new();
            for row in
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                out.push(row?);
                if out.len() >= MAX_KV_LIST_KEYS {
                    break;
                }
            }
            Ok(out)
        })
    }

    pub fn inspect_limits(&self, w: &WorkerKey) -> Result<(u64, u64)> {
        self.with_conn(w, |c| {
            let ps: i64 = c.query_row("PRAGMA page_size", [], |r| r.get(0))?;
            let mp: i64 = c.query_row("PRAGMA max_page_count", [], |r| r.get(0))?;
            Ok((
                u64::try_from(ps).unwrap_or(0),
                u64::try_from(mp).unwrap_or(0),
            ))
        })
    }
}

fn validate_key(key: &str) -> Result<()> {
    ensure!(
        !key.is_empty() && key.len() <= MAX_KV_KEY_BYTES,
        "invalid host.kv key length"
    );
    Ok(())
}

pub(crate) fn ensure_private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn open_hardened_kv_db(db_path: &Path) -> Result<Connection> {
    ensure_private_dir(db_path.parent().context("kv.sqlite has no parent")?)?;
    let conn = Connection::open(db_path).with_context(|| format!("open {}", db_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Err(e) = std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600)) {
            tracing::warn!(path = %db_path.display(), "chmod 0600 kv.sqlite failed: {e}");
        }
    }
    conn.execute_batch(&format!(
        "PRAGMA page_size = {KV_PAGE_SIZE}; PRAGMA journal_mode = DELETE; PRAGMA secure_delete = ON; PRAGMA foreign_keys = ON;"
    ))?;
    let ps = conn
        .query_row("PRAGMA page_size", [], |r| r.get::<_, i64>(0))
        .ok()
        .and_then(|v| u64::try_from(v).ok())
        .unwrap_or(KV_PAGE_SIZE)
        .max(512);
    let applied: i64 = conn.query_row(
        &format!("PRAGMA max_page_count = {}", (MAX_KV_DB_BYTES / ps).max(1)),
        [],
        |r| r.get(0),
    )?;
    ensure!(
        u64::try_from(applied)
            .unwrap_or(u64::MAX)
            .saturating_mul(ps)
            <= MAX_KV_DB_BYTES,
        "failed to cap kv.sqlite at {MAX_KV_DB_BYTES} bytes"
    );
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS game_kv (game_key TEXT NOT NULL, k TEXT NOT NULL, v TEXT NOT NULL, PRIMARY KEY (game_key, k));
         CREATE TABLE IF NOT EXISTS ext_ids (game_key TEXT PRIMARY KEY, ext_id TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS idx_ext_ids_ext_id ON ext_ids (ext_id);",
    )?;
    Ok(conn)
}

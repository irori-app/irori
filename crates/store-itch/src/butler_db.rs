//! Read-only reader for the official itch desktop app's `butler.db` SQLite
//! database (`caves`, `install_locations`, `games`, `uploads`, `builds`).
//!
//! Never writes to or locks itch's files: when a non-empty `butler.db-wal`
//! sidecar exists within `MAX_DB_SNAPSHOT_BYTES`, the database and WAL/SHM
//! sidecars are copied into a private temporary directory and opened read-only
//! there so un-checkpointed installs are visible without touching itch's
//! directory; otherwise `butler.db` is opened in place with `immutable=1`.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;

/// Maximum combined size of `butler.db` + WAL/SHM copied into a temporary
/// directory for WAL replay.
const MAX_DB_SNAPSHOT_BYTES: u64 = 256 * 1024 * 1024;

/// One row from the `caves` table.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct DbCave {
    pub id: String,
    pub game_id: u64,
    pub upload_id: u64,
    pub build_id: u64,
    pub install_location_id: String,
    pub install_folder_name: String,
    pub custom_install_folder: Option<String>,
    pub installed_size: u64,
    pub seconds_run: u64,
    pub last_touched_at: Option<String>,
    pub verdict: Option<Verdict>,
}

/// One row from the `games` table.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct DbGame {
    pub id: u64,
    pub title: String,
    pub classification: String,
}

/// One row from the `uploads` table.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct DbUpload {
    pub id: u64,
    pub build_id: u64,
    pub updated_at: String,
    pub p_windows: bool,
    pub p_linux: bool,
    pub p_osx: bool,
}

/// One row from the `builds` table.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct DbBuild {
    pub id: u64,
    pub version: u64,
    pub user_version: String,
}

/// Butler's `dash` configure verdict JSON stored in `caves.verdict`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Verdict {
    pub base_path: String,
    pub strategy: String,
    pub candidates: Vec<VerdictCandidate>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct VerdictCandidate {
    pub path: String,
    pub flavor: String,
}

/// Everything the importer needs from `butler.db`.
#[derive(Debug, Default)]
pub(crate) struct ButlerData {
    pub caves: Vec<DbCave>,
    pub install_locations: HashMap<String, PathBuf>,
    pub games: HashMap<u64, DbGame>,
    pub uploads: HashMap<u64, DbUpload>,
    pub builds: HashMap<u64, DbBuild>,
}

const CAVE_COLS: [&str; 11] = [
    "id",
    "game_id",
    "upload_id",
    "build_id",
    "install_location_id",
    "install_folder_name",
    "custom_install_folder",
    "installed_size",
    "seconds_run",
    "last_touched_at",
    "verdict",
];

const GAME_COLS: [&str; 3] = ["id", "title", "classification"];

const UPLOAD_COLS: [&str; 8] = [
    "id",
    "build_id",
    "updated_at",
    "p_windows",
    "p_linux",
    "p_osx",
    "traits",
    "platforms",
];

const BUILD_COLS: [&str; 3] = ["id", "version", "user_version"];

/// Read `butler.db` at `path` strictly read-only.
pub(crate) fn read(path: &Path) -> Result<ButlerData> {
    let (conn, _snapshot_dir) = open_read_only(path)?;
    let tables = names(&conn, "SELECT name FROM sqlite_master WHERE type = 'table'")
        .context("Could not read the itch app database")?;
    if !tables.contains("caves") {
        bail!("{} is not an itch app database", path.display());
    }

    let caves = read_caves(&conn)?;
    let install_locations = if tables.contains("install_locations") {
        read_install_locations(&conn)?
    } else {
        HashMap::new()
    };
    let games = if tables.contains("games") {
        read_games(&conn)?
    } else {
        HashMap::new()
    };
    let uploads = if tables.contains("uploads") {
        read_uploads(&conn)?
    } else {
        HashMap::new()
    };
    let builds = if tables.contains("builds") {
        read_builds(&conn)?
    } else {
        HashMap::new()
    };

    Ok(ButlerData {
        caves,
        install_locations,
        games,
        uploads,
        builds,
    })
}

/// Returns true when `rel` is a non-empty relative path without `..`, root, or
/// drive-prefix components.
pub(crate) fn is_safe_rel_folder(rel: &str) -> bool {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut saw_normal = false;
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(_) => saw_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    saw_normal
}

/// Open `path` strictly read-only. When a non-empty `-wal` sidecar exists and
/// fits inside `MAX_DB_SNAPSHOT_BYTES`, copy DB + sidecars into a private
/// `TempDir` so SQLite replays WAL frames without touching itch's folder.
fn open_read_only(path: &Path) -> Result<(Connection, Option<tempfile::TempDir>)> {
    if let Some((conn, dir)) = try_open_wal_snapshot(path)? {
        return Ok((conn, Some(dir)));
    }
    let absolute = std::path::absolute(path)
        .with_context(|| format!("Could not find the itch app database {}", path.display()))?;
    let mut uri = url::Url::from_file_path(&absolute)
        .map_err(|()| anyhow!("Could not open the itch app database {}", path.display()))?;
    uri.set_query(Some("immutable=1"));
    let conn = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("Could not open the itch app database {}", path.display()))?;
    conn.pragma_update(None, "query_only", true)
        .context("Could not open the itch app database read-only")?;
    Ok((conn, None))
}

fn sidecar_path(db: &Path, suffix: &str) -> PathBuf {
    let mut os = db.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn try_open_wal_snapshot(path: &Path) -> Result<Option<(Connection, tempfile::TempDir)>> {
    let wal = sidecar_path(path, "-wal");
    let Ok(wal_meta) = std::fs::metadata(&wal) else {
        return Ok(None);
    };
    if !wal_meta.is_file() || wal_meta.len() == 0 {
        return Ok(None);
    }
    let db_len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let shm = sidecar_path(path, "-shm");
    let shm_len = std::fs::metadata(&shm)
        .ok()
        .filter(|m| m.is_file())
        .map_or(0, |m| m.len());
    let total = db_len
        .saturating_add(wal_meta.len())
        .saturating_add(shm_len);
    if total > MAX_DB_SNAPSHOT_BYTES {
        tracing::warn!(
            bytes = total,
            "butler.db + WAL exceeds snapshot cap; falling back to immutable open"
        );
        return Ok(None);
    }
    let dir = tempfile::tempdir().context("creating temporary directory for butler.db snapshot")?;
    let dst_db = dir.path().join("butler.db");
    if let Err(e) = std::fs::copy(path, &dst_db) {
        tracing::warn!("copying butler.db for WAL snapshot failed: {e:#}");
        return Ok(None);
    }
    if let Err(e) = std::fs::copy(&wal, dir.path().join("butler.db-wal")) {
        tracing::warn!("copying butler.db-wal for snapshot failed: {e:#}");
        return Ok(None);
    }
    if shm_len > 0
        && let Err(e) = std::fs::copy(&shm, dir.path().join("butler.db-shm"))
    {
        tracing::debug!("copying butler.db-shm skipped: {e:#}");
    }
    let conn = Connection::open_with_flags(
        &dst_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("Could not open itch app snapshot for {}", path.display()))?;
    conn.pragma_update(None, "query_only", true)
        .context("Could not set query_only on itch app snapshot")?;
    Ok((conn, dir).into())
}

fn select_columns(conn: &Connection, table: &str, cols: &[&str]) -> Result<String> {
    let pragma = format!("SELECT name FROM pragma_table_info('{table}')");
    let present = names(conn, &pragma)?;
    let list: Vec<String> = cols
        .iter()
        .map(|c| {
            if present.contains(*c) {
                format!("\"{c}\"")
            } else {
                "NULL".to_string()
            }
        })
        .collect();
    Ok(format!("SELECT {} FROM \"{table}\"", list.join(", ")))
}

fn read_caves(conn: &Connection) -> Result<Vec<DbCave>> {
    let sql = select_columns(conn, "caves", &CAVE_COLS)?;
    let mut stmt = conn
        .prepare(&sql)
        .context("Could not read installed games from itch app database")?;
    let rows = stmt
        .query_map([], |row| {
            let mut v = Vec::with_capacity(CAVE_COLS.len());
            for i in 0..CAVE_COLS.len() {
                v.push(row.get::<_, Sql>(i)?);
            }
            Ok(row_to_cave(&v))
        })
        .and_then(|r| r.collect::<rusqlite::Result<Vec<_>>>())
        .context("Could not read installed games from itch app database")?;
    Ok(rows)
}

fn row_to_cave(v: &[Sql]) -> DbCave {
    let verdict = text(&v[10]).and_then(|raw| serde_json::from_str::<Verdict>(&raw).ok());
    DbCave {
        id: text(&v[0]).unwrap_or_default(),
        game_id: u64_val(&v[1]).unwrap_or(0),
        upload_id: u64_val(&v[2]).unwrap_or(0),
        build_id: u64_val(&v[3]).unwrap_or(0),
        install_location_id: text(&v[4]).unwrap_or_default(),
        install_folder_name: text(&v[5]).unwrap_or_default(),
        custom_install_folder: text(&v[6]),
        installed_size: u64_val(&v[7]).unwrap_or(0),
        seconds_run: u64_val(&v[8]).unwrap_or(0),
        last_touched_at: text(&v[9]),
        verdict,
    }
}

fn read_install_locations(conn: &Connection) -> Result<HashMap<String, PathBuf>> {
    let sql = select_columns(conn, "install_locations", &["id", "path"])?;
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, Sql>(0)?, row.get::<_, Sql>(1)?)))
        .and_then(|r| r.collect::<rusqlite::Result<Vec<_>>>())?;
    let mut out = HashMap::new();
    for (id, path) in rows {
        if let (Some(id), Some(path)) = (text(&id), text(&path)) {
            out.insert(id, PathBuf::from(path));
        }
    }
    Ok(out)
}

fn read_games(conn: &Connection) -> Result<HashMap<u64, DbGame>> {
    let sql = select_columns(conn, "games", &GAME_COLS)?;
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, Sql>(0)?,
                row.get::<_, Sql>(1)?,
                row.get::<_, Sql>(2)?,
            ))
        })
        .and_then(|r| r.collect::<rusqlite::Result<Vec<_>>>())?;
    let mut out = HashMap::new();
    for (id, title, classification) in rows {
        if let Some(id) = u64_val(&id).filter(|id| *id > 0) {
            out.insert(
                id,
                DbGame {
                    id,
                    title: text(&title).unwrap_or_default(),
                    classification: text(&classification).unwrap_or_default(),
                },
            );
        }
    }
    Ok(out)
}

fn read_uploads(conn: &Connection) -> Result<HashMap<u64, DbUpload>> {
    let sql = select_columns(conn, "uploads", &UPLOAD_COLS)?;
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], |row| {
            let mut v = Vec::with_capacity(UPLOAD_COLS.len());
            for i in 0..UPLOAD_COLS.len() {
                v.push(row.get::<_, Sql>(i)?);
            }
            Ok(v)
        })
        .and_then(|r| r.collect::<rusqlite::Result<Vec<_>>>())?;
    let mut out = HashMap::new();
    for v in rows {
        let Some(id) = u64_val(&v[0]).filter(|id| *id > 0) else {
            continue;
        };
        let mut p_windows = bool_val(&v[3]);
        let mut p_linux = bool_val(&v[4]);
        let mut p_osx = bool_val(&v[5]);
        if let Some(traits_raw) = text(&v[6])
            && let Ok(traits) = serde_json::from_str::<Vec<String>>(&traits_raw)
        {
            for tr in traits {
                match tr.as_str() {
                    "p_windows" => p_windows = true,
                    "p_linux" => p_linux = true,
                    "p_osx" => p_osx = true,
                    _ => {}
                }
            }
        }
        if let Some(plat_raw) = text(&v[7])
            && let Ok(serde_json::Value::Object(map)) =
                serde_json::from_str::<serde_json::Value>(&plat_raw)
        {
            let has = |k: &str| match map.get(k) {
                None | Some(serde_json::Value::Null) => false,
                Some(serde_json::Value::String(s)) => !s.is_empty(),
                Some(serde_json::Value::Bool(b)) => *b,
                Some(_) => true,
            };
            p_windows |= has("windows");
            p_linux |= has("linux");
            p_osx |= has("osx");
        }
        out.insert(
            id,
            DbUpload {
                id,
                build_id: u64_val(&v[1]).unwrap_or(0),
                updated_at: text(&v[2]).unwrap_or_default(),
                p_windows,
                p_linux,
                p_osx,
            },
        );
    }
    Ok(out)
}

fn read_builds(conn: &Connection) -> Result<HashMap<u64, DbBuild>> {
    let sql = select_columns(conn, "builds", &BUILD_COLS)?;
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, Sql>(0)?,
                row.get::<_, Sql>(1)?,
                row.get::<_, Sql>(2)?,
            ))
        })
        .and_then(|r| r.collect::<rusqlite::Result<Vec<_>>>())?;
    let mut out = HashMap::new();
    for (id, version, user_version) in rows {
        if let Some(id) = u64_val(&id).filter(|id| *id > 0) {
            out.insert(
                id,
                DbBuild {
                    id,
                    version: u64_val(&version).unwrap_or(0),
                    user_version: text(&user_version).unwrap_or_default(),
                },
            );
        }
    }
    Ok(out)
}

fn names(conn: &Connection, sql: &str) -> rusqlite::Result<HashSet<String>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    rows.collect()
}

fn u64_val(v: &Sql) -> Option<u64> {
    match v {
        Sql::Integer(i) if *i >= 0 => Some(*i as u64),
        Sql::Real(f) if f.is_finite() && *f >= 0.0 => Some(*f as u64),
        Sql::Text(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn bool_val(v: &Sql) -> bool {
    match v {
        Sql::Integer(i) => *i != 0,
        Sql::Real(f) => *f != 0.0,
        Sql::Text(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"),
        _ => false,
    }
}

fn text(v: &Sql) -> Option<String> {
    match v {
        Sql::Text(s) => Some(s.trim().to_string()),
        Sql::Integer(i) => Some(i.to_string()),
        Sql::Real(f) => Some(f.to_string()),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit test helper or assertion")]
mod tests {
    use super::*;

    fn create_full_db(path: &Path) -> Connection {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE install_locations (id TEXT PRIMARY KEY, path TEXT);
             CREATE TABLE games (id INTEGER PRIMARY KEY, title TEXT, classification TEXT);
             CREATE TABLE uploads (id INTEGER PRIMARY KEY, build_id INTEGER, updated_at TEXT, p_windows INTEGER, p_linux INTEGER, p_osx INTEGER, traits TEXT, platforms TEXT);
             CREATE TABLE builds (id INTEGER PRIMARY KEY, version INTEGER, user_version TEXT);
             CREATE TABLE caves (
                id TEXT PRIMARY KEY,
                game_id INTEGER,
                upload_id INTEGER,
                build_id INTEGER,
                install_location_id TEXT,
                install_folder_name TEXT,
                custom_install_folder TEXT,
                installed_size INTEGER,
                seconds_run INTEGER,
                last_touched_at TEXT,
                verdict TEXT
             );",
        )
        .unwrap();
        conn
    }

    #[test]
    fn reads_full_synthetic_butler_db() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("butler.db");
        let conn = create_full_db(&db);
        conn.execute(
            "INSERT INTO install_locations (id, path) VALUES ('default', '/games/itch')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, classification) VALUES (101, 'Celeste Classic', 'game')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO uploads (id, build_id, updated_at, p_windows, p_linux, p_osx) VALUES (202, 303, '2025-02-01T12:00:00Z', 0, 1, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO builds (id, version, user_version) VALUES (303, 14, '1.4.2')",
            [],
        )
        .unwrap();
        conn.execute(
            r#"INSERT INTO caves VALUES ('cave-1', 101, 202, 303, 'default', 'celeste-classic', NULL, 4096, 3600, '2025-03-01T10:00:00Z', '{"basePath":"/games/itch/celeste-classic","strategy":"native","candidates":[{"path":"bin/celeste","flavor":"native-linux"}]}')"#,
            [],
        )
        .unwrap();
        drop(conn);

        let data = read(&db).unwrap();
        assert_eq!(data.caves.len(), 1);
        let cave = &data.caves[0];
        assert_eq!(cave.game_id, 101);
        assert_eq!(cave.upload_id, 202);
        assert_eq!(cave.build_id, 303);
        assert_eq!(cave.seconds_run, 3600);
        assert_eq!(
            cave.last_touched_at.as_deref(),
            Some("2025-03-01T10:00:00Z")
        );
        let verdict = cave.verdict.as_ref().unwrap();
        assert_eq!(verdict.candidates[0].path, "bin/celeste");
        assert_eq!(verdict.candidates[0].flavor, "native-linux");
        assert_eq!(data.games[&101].title, "Celeste Classic");
        assert!(data.uploads[&202].p_linux);
        assert_eq!(data.builds[&303].user_version, "1.4.2");
    }

    #[test]
    fn reads_uncheckpointed_wal_rows_without_modifying_source_files() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("butler.db");
        let conn = create_full_db(&db);
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        conn.execute(
            "INSERT INTO install_locations (id, path) VALUES ('default', '/games/itch')",
            [],
        )
        .unwrap();
        // Hold a second read transaction so WAL stays un-checkpointed while writing.
        let reader = Connection::open(&db).unwrap();
        reader
            .execute_batch("BEGIN DEFERRED; SELECT count(*) FROM caves;")
            .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, classification) VALUES (777, 'WAL Game', 'game')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO caves (id, game_id, install_location_id, install_folder_name) VALUES ('c-wal', 777, 'default', 'wal-game')",
            [],
        )
        .unwrap();

        let wal_path = sidecar_path(&db, "-wal");
        let before_wal = std::fs::read(&wal_path).unwrap();
        let before_db = std::fs::read(&db).unwrap();
        assert!(!before_wal.is_empty(), "expected un-checkpointed WAL bytes");

        let data = read(&db).unwrap();
        assert_eq!(data.caves.len(), 1);
        assert_eq!(data.caves[0].game_id, 777);
        assert_eq!(data.games[&777].title, "WAL Game");

        // Source database and WAL sidecar must be byte-for-byte untouched.
        assert_eq!(std::fs::read(&db).unwrap(), before_db);
        assert_eq!(std::fs::read(&wal_path).unwrap(), before_wal);
        drop(reader);
        drop(conn);
    }

    #[test]
    fn reads_minimal_older_schema_without_optional_tables_or_columns() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("butler.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE caves (id TEXT, game_id INTEGER, install_folder_name TEXT);
             INSERT INTO caves VALUES ('c1', 55, 'retro-game');",
        )
        .unwrap();
        drop(conn);

        let data = read(&db).unwrap();
        assert_eq!(data.caves.len(), 1);
        assert_eq!(data.caves[0].game_id, 55);
        assert_eq!(data.caves[0].install_folder_name, "retro-game");
        assert!(data.games.is_empty());
        assert!(data.install_locations.is_empty());
    }

    #[test]
    fn rejects_corrupt_empty_or_non_itch_databases() {
        let dir = tempfile::tempdir().unwrap();
        let garbage = dir.path().join("garbage.db");
        std::fs::write(&garbage, b"not a sqlite file").unwrap();
        assert!(read(&garbage).is_err());

        let empty = dir.path().join("empty.db");
        std::fs::write(&empty, b"").unwrap();
        assert!(read(&empty).is_err());

        let other = dir.path().join("other.db");
        let conn = Connection::open(&other).unwrap();
        conn.execute_batch("CREATE TABLE unrelated (id INTEGER);")
            .unwrap();
        drop(conn);
        let err = read(&other).unwrap_err();
        assert!(
            err.to_string().contains("not an itch app database"),
            "{err:#}"
        );
    }

    #[test]
    fn guards_against_path_traversal_in_install_folder_name() {
        assert!(is_safe_rel_folder("my-game"));
        assert!(is_safe_rel_folder("nested/game"));
        assert!(!is_safe_rel_folder(""));
        assert!(!is_safe_rel_folder("   "));
        assert!(!is_safe_rel_folder("../escape"));
        assert!(!is_safe_rel_folder("a/../../etc"));
        assert!(!is_safe_rel_folder("/etc/passwd"));
    }
}

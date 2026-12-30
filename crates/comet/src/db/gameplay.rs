use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::api::gog::achievements::Achievement;
use crate::api::gog::leaderboards::LeaderboardDefinition;
use crate::api::gog::stats::{FieldValue, Stat};
use crate::api::handlers::context::HandlerContext;
use crate::api::structs::{AchievementData, DataSource};
use crate::{constants, paths};
use log::info;
use rusqlite::{Connection, Error, Row, params};

pub const SETUP_QUERY: &str = r#"
CREATE TABLE IF NOT EXISTS `leaderboard` (`id` INTEGER PRIMARY KEY NOT NULL,`key` TEXT UNIQUE NOT NULL,`name` TEXT NOT NULL,`sort_method` TEXT CHECK ( sort_method IN ( 'SORT_METHOD_ASCENDING', 'SORT_METHOD_DESCENDING' ) ) NOT NULL,`display_type` TEXT CHECK ( display_type IN ( 'DISPLAY_TYPE_NUMERIC', 'DISPLAY_TYPE_TIME_SECONDS', 'DISPLAY_TYPE_TIME_MILLISECONDS' ) ) NOT NULL,`score` INTEGER NOT NULL DEFAULT 0,`rank` INTEGER NOT NULL DEFAULT 0,`force_update` INTEGER CHECK ( force_update IN ( 0, 1 ) ) NOT NULL DEFAULT 0,`changed` INTEGER CHECK ( changed IN ( 0, 1 ) ) NOT NULL, entry_total_count INTEGER NOT NULL DEFAULT 0, details TEXT NOT NULL DEFAULT "");
CREATE TABLE IF NOT EXISTS `achievement` (`id` INTEGER PRIMARY KEY NOT NULL,`key` TEXT UNIQUE NOT NULL,`name` TEXT NOT NULL,`description` TEXT NOT NULL,`visible_while_locked` INTEGER CHECK ( visible_while_locked IN ( 0, 1 ) ) NOT NULL,`unlock_time` TEXT,`image_url_locked` TEXT NOT NULL,`image_url_unlocked` TEXT NOT NULL,`changed` INTEGER CHECK ( changed IN ( 0, 1 ) ) NOT NULL, rarity REAL NOT NULL DEFAULT 0.0, rarity_level_description TEXT NOT NULL DEFAULT "", rarity_level_slug TEXT NOT NULL DEFAULT "");
CREATE TABLE IF NOT EXISTS `statistic` (`id` INTEGER PRIMARY KEY NOT NULL,`key` TEXT UNIQUE NOT NULL,`type` TEXT CHECK ( type IN ( 'INT', 'FLOAT', 'AVGRATE' ) ) NOT NULL,`increment_only` INTEGER CHECK ( increment_only IN ( 0, 1 ) ) NOT NULL,`changed` INTEGER CHECK ( changed IN ( 0, 1 ) ) NOT NULL);
CREATE INDEX IF NOT EXISTS `is_leaderboard_score_changed` on leaderboard (changed);
CREATE INDEX IF NOT EXISTS `is_achievement_changed` ON achievement (changed);
CREATE INDEX IF NOT EXISTS `is_statistic_changed` ON statistic (changed);
CREATE TABLE IF NOT EXISTS `game_info` (`time_played` INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS `int_statistic` (`id` INTEGER REFERENCES statistic ( id ) NOT NULL UNIQUE,`value` INTEGER NOT NULL DEFAULT 0,`default_value` INTEGER NOT NULL DEFAULT 0,`min_value` INTEGER,`max_value` INTEGER,`max_change` INTEGER);
CREATE TABLE IF NOT EXISTS `float_statistic` (`id` INTEGER REFERENCES statistic ( id ) NOT NULL UNIQUE,`value` REAL NOT NULL DEFAULT 0,`default_value` REAL NOT NULL DEFAULT 0,`min_value` REAL,`max_value` REAL,`max_change` REAL,`window` REAL DEFAULT NULL);
CREATE TABLE IF NOT EXISTS `database_info` (`key` TEXT PRIMARY KEY NOT NULL,`value` TEXT NOT NULL);
"#;

#[derive(Clone)]
pub struct GameplayDb {
    conn: Arc<Mutex<Connection>>,
}

impl GameplayDb {
    pub async fn open(path: PathBuf) -> Result<Self, Error> {
        let conn = tokio::task::spawn_blocking(move || -> Result<Connection, Error> {
            let conn = Connection::open(&path)?;
            conn.busy_timeout(Duration::from_secs(5))?;
            conn.pragma_update(None, "journal_mode", "WAL")?;
            conn.pragma_update(None, "synchronous", "NORMAL")?;
            conn.pragma_update(None, "foreign_keys", "ON")?;
            Ok(conn)
        })
        .await
        .map_err(join_error)??;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub async fn run<F, T>(&self, f: F) -> Result<T, Error>
    where
        F: FnOnce(&mut Connection) -> Result<T, Error> + Send + 'static,
        T: Send + 'static,
    {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            f(&mut guard)
        })
        .await
        .map_err(join_error)?
    }
}

fn join_error(err: tokio::task::JoinError) -> Error {
    Error::ToSqlConversionFailure(Box::new(err))
}

fn invalid_data_error(msg: impl Into<String>) -> Error {
    Error::ToSqlConversionFailure(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        msg.into(),
    )))
}

pub async fn setup_connection(client_id: &str, user_id: &str) -> Result<GameplayDb, Error> {
    if !constants::is_client_id(client_id) || !constants::is_client_id(user_id) {
        return Err(invalid_data_error(format!(
            "Invalid ids for a gameplay database: {client_id:?}, {user_id:?}"
        )));
    }
    let databases_path = paths::GAMEPLAY_STORAGE.join(client_id).join(user_id);
    let database_file = databases_path.join("gameplay.db");
    if !databases_path.exists() {
        let _ = tokio::fs::create_dir_all(&databases_path).await;
    }

    info!("Setting up database at {:?}", database_file);
    GameplayDb::open(database_file).await
}

pub async fn has_statistics(database: &GameplayDb) -> bool {
    let res = database
        .run(|conn| {
            conn.query_row(
                "SELECT value FROM database_info WHERE key='stats_retrieved'",
                [],
                |row| row.get::<_, String>(0),
            )
        })
        .await;

    match res {
        Ok(value) => value.parse::<u8>().unwrap_or(0) != 0,
        Err(_) => false,
    }
}

pub async fn get_statistics(
    context: &HandlerContext,
    only_changed: bool,
) -> Result<DataSource<Vec<Stat>>, Error> {
    let database = context.db_connection().await;
    let only_changed_flag = u8::from(only_changed);
    let stats = database
        .run(move |conn| {
            let mut stats: Vec<Stat> = Vec::new();
            {
                let mut stmt = conn.prepare(
                    "SELECT s.id, s.key, s.increment_only,
                    i.value, i.default_value, i.min_value, i.max_value, i.max_change
                    FROM int_statistic AS i
                    JOIN statistic AS s
                    ON s.id = i.id
                    WHERE (?1=0 OR s.changed=1)",
                )?;
                let rows = stmt.query_map([only_changed_flag], |row| {
                    let id: i64 = row.get("id")?;
                    let key: String = row.get("key")?;
                    let increment_only: u8 = row.get("increment_only")?;
                    let values = FieldValue::Int {
                        value: row.get("value")?,
                        default_value: row.get("default_value")?,
                        min_value: row.get("min_value")?,
                        max_value: row.get("max_value")?,
                        max_change: row.get("max_change")?,
                    };
                    Ok(Stat::new(
                        id.to_string(),
                        key,
                        None,
                        increment_only == 1,
                        values,
                    ))
                })?;
                for row in rows {
                    stats.push(row?);
                }
            }

            {
                let mut stmt = conn.prepare(
                    r#"SELECT s.id, s.key, s.type, s.increment_only,
                    f.value, f.default_value, f.min_value, f.max_value, f.max_change, f.window
                    FROM float_statistic AS f
                    JOIN statistic AS s
                    ON s.id = f.id
                    WHERE (?1=0 OR s.changed=1)"#,
                )?;
                let rows = stmt.query_map([only_changed_flag], |row| {
                    let id: i64 = row.get("id")?;
                    let key: String = row.get("key")?;
                    let increment_only: u8 = row.get("increment_only")?;
                    let window: Option<f64> = row.get("window")?;
                    let value_type: String = row.get("type")?;
                    let value: f64 = row.get("value")?;
                    let default_value: Option<f64> = row.get("default_value")?;
                    let min_value: Option<f64> = row.get("min_value")?;
                    let max_value: Option<f64> = row.get("max_value")?;
                    let max_change: Option<f64> = row.get("max_change")?;
                    Ok((
                        id,
                        key,
                        increment_only,
                        window,
                        value_type,
                        value as f32,
                        default_value.map(|v| v as f32),
                        min_value.map(|v| v as f32),
                        max_value.map(|v| v as f32),
                        max_change.map(|v| v as f32),
                    ))
                })?;
                for row in rows {
                    let (
                        id,
                        key,
                        increment_only,
                        window,
                        value_type,
                        value,
                        default_value,
                        min_value,
                        max_value,
                        max_change,
                    ) = row?;
                    let values = match value_type.as_str() {
                        "FLOAT" => FieldValue::Float {
                            value,
                            default_value,
                            min_value,
                            max_value,
                            max_change,
                        },
                        "AVGRATE" => FieldValue::Avgrate {
                            value,
                            default_value,
                            min_value,
                            max_value,
                            max_change,
                        },
                        other => {
                            return Err(invalid_data_error(format!(
                                "Unsupported value type {other}"
                            )));
                        }
                    };
                    stats.push(Stat::new(
                        id.to_string(),
                        key,
                        window,
                        increment_only == 1,
                        values,
                    ));
                }
            }

            Ok(stats)
        })
        .await?;

    Ok(DataSource::Local(stats))
}

pub async fn set_statistics(database: GameplayDb, stats: &Vec<Stat>) -> Result<(), Error> {
    let stats = stats.clone();
    database
        .run(move |conn| {
            let tx = conn.transaction()?;

            for stat in &stats {
                let stat_id = stat
                    .stat_id()
                    .parse::<i64>()
                    .map_err(|err| Error::ToSqlConversionFailure(Box::new(err)))?;
                let stat_type = match stat.values() {
                    FieldValue::Int { .. } => "INT",
                    FieldValue::Float { .. } => "FLOAT",
                    FieldValue::Avgrate { .. } => "AVGRATE",
                };
                tx.execute(
                    "INSERT INTO statistic VALUES (?1, ?2, ?3, ?4, 0) ON CONFLICT(id)
                    DO UPDATE SET key=excluded.key, type=excluded.type, increment_only=excluded.increment_only",
                    params![
                        stat_id,
                        stat.stat_key(),
                        stat_type,
                        u8::from(*stat.increment_only()),
                    ],
                )?;

                match stat.values() {
                    FieldValue::Int {
                        value,
                        default_value,
                        max_value,
                        min_value,
                        max_change,
                    } => {
                        log::debug!("Inserting int");
                        tx.execute(
                            "INSERT INTO int_statistic VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (id)
                            DO UPDATE SET value=excluded.value, default_value=excluded.default_value,
                            min_value=excluded.min_value, max_change=excluded.max_change
                            WHERE int_statistic.id NOT IN (SELECT id FROM statistic WHERE changed=1)",
                            params![
                                stat_id,
                                value,
                                default_value.unwrap_or(0),
                                min_value,
                                max_value,
                                max_change,
                            ],
                        )?;
                    }

                    FieldValue::Float {
                        value,
                        default_value,
                        min_value,
                        max_value,
                        max_change,
                    }
                    | FieldValue::Avgrate {
                        value,
                        default_value,
                        min_value,
                        max_value,
                        max_change,
                    } => {
                        log::debug!("Inserting float");
                        tx.execute(
                            "INSERT INTO float_statistic VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (id)
                            DO UPDATE SET value=excluded.value, default_value=excluded.default_value,
                            min_value=excluded.min_value, max_change=excluded.max_change, window=excluded.window
                            WHERE float_statistic.id NOT IN (SELECT id FROM statistic WHERE changed=1)",
                            params![
                                stat_id,
                                f64::from(*value),
                                f64::from(default_value.unwrap_or(0.0)),
                                min_value.map(f64::from),
                                max_value.map(f64::from),
                                max_change.map(f64::from),
                                stat.window(),
                            ],
                        )?;
                    }
                }
            }

            tx.execute(
                "INSERT INTO database_info VALUES ('stats_retrieved', '1')
                 ON CONFLICT(key) DO UPDATE SET value='1'",
                [],
            )?;

            tx.commit()?;
            Ok(())
        })
        .await
}

pub async fn set_stat_float(
    context: &HandlerContext,
    stat_id: i64,
    value: f32,
) -> Result<(), Error> {
    let database = context.db_connection().await;
    database
        .run(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE float_statistic SET value=?1 WHERE id=?2",
                params![f64::from(value), stat_id],
            )?;
            tx.execute("UPDATE statistic SET changed=1 WHERE id=?1", [stat_id])?;
            tx.commit()?;
            Ok(())
        })
        .await
}

pub async fn set_stat_int(context: &HandlerContext, stat_id: i64, value: i32) -> Result<(), Error> {
    let database = context.db_connection().await;
    database
        .run(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE int_statistic SET value=?1 WHERE id=?2",
                params![value, stat_id],
            )?;
            tx.execute("UPDATE statistic SET changed=1 WHERE id=?1", [stat_id])?;
            tx.commit()?;
            Ok(())
        })
        .await
}

pub async fn get_stat_key(context: &HandlerContext, stat_id: i64) -> Result<String, Error> {
    let database = context.db_connection().await;
    database
        .run(move |conn| {
            conn.query_row("SELECT key FROM statistic WHERE id=?1", [stat_id], |row| {
                row.get(0)
            })
        })
        .await
}

pub async fn reset_stats(context: &HandlerContext) -> Result<(), Error> {
    let database = context.db_connection().await;
    database
        .run(|conn| {
            let tx = conn.transaction()?;
            tx.execute("UPDATE float_statistic SET value=default_value", [])?;
            tx.execute("UPDATE int_statistic SET value=default_value", [])?;
            tx.execute("UPDATE statistic SET changed=0", [])?;
            tx.commit()?;
            Ok(())
        })
        .await
}

pub async fn has_achievements(database: &GameplayDb) -> bool {
    let res = database
        .run(|conn| {
            conn.query_row(
                "SELECT value FROM database_info WHERE key='achievements_retrieved'",
                [],
                |row| row.get::<_, String>(0),
            )
        })
        .await;

    match res {
        Ok(value) => value.parse::<u8>().unwrap_or(0) != 0,
        Err(_) => false,
    }
}

fn achievement_from_database_row(row: &Row<'_>) -> Result<Achievement, Error> {
    let visible: u8 = row.get("visible_while_locked")?;
    let achievement_id: i64 = row.get("id")?;
    let rarity: f64 = row.get("rarity")?;
    Ok(Achievement::new(
        achievement_id.to_string(),
        row.get("key")?,
        row.get("name")?,
        row.get("description")?,
        row.get("image_url_locked")?,
        row.get("image_url_unlocked")?,
        visible == 1,
        row.get("unlock_time")?,
        rarity as f32,
        row.get("rarity_level_description")?,
        row.get("rarity_level_slug")?,
    ))
}

pub async fn get_achievements(
    context: &HandlerContext,
    only_changed: bool,
) -> Result<DataSource<AchievementData>, Error> {
    let database = context.db_connection().await;
    let only_changed_flag = u8::from(only_changed);
    let data = database
        .run(move |conn| {
            let achievements_mode: String = conn.query_row(
                "SELECT value FROM database_info WHERE key='achievements_mode'",
                [],
                |row| row.get(0),
            )?;

            let mut stmt = conn.prepare(
                r#"SELECT id, key, name, description, visible_while_locked,
                unlock_time, image_url_locked, image_url_unlocked, rarity,
                rarity_level_description, rarity_level_slug
                FROM achievement WHERE (?1=0 OR changed=1)"#,
            )?;
            let rows = stmt.query_map([only_changed_flag], achievement_from_database_row)?;
            let mut achievements = Vec::new();
            for row in rows {
                achievements.push(row?);
            }

            Ok(AchievementData {
                achievements,
                mode: achievements_mode,
            })
        })
        .await?;

    Ok(DataSource::Local(data))
}

pub async fn set_achievements(
    database: GameplayDb,
    achievements: &Vec<Achievement>,
    mode: &str,
) -> Result<(), Error> {
    let achievements = achievements.clone();
    let mode = mode.to_string();
    database
        .run(move |conn| {
            let tx = conn.transaction()?;

            for achievement in &achievements {
                let achievement_id = achievement
                    .achievement_id()
                    .parse::<i64>()
                    .map_err(|err| Error::ToSqlConversionFailure(Box::new(err)))?;

                tx.execute(
                    "INSERT INTO achievement VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, ?10, ?11)
                    ON CONFLICT(id) DO UPDATE SET key=excluded.key,
                    name=excluded.name, description=excluded.description,
                    visible_while_locked=excluded.visible_while_locked,
                    image_url_locked=excluded.image_url_locked,
                    image_url_unlocked=excluded.image_url_unlocked,
                    rarity=excluded.rarity, rarity_level_description=excluded.rarity_level_description,
                    rarity_level_slug=excluded.rarity_level_slug",
                    params![
                        achievement_id,
                        achievement.achievement_key(),
                        achievement.name(),
                        achievement.description(),
                        u32::from(*achievement.visible()),
                        achievement.date_unlocked(),
                        achievement.image_url_locked(),
                        achievement.image_url_unlocked(),
                        f64::from(*achievement.rarity()),
                        achievement.rarity_level_description(),
                        achievement.rarity_level_slug(),
                    ],
                )?;

                tx.execute(
                    "UPDATE achievement SET unlock_time=?1 WHERE id=?2 AND changed=0",
                    params![achievement.date_unlocked(), achievement_id],
                )?;
            }

            tx.execute(
                r"INSERT INTO database_info VALUES
                  ('achievements_retrieved', '1'), ('achievements_mode', ?1)
                  ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [&mode],
            )?;

            tx.commit()?;
            Ok(())
        })
        .await
}

pub async fn get_achievement(
    context: &HandlerContext,
    achievement_id: i64,
) -> Result<Achievement, Error> {
    let database = context.db_connection().await;
    database
        .run(move |conn| {
            conn.query_row(
                r#"SELECT id, key, name, description, visible_while_locked,
                unlock_time, image_url_locked, image_url_unlocked, rarity,
                rarity_level_description, rarity_level_slug
                FROM achievement WHERE id=?1"#,
                [achievement_id],
                achievement_from_database_row,
            )
        })
        .await
}

pub async fn get_achievement_by_key(
    context: &HandlerContext,
    achievement_key: String,
) -> Result<Achievement, Error> {
    let database = context.db_connection().await;
    database
        .run(move |conn| {
            conn.query_row(
                r#"SELECT id, key, name, description, visible_while_locked,
                unlock_time, image_url_locked, image_url_unlocked, rarity,
                rarity_level_description, rarity_level_slug
                FROM achievement WHERE key=?1"#,
                [&achievement_key],
                achievement_from_database_row,
            )
        })
        .await
}

pub async fn set_achievement(
    context: &HandlerContext,
    achievement_id: i64,
    date_unlocked: Option<String>,
) -> Result<(), Error> {
    let database = context.db_connection().await;
    database
        .run(move |conn| {
            conn.execute(
                "UPDATE achievement SET changed=1, unlock_time=?1 WHERE id=?2",
                params![date_unlocked, achievement_id],
            )?;
            Ok(())
        })
        .await
}

pub async fn reset_achievements(context: &HandlerContext) -> Result<(), Error> {
    let database = context.db_connection().await;
    database
        .run(|conn| {
            conn.execute("UPDATE achievement SET changed=0, unlock_time=NULL", [])?;
            Ok(())
        })
        .await
}

pub async fn update_leaderboards(
    context: &HandlerContext,
    leaderboard_definitions: &Vec<LeaderboardDefinition>,
) -> Result<(), Error> {
    let database = context.db_connection().await;
    let defs = leaderboard_definitions.clone();
    database
        .run(move |conn| {
            let tx = conn.transaction()?;

            for def in &defs {
                let sort_method = match def.sort_method().as_str() {
                    "desc" => "SORT_METHOD_DESCENDING",
                    _ => "SORT_METHOD_ASCENDING",
                };
                let display_type = match def.display_type().as_str() {
                    "seconds" => "DISPLAY_TYPE_TIME_SECONDS",
                    "milliseconds" => "DISPLAY_TYPE_TIME_MILLISECONDS",
                    _ => "DISPLAY_TYPE_NUMERIC",
                };
                log::trace!("Inserting new leaderboard entry {}", def.key());
                tx.execute(
                    r"INSERT INTO leaderboard (id, key, name, sort_method, display_type, changed)
                        VALUES (?1, ?2, ?3, ?4, ?5, 0)
                        ON CONFLICT(id) DO UPDATE
                        SET key=excluded.key,name=excluded.name,
                        sort_method=excluded.sort_method,display_type=excluded.display_type",
                    params![def.id(), def.key(), def.name(), sort_method, display_type],
                )?;
            }

            tx.commit()?;
            Ok(())
        })
        .await
}

fn row_to_leaderboard_def(row: &Row<'_>) -> Result<LeaderboardDefinition, Error> {
    let id: i64 = row.get("id")?;
    let key: String = row.get("key")?;
    let name: String = row.get("name")?;
    let sort_method: String = row.get("sort_method")?;
    let display_type: String = row.get("display_type")?;

    let sort_method = match sort_method.as_str() {
        "SORT_METHOD_DESCENDING" => "desc",
        _ => "asc",
    }
    .to_string();
    let display_type = match display_type.as_str() {
        "DISPLAY_TYPE_TIME_SECONDS" => "seconds",
        "DISPLAY_TYPE_TIME_MILLISECONDS" => "milliseconds",
        _ => "numeric",
    }
    .to_string();
    Ok(LeaderboardDefinition::new(
        id.to_string(),
        key,
        name,
        sort_method,
        display_type,
    ))
}

pub async fn get_leaderboards_defs<I, K, V>(
    context: &HandlerContext,
    params: I,
) -> Result<Vec<LeaderboardDefinition>, Error>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str> + std::fmt::Display,
{
    let database = context.db_connection().await;
    let keys_filter = params
        .into_iter()
        .find(|(k, _v)| k.as_ref() == "keys")
        .map(|(_, v)| v.to_string());

    let leaderboards = database
        .run(|conn| {
            let mut stmt = conn.prepare("SELECT * FROM leaderboard")?;
            let rows = stmt.query_map([], row_to_leaderboard_def)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
        .await?;

    if let Some(value) = keys_filter {
        let ids: Vec<&str> = value.split(',').collect();
        return Ok(leaderboards
            .into_iter()
            .filter(|x| ids.contains(&x.id().as_str()))
            .collect());
    }
    Ok(leaderboards)
}

pub async fn get_leaderboards_score_changed(
    context: &HandlerContext,
) -> Result<Vec<(i64, i32, u32, u32, bool, String)>, Error> {
    let database = context.db_connection().await;
    database
        .run(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, score, rank, force_update, details, entry_total_count FROM leaderboard WHERE changed=1",
            )?;
            let rows = stmt.query_map([], |row| {
                let id: i64 = row.get("id")?;
                let score: i32 = row.get("score")?;
                let rank: u32 = row.get("rank")?;
                let entry_total_count: u32 = row.get("entry_total_count")?;
                let force: bool = row.get("force_update")?;
                let details: String = row.get("details")?;
                Ok((id, score, rank, entry_total_count, force, details))
            })?;
            let mut leaderboards = Vec::new();
            for row in rows {
                leaderboards.push(row?);
            }
            Ok(leaderboards)
        })
        .await
}

pub async fn get_leaderboard_score(
    context: &HandlerContext,
    leaderboard_id: &str,
) -> Result<(i32, u32, u32, bool, String), Error> {
    let database = context.db_connection().await;
    let leaderboard_id = leaderboard_id.to_string();
    database
        .run(move |conn| {
            conn.query_row(
                "SELECT score, rank, force_update, details, entry_total_count FROM leaderboard WHERE id = ?1",
                [&leaderboard_id],
                |row| {
                    let score: i32 = row.get("score")?;
                    let rank: u32 = row.get("rank")?;
                    let entry_total_count: u32 = row.get("entry_total_count")?;
                    let force: bool = row.get("force_update")?;
                    let details: String = row.get("details")?;
                    Ok((score, rank, entry_total_count, force, details))
                },
            )
        })
        .await
}

pub async fn set_leaderboad_changed(
    context: &HandlerContext,
    leaderboard_id: &str,
    changed: bool,
) -> Result<(), Error> {
    let database = context.db_connection().await;
    let leaderboard_id = leaderboard_id.to_string();
    database
        .run(move |conn| {
            conn.execute(
                "UPDATE leaderboard SET changed=?1 WHERE id = ?2",
                params![changed, leaderboard_id],
            )?;
            Ok(())
        })
        .await
}

pub async fn set_leaderboard_score(
    context: &HandlerContext,
    leaderboard_id: &str,
    score: i32,
    force: bool,
    details: &str,
) -> Result<(), Error> {
    let database = context.db_connection().await;
    let leaderboard_id = leaderboard_id.to_string();
    let details = details.to_string();
    database
        .run(move |conn| {
            conn.execute(
                "UPDATE leaderboard SET score=?1, force_update=?2, details=?3 WHERE id = ?4",
                params![score, u8::from(force), details, leaderboard_id],
            )?;
            Ok(())
        })
        .await
}

pub async fn set_leaderboard_rank(
    context: &HandlerContext,
    leaderboard_id: &str,
    rank: u32,
    total_entries: u32,
) -> Result<(), Error> {
    let database = context.db_connection().await;
    let leaderboard_id = leaderboard_id.to_string();
    database
        .run(move |conn| {
            conn.execute(
                "UPDATE leaderboard SET score=?1, entry_total_count=?2 WHERE id = ?3",
                params![rank, total_entries, leaderboard_id],
            )?;
            Ok(())
        })
        .await
}

pub async fn get_session_time(context: &HandlerContext) -> Result<u32, Error> {
    let database = context.db_connection().await;
    database
        .run(|conn| {
            let value: i64 =
                conn.query_row("SELECT time_played FROM game_info", [], |row| row.get(0))?;
            Ok(value as u32)
        })
        .await
}

pub async fn set_session_time(context: &HandlerContext, time_sum: u32) -> Result<(), Error> {
    let database = context.db_connection().await;
    database
        .run(move |conn| {
            let affected = conn.execute("UPDATE game_info SET time_played=?1", [time_sum])?;
            if affected == 0 {
                conn.execute("INSERT INTO game_info VALUES (?1)", [time_sum])?;
            }
            Ok(())
        })
        .await
}

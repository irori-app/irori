//! On-demand SQLite details layer (`details.sqlite`) for LaunchBox's
//! database: descriptions, dates, companies, series, genres, game modes,
//! community ratings, gameplay screenshots, fanart backgrounds, and clear
//! logos, kept out of steady-state RAM until a game page or fetcher asks for
//! one `DatabaseID`.

use std::path::Path;

use anyhow::{Context as _, Result};
use irori_core::{CriticScore, ExtraInfo, GameMode, game_mode};
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use super::{IMAGE_BASE, SOURCE_NAME};

/// SQLite file holding per-game LaunchBox details in the index folder.
pub(super) const DETAILS_FILE: &str = "details.sqlite";
/// Staging file written atomically before renaming to [`DETAILS_FILE`].
pub(super) const DETAILS_PART: &str = "details.sqlite.part";

/// Detailed metadata and extra artwork of one LaunchBox game (`DatabaseID`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchBoxDetails {
    pub id: u32,
    pub overview: Option<String>,
    /// `YYYY-MM-DD` (or `YYYY`).
    pub release_date: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub series: Option<String>,
    pub genres: Vec<String>,
    pub game_modes: Vec<GameMode>,
    /// Community rating scaled to 0-100.
    pub rating: Option<u8>,
    /// Plain file names on LaunchBox's image server (`Screenshot - Gameplay` / `Game Title`).
    pub screenshots: Vec<String>,
    /// Plain file names (`Fanart - Background`).
    pub fanarts: Vec<String>,
    /// Plain file names (`Clear Logo`).
    pub logos: Vec<String>,
}

impl LaunchBoxDetails {
    /// Whether this record holds any useful detail or artwork beyond its id.
    pub fn is_empty(&self) -> bool {
        self.overview.is_none()
            && self.release_date.is_none()
            && self.developer.is_none()
            && self.publisher.is_none()
            && self.series.is_none()
            && self.genres.is_empty()
            && self.game_modes.is_empty()
            && self.rating.is_none()
            && self.screenshots.is_empty()
            && self.fanarts.is_empty()
            && self.logos.is_empty()
    }

    pub fn screenshot_urls(&self) -> Vec<String> {
        self.screenshots
            .iter()
            .map(|f| format!("{IMAGE_BASE}{f}"))
            .collect()
    }

    pub fn fanart_urls(&self) -> Vec<String> {
        self.fanarts
            .iter()
            .map(|f| format!("{IMAGE_BASE}{f}"))
            .collect()
    }

    pub fn logo_urls(&self) -> Vec<String> {
        self.logos
            .iter()
            .map(|f| format!("{IMAGE_BASE}{f}"))
            .collect()
    }
}

/// Write `rows` atomically to `<dir>/details.sqlite`. Blocking.
pub(super) fn write_db(dir: &Path, rows: &[LaunchBoxDetails]) -> Result<()> {
    let part = dir.join(DETAILS_PART);
    let final_path = dir.join(DETAILS_FILE);
    match std::fs::remove_file(&part) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(e).with_context(|| format!("Could not remove {}", part.display()));
        }
        _ => {}
    }
    let write_res = (|| -> Result<()> {
        let mut conn = Connection::open(&part)
            .with_context(|| format!("Could not create {}", part.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = OFF;
             PRAGMA synchronous = OFF;
             PRAGMA temp_store = MEMORY;
             CREATE TABLE games (
                 id INTEGER PRIMARY KEY,
                 overview TEXT,
                 release_date TEXT,
                 developer TEXT,
                 publisher TEXT,
                 series TEXT,
                 genres TEXT NOT NULL,
                 game_modes TEXT NOT NULL,
                 rating INTEGER,
                 screenshots TEXT NOT NULL,
                 fanarts TEXT NOT NULL,
                 logos TEXT NOT NULL
             );",
        )
        .context("Could not initialize LaunchBox details schema")?;

        let tx = conn
            .transaction()
            .context("Could not begin LaunchBox details transaction")?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO games (
                         id, overview, release_date, developer, publisher, series,
                         genres, game_modes, rating, screenshots, fanarts, logos
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                )
                .context("Could not prepare LaunchBox details insert")?;
            for row in rows {
                if row.is_empty() {
                    continue;
                }
                let genres = serde_json::to_string(&row.genres).unwrap_or_else(|_| "[]".into());
                let modes = serde_json::to_string(&row.game_modes).unwrap_or_else(|_| "[]".into());
                let shots = serde_json::to_string(&row.screenshots).unwrap_or_else(|_| "[]".into());
                let fanarts = serde_json::to_string(&row.fanarts).unwrap_or_else(|_| "[]".into());
                let logos = serde_json::to_string(&row.logos).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    i64::from(row.id),
                    row.overview.as_deref(),
                    row.release_date.as_deref(),
                    row.developer.as_deref(),
                    row.publisher.as_deref(),
                    row.series.as_deref(),
                    genres,
                    modes,
                    row.rating.map(i64::from),
                    shots,
                    fanarts,
                    logos,
                ])
                .context("Could not insert LaunchBox details row")?;
            }
        }
        tx.commit()
            .context("Could not commit LaunchBox details database")?;
        Ok(())
    })();

    if let Err(e) = write_res {
        if let Err(rm) = std::fs::remove_file(&part)
            && rm.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("cleaning up {}: {rm}", part.display());
        }
        return Err(e);
    }
    std::fs::rename(&part, &final_path)
        .with_context(|| format!("Could not move {} into place", final_path.display()))?;
    Ok(())
}

/// Read one game's details by `DatabaseID` from `<dir>/details.sqlite`. Blocking.
pub(super) fn read_details(dir: &Path, id: u32) -> Option<LaunchBoxDetails> {
    let path = dir.join(DETAILS_FILE);
    let conn = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let mut stmt = conn
        .prepare(
            "SELECT id, overview, release_date, developer, publisher, series,
                    genres, game_modes, rating, screenshots, fanarts, logos
             FROM games WHERE id = ?1",
        )
        .ok()?;
    stmt.query_row(params![i64::from(id)], |r| {
        let genres_raw: String = r.get(6)?;
        let modes_raw: String = r.get(7)?;
        let rating_raw: Option<i64> = r.get(8)?;
        let shots_raw: String = r.get(9)?;
        let fanarts_raw: String = r.get(10)?;
        let logos_raw: String = r.get(11)?;
        Ok(LaunchBoxDetails {
            id,
            overview: r.get(1)?,
            release_date: r.get(2)?,
            developer: r.get(3)?,
            publisher: r.get(4)?,
            series: r.get(5)?,
            genres: serde_json::from_str(&genres_raw).unwrap_or_default(),
            game_modes: serde_json::from_str(&modes_raw).unwrap_or_default(),
            rating: rating_raw.and_then(|v| u8::try_from(v).ok()),
            screenshots: serde_json::from_str(&shots_raw).unwrap_or_default(),
            fanarts: serde_json::from_str(&fanarts_raw).unwrap_or_default(),
            logos: serde_json::from_str(&logos_raw).unwrap_or_default(),
        })
    })
    .optional()
    .ok()
    .flatten()
}

/// Fill missing fields of `info` with LaunchBox's detailed record.
pub fn fill_extra(info: &mut ExtraInfo, details: &LaunchBoxDetails) -> bool {
    let mut filled = false;
    if info
        .description
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
        && let Some(overview) = details
            .overview
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        info.description = Some(overview.to_owned());
        filled = true;
    }
    if info
        .release_date
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
        && let Some(date) = details.release_date.as_deref().filter(|s| !s.is_empty())
    {
        info.release_date = Some(date.to_owned());
        filled = true;
    }
    if info.developers.is_empty()
        && let Some(dev) = details.developer.as_deref().filter(|s| !s.is_empty())
    {
        info.developers = vec![dev.to_owned()];
        filled = true;
    }
    if info.publishers.is_empty()
        && let Some(pub_) = details.publisher.as_deref().filter(|s| !s.is_empty())
    {
        info.publishers = vec![pub_.to_owned()];
        filled = true;
    }
    if info.series.is_none()
        && let Some(series) = details.series.as_deref().filter(|s| !s.is_empty())
    {
        info.series = Some(series.to_owned());
        filled = true;
    }
    if info.genres.is_empty() && !details.genres.is_empty() {
        info.genres = details.genres.clone();
        filled = true;
    }
    if info.game_modes.is_empty() && !details.game_modes.is_empty() {
        info.game_modes = game_mode::normalized(details.game_modes.clone());
        filled = true;
    }
    if info.score.is_none()
        && let Some(score) = details.rating.filter(|&s| (1..=100).contains(&s))
    {
        info.score = Some(CriticScore {
            source: SOURCE_NAME.into(),
            score,
        });
        filled = true;
    }
    if info.screenshots.is_empty() && !details.screenshots.is_empty() {
        info.screenshots = details.screenshot_urls();
        filled = true;
    }
    if info.art_background.is_none()
        && let Some(url) = details.fanart_urls().into_iter().next()
    {
        info.art_background = Some(url);
        filled = true;
    }
    if info.art_logo.is_none()
        && let Some(url) = details.logo_urls().into_iter().next()
    {
        info.art_logo = Some(url);
        filled = true;
    }
    if filled {
        info.note_source(SOURCE_NAME);
    }
    filled
}

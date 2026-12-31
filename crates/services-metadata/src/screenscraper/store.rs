//! On-disk storage for ScreenScraper downloads under `<data>/media/screenscraper/`.
//!
//! `index.json` stores **relative paths only** inside the root directory so
//! portable/Flatpak installs stay relocatable and raw ScreenScraper URLs
//! (which embed credentials in the query string) are never persisted.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::{GameId, Paths};
use irori_core_io::{fs_guard, json_store};
use irori_settings_schema::AppSettings;
use serde::{Deserialize, Serialize};

const INDEX_FILE: &str = "index.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenScraperEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fanart: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synopsis: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    /// True when the user explicitly requested `Replace downloaded`, allowing
    /// ScreenScraper artwork to override emulator/LaunchBox artwork (never
    /// overriding the user's own manual artwork choices).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub art_override: bool,
}

impl ScreenScraperEntry {
    pub(crate) fn is_empty(&self) -> bool {
        self.video.is_none()
            && self.cover.is_none()
            && self.logo.is_none()
            && self.fanart.is_none()
            && self.screenshot.is_none()
            && self.manual.is_none()
            && self.synopsis.is_none()
            && self.developer.is_none()
            && self.publisher.is_none()
            && self.genres.is_empty()
            && self.release_date.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenScraperIndex {
    pub games: BTreeMap<String, ScreenScraperEntry>,
}

pub(crate) fn root() -> PathBuf {
    Paths::get().screenscraper_media_dir()
}

fn sanitize_segment(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out == "." || out == ".." {
        out = "game".into();
    }
    out
}

pub(crate) fn game_dir_rel(id: &GameId) -> PathBuf {
    PathBuf::from(sanitize_segment(id.runner.id())).join(sanitize_segment(&id.app_name))
}

pub(crate) fn resolve_rel(rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute()
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    Some(root().join(p))
}

pub(crate) fn load_index() -> ScreenScraperIndex {
    json_store::read_or_default(&root().join(INDEX_FILE))
}

pub(crate) fn save_index(index: &ScreenScraperIndex) -> Result<()> {
    let dir = root();
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    json_store::write(&dir.join(INDEX_FILE), index).context("writing ScreenScraper index")
}

pub(crate) fn total_bytes() -> u64 {
    fn walk(dir: &Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        entries
            .flatten()
            .map(|e| match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path()),
                Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => 0,
            })
            .sum()
    }
    walk(&root())
}

pub(crate) fn remove_game_dir(id: &GameId, app: &AppSettings) -> Result<()> {
    let dir = root().join(game_dir_rel(id));
    if dir.exists() {
        fs_guard::remove_guarded_dir_all(&dir, app)
            .with_context(|| format!("removing {}", dir.display()))?;
    }
    Ok(())
}

pub(crate) fn clear_all(app: &AppSettings) -> Result<()> {
    let dir = root();
    if dir.exists() {
        fs_guard::remove_guarded_dir_all(&dir, app)
            .with_context(|| format!("removing {}", dir.display()))?;
    }
    Ok(())
}

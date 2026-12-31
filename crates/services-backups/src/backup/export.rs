//! Offline library export to CSV (RFC 4180) and JSON using locally cached
//! metadata, enrichment overlays, and user data.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use irori_core::ControllerSupport;
use irori_core_io::json_store;
use irori_services::play_status::PlayStatus;
use serde::Serialize;

use crate::Svc;

/// File format of a game list export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Json,
}

/// One game in an export.
///
/// The first 15 fields preserve the original v1 CSV column order and JSON keys;
/// newer categorization metadata fields are strictly appended afterward so
/// existing parsers keep working unchanged.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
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
    pub developer: String,
    pub publisher: String,
    pub genres: Vec<String>,
    pub tags: Vec<String>,
    pub store_tags: Vec<String>,
    pub themes: Vec<String>,
    pub series: String,
    pub game_modes: Vec<String>,
    pub controller_support: String,
    pub age_ratings: Vec<String>,
    pub play_status: String,
    pub user_rating: Option<u8>,
    pub system: String,
    pub steam_app_id: Option<u32>,
    pub hltb_main_minutes: Option<u32>,
    pub store_url: String,
}

/// Stable `snake_case` identifier for an explicit [`PlayStatus`].
///
/// Mapped directly instead of going through `PlayStatus`'s `camelCase` serde
/// format so exported values match `GameMode::id()` and `ExportedGame` keys.
fn play_status_id(status: PlayStatus) -> &'static str {
    match status {
        PlayStatus::NotPlayed => "not_played",
        PlayStatus::PlanToPlay => "plan_to_play",
        PlayStatus::Playing => "playing",
        PlayStatus::OnHold => "on_hold",
        PlayStatus::Beaten => "beaten",
        PlayStatus::Abandoned => "abandoned",
    }
}

/// Stable lowercase identifier for [`ControllerSupport`].
fn controller_support_id(support: ControllerSupport) -> &'static str {
    match support {
        ControllerSupport::Full => "full",
        ControllerSupport::Partial => "partial",
    }
}

impl Svc {
    /// Every game in the library, for an export, using only local in-memory
    /// caches (zero network calls).
    pub fn exported_games(&self) -> Vec<ExportedGame> {
        let library = self.library();
        let user = self.userdata.snapshot();
        let hltb = self.metadata.hltb_times();
        // `user.categories` is a `BTreeMap`, so pre-indexed lists are already sorted.
        let mut categories_by_game: HashMap<&str, Vec<&str>> = HashMap::new();
        for (name, games) in &user.categories {
            for key in games {
                categories_by_game
                    .entry(key.as_str())
                    .or_default()
                    .push(name.as_str());
            }
        }
        // Fixed read-lock acquisition order matching `Backend::rebuild_library_inner`.
        let store_facts = self.metadata.store_facts.read();
        let steam_links = self.metadata.steam_links.read();
        library
            .games
            .iter()
            .map(|g| {
                let key = g.key_str();
                let key_str = key.as_str();
                let record = user.playtime.get(key_str);
                let categories: Vec<String> = categories_by_game
                    .get(key_str)
                    .map(|cats| cats.iter().map(|c| (*c).to_string()).collect())
                    .unwrap_or_default();
                let (series, themes) = store_facts.series_and_themes(key_str);
                let store_tags: Vec<String> = library
                    .store_tags(g)
                    .iter()
                    .map(|tag| tag.as_ref().to_owned())
                    .collect();
                let game_modes: Vec<String> = library
                    .game_modes(g)
                    .iter()
                    .map(|mode| mode.id().to_owned())
                    .collect();
                let controller_support = library
                    .controller_support(g)
                    .map(|c| controller_support_id(c).to_owned())
                    .unwrap_or_default();
                let age_ratings: Vec<String> =
                    library.age_ratings(g).iter().map(|r| r.title()).collect();
                let play_status = user
                    .play_status
                    .get(key_str)
                    .map(|r| play_status_id(r.status).to_owned())
                    .unwrap_or_default();
                let steam_app_id = steam_links.linked_with_key(key_str, g).app_id();
                let hltb_main_minutes = hltb
                    .minutes
                    .get(key_str)
                    .map(|m| m[0])
                    .filter(|&mins| mins > 0);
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
                    favourite: user.favourites.contains(key_str),
                    hidden: user.hidden.contains(key_str),
                    categories,
                    release_date: library
                        .release_date(g)
                        .map(str::to_owned)
                        .unwrap_or_default(),
                    score: library.rating(g),
                    date_added: g
                        .date_added
                        .clone()
                        .or_else(|| user.first_seen.get(key_str).cloned())
                        .unwrap_or_default(),
                    developer: g.developer.clone().unwrap_or_default(),
                    publisher: g.publisher.clone().unwrap_or_default(),
                    genres: g.genres.clone(),
                    tags: g.tags.clone(),
                    store_tags,
                    themes: themes.to_vec(),
                    series: series.map(str::to_owned).unwrap_or_default(),
                    game_modes,
                    controller_support,
                    age_ratings,
                    play_status,
                    user_rating: user.ratings.get(key_str).copied(),
                    system: g.system.clone().unwrap_or_default(),
                    steam_app_id,
                    hltb_main_minutes,
                    store_url: g.store_url.clone().unwrap_or_default(),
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

const CSV_HEADER: &str = "title,store,app_name,installed,platform,install_path,size_bytes,\
playtime_minutes,last_played,favourite,hidden,categories,release_date,score,date_added,\
developer,publisher,genres,tags,store_tags,themes,series,game_modes,controller_support,\
age_ratings,play_status,user_rating,system,steam_app_id,hltb_main_minutes,store_url\r\n";

fn push_field(out: &mut String, value: &str) {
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

fn push_list_field(out: &mut String, buf: &mut String, items: &[String]) {
    buf.clear();
    for (ix, item) in items.iter().enumerate() {
        if ix > 0 {
            buf.push_str("; ");
        }
        buf.push_str(item);
    }
    push_field(out, buf);
}

fn push_bool(out: &mut String, value: bool) {
    out.push_str(if value { "true" } else { "false" });
}

fn push_u64(out: &mut String, value: u64) {
    out.push_str(&value.to_string());
}

fn push_opt_u64(out: &mut String, value: Option<u64>) {
    if let Some(n) = value {
        out.push_str(&n.to_string());
    }
}

/// The games as CSV with a header row (RFC 4180 quoting; multi-value fields
/// joined by `; `).
pub(crate) fn to_csv(games: &[ExportedGame]) -> String {
    let mut out = String::with_capacity(CSV_HEADER.len() + games.len() * 256);
    out.push_str(CSV_HEADER);
    let mut list_buf = String::new();
    for g in games {
        push_field(&mut out, &g.title);
        out.push(',');
        push_field(&mut out, &g.store);
        out.push(',');
        push_field(&mut out, &g.app_name);
        out.push(',');
        push_bool(&mut out, g.installed);
        out.push(',');
        push_field(&mut out, &g.platform);
        out.push(',');
        push_field(&mut out, &g.install_path);
        out.push(',');
        push_u64(&mut out, g.size_bytes);
        out.push(',');
        push_u64(&mut out, g.playtime_minutes);
        out.push(',');
        push_field(&mut out, &g.last_played);
        out.push(',');
        push_bool(&mut out, g.favourite);
        out.push(',');
        push_bool(&mut out, g.hidden);
        out.push(',');
        push_list_field(&mut out, &mut list_buf, &g.categories);
        out.push(',');
        push_field(&mut out, &g.release_date);
        out.push(',');
        push_opt_u64(&mut out, g.score.map(u64::from));
        out.push(',');
        push_field(&mut out, &g.date_added);
        out.push(',');
        push_field(&mut out, &g.developer);
        out.push(',');
        push_field(&mut out, &g.publisher);
        out.push(',');
        push_list_field(&mut out, &mut list_buf, &g.genres);
        out.push(',');
        push_list_field(&mut out, &mut list_buf, &g.tags);
        out.push(',');
        push_list_field(&mut out, &mut list_buf, &g.store_tags);
        out.push(',');
        push_list_field(&mut out, &mut list_buf, &g.themes);
        out.push(',');
        push_field(&mut out, &g.series);
        out.push(',');
        push_list_field(&mut out, &mut list_buf, &g.game_modes);
        out.push(',');
        push_field(&mut out, &g.controller_support);
        out.push(',');
        push_list_field(&mut out, &mut list_buf, &g.age_ratings);
        out.push(',');
        push_field(&mut out, &g.play_status);
        out.push(',');
        push_opt_u64(&mut out, g.user_rating.map(u64::from));
        out.push(',');
        push_field(&mut out, &g.system);
        out.push(',');
        push_opt_u64(&mut out, g.steam_app_id.map(u64::from));
        out.push(',');
        push_opt_u64(&mut out, g.hltb_main_minutes.map(u64::from));
        out.push(',');
        push_field(&mut out, &g.store_url);
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;

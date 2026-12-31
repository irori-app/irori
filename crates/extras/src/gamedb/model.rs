//! LizardByte GameDB published JSON schema and mapping to [`GameDbGame`] / [`ExtraInfo`].

use irori_core::{
    AgeRating, CriticScore, ExtraInfo, GameMode, RatingSystem, age_rating, game_mode,
};
use serde::{Deserialize, Serialize};

use crate::igdb::{ImageSize, image_url};

pub const SOURCE_NAME: &str = "GameDB";

/// Verified native PC store identity (Steam or GOG).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnStoreId {
    Steam(u32),
    Gog(u64),
}

impl OwnStoreId {
    fn source_and_id(self) -> (u32, u64) {
        match self {
            Self::Steam(id) => (1, u64::from(id)),
            Self::Gog(id) => (5, id),
        }
    }

    pub(super) fn cache_key(self) -> String {
        match self {
            Self::Steam(id) => format!("steam-{id}"),
            Self::Gog(id) => format!("gog-{id}"),
        }
    }

    pub(super) fn matches(self, raw: &RawGame) -> bool {
        let (src, uid) = self.source_and_id();
        raw.external_games
            .iter()
            .any(|e| e.source() == Some(src) && e.numeric_uid() == Some(uid))
    }

    pub(super) fn contradicts(self, raw: &RawGame) -> bool {
        let (src, _) = self.source_and_id();
        !self.matches(raw)
            && raw
                .external_games
                .iter()
                .any(|e| e.source() == Some(src) && e.numeric_uid().is_some())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum ExternalSource {
    Id(u32),
    Object { id: u32 },
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct ExternalGame {
    uid: Option<String>,
    external_game_source: Option<ExternalSource>,
}

impl ExternalGame {
    fn source(&self) -> Option<u32> {
        self.external_game_source.as_ref().map(|s| match s {
            ExternalSource::Id(id) | ExternalSource::Object { id } => *id,
        })
    }

    fn numeric_uid(&self) -> Option<u64> {
        let uid = self.uid.as_deref()?;
        if uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        uid.parse().ok().filter(|id| *id > 0)
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Named {
    pub(super) id: Option<u64>,
    pub(super) name: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Company {
    company: Option<Named>,
    developer: bool,
    publisher: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct RatingCategory {
    rating: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct RawRating {
    organization: Option<Named>,
    rating_category: Option<RatingCategory>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Release {
    date: Option<i64>,
    y: Option<u32>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct RawImage {
    url: Option<String>,
    image_id: Option<String>,
}

impl RawImage {
    /// Extract a validated IGDB image ID without ever forwarding arbitrary remote URLs.
    fn validated_id(&self) -> Option<String> {
        let valid = |id: &str| {
            !id.is_empty()
                && id.len() <= 64
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        };
        if let Some(id) = self.image_id.as_deref().filter(|id| valid(id)) {
            return Some(id.to_owned());
        }
        let url = self.url.as_deref()?;
        let path = url
            .strip_prefix("//images.igdb.com/igdb/image/upload/")
            .or_else(|| url.strip_prefix("https://images.igdb.com/igdb/image/upload/"))?;
        let (size, file) = path.split_once('/')?;
        if !size.starts_with("t_") || !valid(size) {
            return None;
        }
        let stem = file
            .strip_suffix(".jpg")
            .or_else(|| file.strip_suffix(".png"))?;
        valid(stem).then(|| stem.to_owned())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum PlatformRef {
    Id(u64),
    Object(Named),
}

impl PlatformRef {
    fn id(&self) -> Option<u64> {
        match self {
            Self::Id(id) => Some(*id),
            Self::Object(n) => n.id,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct RawGame {
    pub(super) id: u64,
    pub(super) name: String,
    summary: Option<String>,
    storyline: Option<String>,
    first_release_date: Option<i64>,
    release_dates: Vec<Release>,
    aggregated_rating: Option<f64>,
    cover: Option<RawImage>,
    artworks: Vec<RawImage>,
    screenshots: Vec<RawImage>,
    genres: Vec<Named>,
    themes: Vec<Named>,
    game_modes: Vec<Named>,
    collection: Option<Named>,
    collections: Vec<Named>,
    franchises: Vec<Named>,
    involved_companies: Vec<Company>,
    age_ratings: Vec<RawRating>,
    platforms: Vec<PlatformRef>,
    pub(super) external_games: Vec<ExternalGame>,
}

impl RawGame {
    /// True when the record includes a PC platform (Windows 6, Linux 3, Mac 14, DOS 13)
    /// or lists no platforms at all.
    pub(super) fn is_pc(&self) -> bool {
        if self.platforms.is_empty() {
            return true;
        }
        self.platforms
            .iter()
            .filter_map(PlatformRef::id)
            .any(|id| matches!(id, 3 | 6 | 13 | 14))
    }

    pub(super) fn has_any_platform(&self, wanted: &[u64]) -> bool {
        self.platforms
            .iter()
            .filter_map(PlatformRef::id)
            .any(|id| wanted.contains(&id))
    }

    pub(super) fn year(&self) -> Option<u32> {
        if let Some(ts) = self.first_release_date
            && let Ok(dt) = time::OffsetDateTime::from_unix_timestamp(ts)
            && let Ok(y) = u32::try_from(dt.year())
        {
            return Some(y);
        }
        self.release_dates.iter().filter_map(|r| r.y).min()
    }
}

/// Normalized game record fetched from LizardByte GameDB.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameDbGame {
    pub id: u64,
    pub name: String,
    pub summary: Option<String>,
    pub release_date: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub genres: Vec<String>,
    pub themes: Vec<String>,
    pub series: Option<String>,
    pub game_modes: Vec<GameMode>,
    pub age_ratings: Vec<AgeRating>,
    pub critic_rating: Option<u8>,
    pub cover: Option<String>,
    pub artworks: Vec<String>,
    pub screenshots: Vec<String>,
}

impl GameDbGame {
    pub fn release_year(&self) -> Option<u32> {
        self.release_date.as_deref()?.get(..4)?.parse().ok()
    }

    pub fn cover_url(&self, size: ImageSize) -> Option<String> {
        image_url(self.cover.as_deref()?, size)
    }

    pub fn background_url(&self) -> Option<String> {
        self.artworks
            .first()
            .or_else(|| self.screenshots.first())
            .and_then(|id| image_url(id, ImageSize::FullHD))
    }

    pub fn screenshot_urls(&self) -> Vec<String> {
        self.screenshots
            .iter()
            .take(12)
            .filter_map(|id| image_url(id, ImageSize::FullHD))
            .collect()
    }
}

fn format_date(unix: i64) -> Option<String> {
    let dt = time::OffsetDateTime::from_unix_timestamp(unix).ok()?;
    Some(format!(
        "{:04}-{:02}-{:02}",
        dt.year(),
        u8::from(dt.month()),
        dt.day()
    ))
}

fn map_igdb_mode(name: &str) -> Option<GameMode> {
    let key: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    match key.as_str() {
        "singleplayer" => Some(GameMode::Single),
        "cooperative" | "coop" => Some(GameMode::Coop),
        "splitscreen" => Some(GameMode::Local),
        "multiplayer" | "battleroyale" => Some(GameMode::Online),
        "massivelymultiplayeronlinemmo" | "mmo" => Some(GameMode::Mmo),
        _ => None,
    }
}

fn rating_code(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "three" => "3".into(),
        "six" => "6".into(),
        "seven" => "7".into(),
        "ten" => "10".into(),
        "twelve" => "12".into(),
        "fourteen" => "14".into(),
        "fifteen" => "15".into(),
        "sixteen" => "16".into(),
        "eighteen" => "18".into(),
        other => other.to_uppercase(),
    }
}

fn parse_ratings(raw: &[RawRating]) -> Vec<AgeRating> {
    let mut out = Vec::new();
    for r in raw {
        let Some(system) = r
            .organization
            .as_ref()
            .and_then(|o| o.name.as_deref())
            .and_then(|n| RatingSystem::from_key(&n.replace(['_', ' '], "")))
        else {
            continue;
        };
        let Some(code) = r
            .rating_category
            .as_ref()
            .and_then(|c| c.rating.as_deref())
            .map(rating_code)
        else {
            continue;
        };
        if let Some(rating) = AgeRating::new(system, &code, std::iter::empty::<String>(), None)
            && !out
                .iter()
                .any(|existing: &AgeRating| existing.system == rating.system)
        {
            out.push(rating);
        }
    }
    out
}

fn unique_names(items: impl IntoIterator<Item = Option<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for name in items.into_iter().flatten() {
        let trimmed = name.trim();
        if !trimmed.is_empty() && !out.iter().any(|s: &String| s.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

impl From<RawGame> for GameDbGame {
    fn from(raw: RawGame) -> Self {
        let release_date = raw
            .first_release_date
            .and_then(format_date)
            .or_else(|| {
                raw.release_dates
                    .iter()
                    .filter_map(|r| r.date)
                    .min()
                    .and_then(format_date)
            })
            .or_else(|| raw.year().map(|y| y.to_string()));
        let developers = unique_names(
            raw.involved_companies
                .iter()
                .filter(|c| c.developer)
                .map(|c| c.company.as_ref().and_then(|n| n.name.clone())),
        );
        let publishers = unique_names(
            raw.involved_companies
                .iter()
                .filter(|c| c.publisher)
                .map(|c| c.company.as_ref().and_then(|n| n.name.clone())),
        );
        let series = raw
            .collection
            .and_then(|c| c.name)
            .or_else(|| raw.collections.into_iter().find_map(|c| c.name))
            .or_else(|| raw.franchises.into_iter().find_map(|f| f.name))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let modes = game_mode::normalized(
            raw.game_modes
                .iter()
                .filter_map(|m| m.name.as_deref().and_then(map_igdb_mode))
                .collect(),
        );
        Self {
            id: raw.id,
            name: raw.name.trim().to_owned(),
            summary: raw
                .summary
                .or(raw.storyline)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
            release_date,
            developers,
            publishers,
            genres: unique_names(raw.genres.into_iter().map(|g| g.name)),
            themes: unique_names(raw.themes.into_iter().map(|t| t.name)),
            series,
            game_modes: modes,
            age_ratings: parse_ratings(&raw.age_ratings),
            critic_rating: raw
                .aggregated_rating
                .and_then(|r| CriticScore::new("IGDB", r))
                .map(|s| s.score),
            cover: raw.cover.and_then(|c| c.validated_id()),
            artworks: raw
                .artworks
                .iter()
                .filter_map(RawImage::validated_id)
                .collect(),
            screenshots: raw
                .screenshots
                .iter()
                .filter_map(RawImage::validated_id)
                .collect(),
        }
    }
}

/// Fill missing fields of `info` with LizardByte GameDB's record.
pub fn fill_extra(info: &mut ExtraInfo, game: &GameDbGame) -> bool {
    let mut filled = false;
    let empty = |s: &Option<String>| s.as_deref().is_none_or(|v| v.trim().is_empty());
    if empty(&info.description)
        && empty(&info.short_description)
        && let Some(summary) = &game.summary
    {
        info.description = Some(summary.clone());
        filled = true;
    }
    if empty(&info.release_date)
        && let Some(date) = &game.release_date
    {
        info.release_date = Some(date.clone());
        filled = true;
    }
    if info.developers.is_empty() && !game.developers.is_empty() {
        info.developers = game.developers.clone();
        filled = true;
    }
    if info.publishers.is_empty() && !game.publishers.is_empty() {
        info.publishers = game.publishers.clone();
        filled = true;
    }
    if info.series.is_none()
        && let Some(series) = &game.series
    {
        info.series = Some(series.clone());
        filled = true;
    }
    if info.genres.is_empty() && !game.genres.is_empty() {
        info.genres = game.genres.clone();
        filled = true;
    }
    if info.themes.is_empty() && !game.themes.is_empty() {
        info.themes = game.themes.clone();
        filled = true;
    }
    if info.game_modes.is_empty() && !game.game_modes.is_empty() {
        info.game_modes = game.game_modes.clone();
        filled = true;
    }
    let before_ratings = info.age_ratings.len();
    age_rating::merge(&mut info.age_ratings, &game.age_ratings);
    if info.age_ratings.len() > before_ratings {
        filled = true;
    }
    if let Some(score) = game.critic_rating {
        if info.scores.igdb.is_none() {
            info.scores.igdb = Some(score);
            filled = true;
        }
        if info.score.is_none() {
            info.score = Some(CriticScore {
                source: "IGDB".into(),
                score,
            });
            filled = true;
        }
    }
    if info.screenshots.is_empty() {
        let shots = game.screenshot_urls();
        if !shots.is_empty() {
            info.screenshots = shots;
            filled = true;
        }
    }
    if info.art_cover.is_none()
        && let Some(cover) = game.cover_url(ImageSize::HD)
    {
        info.art_cover = Some(cover);
        filled = true;
    }
    if info.art_background.is_none()
        && let Some(bg) = game.background_url()
    {
        info.art_background = Some(bg);
        filled = true;
    }
    if filled {
        info.note_source(SOURCE_NAME);
    }
    filled
}

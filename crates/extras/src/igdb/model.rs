//! IGDB's game records as Irori keeps them, the queries that ask for them,
//! matching a library title to a search result and filling a store page's
//! gaps with what IGDB knows.

use irori_core::{
    AgeRating, CriticScore, ExtraInfo, GameMode, RatingSystem, age_rating, game_mode,
};
use serde::{Deserialize, Serialize};

use crate::title_match;

/// Where IGDB serves its images.
const IMAGE_BASE: &str = "https://images.igdb.com/igdb/image/upload";

/// The fields every game query asks for: what the game page and the art
/// picker use, nothing more.
pub(crate) const GAME_FIELDS: &str = "name,summary,storyline,first_release_date,platforms,genres.name,\
     themes.name,game_modes.name,collection.name,franchises.name,\
     involved_companies.company.name,involved_companies.developer,\
     involved_companies.publisher,cover.image_id,artworks.image_id,screenshots.image_id,url,\
     age_ratings.organization.name,age_ratings.rating_category.rating,\
     age_ratings.rating_content_descriptions.description,\
     version_parent.age_ratings.organization.name,\
     version_parent.age_ratings.rating_category.rating,aggregated_rating,\
     aggregated_rating_count";

/// Search results asked for at once.
pub(crate) const SEARCH_LIMIT: u32 = 10;

/// Source attribution label written by [`fill_extra`] and shown on the game page.
pub const SOURCE_NAME: &str = "IGDB";

/// One game as IGDB describes it. Images are IGDB's image ids; build their
/// addresses with [`image_url`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IgdbGame {
    pub id: u64,
    pub name: String,
    pub summary: Option<String>,
    /// `YYYY-MM-DD`, in UTC.
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    pub themes: Vec<String>,
    pub series: Option<String>,
    pub game_modes: Vec<GameMode>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub cover: Option<String>,
    pub artworks: Vec<String>,
    pub screenshots: Vec<String>,
    /// The game's page on igdb.com.
    pub url: Option<String>,
    /// The boards' ratings; an edition without its own has its parent
    /// game's.
    pub age_ratings: Vec<AgeRating>,
    /// The critics' rating, 0–100, when critics reviewed the game.
    pub critic_rating: Option<u8>,
    /// Official IGDB platform IDs the game was released on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<u64>,
}

impl IgdbGame {
    pub fn release_year(&self) -> Option<u32> {
        self.release_date.as_deref()?.get(..4)?.parse().ok()
    }

    /// The cover at `size`.
    pub fn cover_url(&self, size: ImageSize) -> Option<String> {
        image_url(self.cover.as_deref()?, size)
    }
}

/// IGDB's image sizes Irori uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSize {
    /// 264 × 374, for lists.
    CoverBig,
    /// 569 × 320, a screenshot thumbnail.
    ScreenshotMed,
    /// 1280 × 720.
    HD,
    /// 1920 × 1080.
    FullHD,
    /// As uploaded.
    Original,
}

impl ImageSize {
    fn name(self) -> &'static str {
        match self {
            ImageSize::CoverBig => "cover_big",
            ImageSize::ScreenshotMed => "screenshot_med",
            ImageSize::HD => "720p",
            ImageSize::FullHD => "1080p",
            ImageSize::Original => "original",
        }
    }
}

/// The address of IGDB image `image_id` at `size`. Ids are letters, digits,
/// `_` and `-`; anything else names no image.
pub fn image_url(image_id: &str, size: ImageSize) -> Option<String> {
    let valid = !image_id.is_empty()
        && image_id.len() <= 64
        && image_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    valid.then(|| format!("{IMAGE_BASE}/t_{}/{image_id}.jpg", size.name()))
}

/// `text` as an Apicalypse string literal's contents: quotes and
/// backslashes escaped, control characters (which would end the clause)
/// dropped.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// The search for games named like `title`.
#[cfg(test)]
pub(crate) fn search_query(title: &str) -> String {
    search_query_for_platforms(title, &[])
}

/// The search for games named like `title`, optionally constrained to IGDB
/// platform IDs (`where platforms = (...);`).
pub(crate) fn search_query_for_platforms(title: &str, platforms: &[u64]) -> String {
    if platforms.is_empty() {
        return format!(
            "search \"{}\"; fields {GAME_FIELDS}; limit {SEARCH_LIMIT};",
            escape(title)
        );
    }
    let mut ids = platforms.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let csv = ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
    format!(
        "search \"{}\"; fields {GAME_FIELDS}; where platforms = ({csv}); limit {SEARCH_LIMIT};",
        escape(title)
    )
}

/// Query for an external Steam game entry (`external_game_source = 1`).
pub(crate) fn steam_external_query(steam_app_id: u32) -> String {
    format!("fields game; where external_game_source = 1 & uid = \"{steam_app_id}\"; limit 1;")
}

/// Extract the IGDB game ID from an `/external_games` response.
pub(crate) fn parse_external_game_id(body: &[u8]) -> serde_json::Result<Option<u64>> {
    #[derive(Deserialize)]
    struct Row {
        game: Option<u64>,
    }
    let rows: Vec<Row> = serde_json::from_slice(body)?;
    Ok(rows.into_iter().filter_map(|r| r.game).find(|&id| id > 0))
}

/// Completion time estimates from IGDB's `/game_time_to_beats` endpoint, in
/// seconds (`hastily`, `normally`, `completely`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeToBeat {
    pub hastily: Option<u64>,
    pub normally: Option<u64>,
    pub completely: Option<u64>,
    pub count: u32,
}

impl TimeToBeat {
    /// Convert IGDB completion times (seconds) into [`crate::wiki::HowLongToBeat`],
    /// preserving minute precision and rounded hours. Returns `None` when all
    /// three durations are absent or zero.
    pub fn to_hltb(self) -> Option<crate::wiki::HowLongToBeat> {
        crate::wiki::hltb::from_seconds(
            [self.hastily, self.normally, self.completely].map(|s| s.map(|v| v as f64)),
        )
    }
}

/// Query for completion time estimates of IGDB game `game_id`.
pub(crate) fn time_to_beat_query(game_id: u64) -> String {
    format!("fields hastily,normally,completely,count; where game_id = {game_id}; limit 1;")
}

/// Parse `/game_time_to_beats` response rows, ignoring entries with no positive
/// completion times.
pub(crate) fn parse_time_to_beat(body: &[u8]) -> serde_json::Result<Option<TimeToBeat>> {
    let rows: Vec<TimeToBeat> = serde_json::from_slice(body)?;
    Ok(rows.into_iter().find(|r| {
        r.hastily.unwrap_or(0) > 0 || r.normally.unwrap_or(0) > 0 || r.completely.unwrap_or(0) > 0
    }))
}

/// The query for game `id`.
pub(crate) fn game_query(id: u64) -> String {
    format!("fields {GAME_FIELDS}; where id = {id}; limit 1;")
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Named {
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Image {
    image_id: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Involved {
    company: Option<Named>,
    developer: bool,
    publisher: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RatingCategory {
    rating: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Description {
    description: String,
}

/// One board's rating as the API sends it: the board and its rating are
/// records of their own.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawRating {
    organization: Option<Named>,
    rating_category: Option<RatingCategory>,
    rating_content_descriptions: Vec<Description>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Parent {
    age_ratings: Vec<RawRating>,
}

/// IGDB's spelling of a rating (`Twelve`, `MA15`, `ALL`) as the boards
/// write it.
fn rating_code(rating: &str) -> String {
    let rating = rating.trim();
    let number = match rating.to_ascii_lowercase().as_str() {
        "three" => "3",
        "six" => "6",
        "seven" => "7",
        "ten" => "10",
        "twelve" => "12",
        "fourteen" => "14",
        "fifteen" => "15",
        "sixteen" => "16",
        "eighteen" => "18",
        _ => rating,
    };
    number.to_string()
}

/// The ratings of `raw` Irori knows the board of.
fn age_ratings(raw: &[RawRating]) -> Vec<AgeRating> {
    let mut out: Vec<AgeRating> = Vec::new();
    for r in raw {
        let Some(system) = r
            .organization
            .as_ref()
            .and_then(|o| RatingSystem::from_key(&o.name.replace(['_', ' '], "")))
        else {
            continue;
        };
        let Some(rating) = r.rating_category.as_ref().map(|c| rating_code(&c.rating)) else {
            continue;
        };
        let descriptors = r
            .rating_content_descriptions
            .iter()
            .map(|d| d.description.clone());
        if let Some(rating) = AgeRating::new(system, &rating, descriptors, None)
            && !out.iter().any(|o| o.system == rating.system)
        {
            out.push(rating);
        }
    }
    out
}

/// A game as the API sends it: expanded fields arrive as objects.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawGame {
    id: u64,
    name: String,
    summary: Option<String>,
    storyline: Option<String>,
    first_release_date: Option<i64>,
    platforms: Vec<u64>,
    genres: Vec<Named>,
    themes: Vec<Named>,
    game_modes: Vec<Named>,
    collection: Option<Named>,
    franchises: Vec<Named>,
    involved_companies: Vec<Involved>,
    cover: Option<Image>,
    artworks: Vec<Image>,
    screenshots: Vec<Image>,
    url: Option<String>,
    age_ratings: Vec<RawRating>,
    version_parent: Option<Parent>,
    aggregated_rating: Option<f64>,
    aggregated_rating_count: u32,
}

fn nonempty(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn date(unix: i64) -> Option<String> {
    let t = time::OffsetDateTime::from_unix_timestamp(unix).ok()?;
    Some(format!(
        "{:04}-{:02}-{:02}",
        t.year(),
        u8::from(t.month()),
        t.day()
    ))
}

fn map_mode(name: &str) -> Option<GameMode> {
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

impl From<RawGame> for IgdbGame {
    fn from(raw: RawGame) -> Self {
        let companies = |pick: fn(&Involved) -> bool| -> Vec<String> {
            let mut names: Vec<String> = raw
                .involved_companies
                .iter()
                .filter(|i| pick(i))
                .filter_map(|i| i.company.as_ref())
                .map(|c| c.name.trim().to_string())
                .filter(|n| !n.is_empty())
                .collect();
            names.dedup();
            names
        };
        let images = |list: &[Image]| -> Vec<String> {
            list.iter()
                .map(|i| i.image_id.clone())
                .filter(|id| image_url(id, ImageSize::Original).is_some())
                .collect()
        };
        Self {
            id: raw.id,
            name: raw.name.trim().to_string(),
            developers: companies(|i| i.developer),
            publishers: companies(|i| i.publisher),
            artworks: images(&raw.artworks),
            screenshots: images(&raw.screenshots),
            cover: raw
                .cover
                .map(|c| c.image_id)
                .filter(|id| image_url(id, ImageSize::Original).is_some()),
            summary: nonempty(raw.summary).or(nonempty(raw.storyline)),
            release_date: raw.first_release_date.and_then(date),
            genres: raw
                .genres
                .into_iter()
                .map(|g| g.name.trim().to_string())
                .filter(|g| !g.is_empty())
                .collect(),
            themes: raw
                .themes
                .into_iter()
                .map(|t| t.name.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect(),
            series: raw
                .collection
                .map(|c| c.name)
                .or_else(|| raw.franchises.into_iter().map(|f| f.name).next())
                .and_then(|s| nonempty(Some(s))),
            game_modes: game_mode::normalized(
                raw.game_modes
                    .iter()
                    .filter_map(|m| map_mode(&m.name))
                    .collect(),
            ),
            url: nonempty(raw.url).filter(|u| u.starts_with("https://")),
            critic_rating: raw
                .aggregated_rating
                .filter(|_| raw.aggregated_rating_count > 0)
                .and_then(|r| CriticScore::new(SOURCE_NAME, r))
                .map(|s| s.score),
            age_ratings: match age_ratings(&raw.age_ratings) {
                own if !own.is_empty() => own,
                _ => raw
                    .version_parent
                    .as_ref()
                    .map(|p| age_ratings(&p.age_ratings))
                    .unwrap_or_default(),
            },
            platforms: raw.platforms,
        }
    }
}

/// The games in an API answer.
pub(crate) fn parse_games(body: &[u8]) -> serde_json::Result<Vec<IgdbGame>> {
    let raw: Vec<RawGame> = serde_json::from_slice(body)?;
    Ok(raw
        .into_iter()
        .filter(|g| g.id != 0)
        .map(IgdbGame::from)
        .collect())
}

/// The search result that is the game titled `title`: exact folded matches
/// win first, then edition/subtitle matches vetted by [`title_match::same_game`]
/// (rejecting sequels, add-ons, and release years more than [`title_match::YEAR_SLACK`]
/// apart).
pub fn best_match<'a>(
    found: &'a [IgdbGame],
    title: &str,
    year: Option<u32>,
) -> Option<&'a IgdbGame> {
    best_match_for_platforms(found, title, year, &[])
}

/// Platform-aware variant of [`best_match`]. When `platforms` is non-empty,
/// only candidates whose `platforms` intersect `platforms` are eligible, and
/// undated multi-candidate ties return `None` rather than guessing.
pub(crate) fn best_match_for_platforms<'a>(
    found: &'a [IgdbGame],
    title: &str,
    year: Option<u32>,
    platforms: &[u64],
) -> Option<&'a IgdbGame> {
    let wanted = title_match::fold_words(title);
    if wanted.is_empty() {
        return None;
    }
    let require_platform = !platforms.is_empty();
    let eligible: Vec<&'a IgdbGame> = found
        .iter()
        .filter(|g| !require_platform || g.platforms.iter().any(|p| platforms.contains(p)))
        .collect();
    let pick = |candidates: Vec<&'a IgdbGame>| -> Option<&'a IgdbGame> {
        let Some(y) = year else {
            return if require_platform {
                candidates
                    .first()
                    .copied()
                    .filter(|_| candidates.len() == 1)
            } else {
                candidates.first().copied()
            };
        };
        candidates
            .iter()
            .find(|g| g.release_year() == Some(y))
            .or_else(|| {
                candidates.iter().find(|g| {
                    g.release_year()
                        .is_some_and(|gy| gy.abs_diff(y) <= title_match::YEAR_SLACK)
                })
            })
            .or_else(|| candidates.iter().find(|g| g.release_year().is_none()))
            .copied()
    };
    let exact: Vec<&IgdbGame> = eligible
        .iter()
        .copied()
        .filter(|g| title_match::fold_words(&g.name) == wanted)
        .collect();
    if !exact.is_empty() {
        return pick(exact);
    }
    let base = title_match::without_edition(&wanted);
    let edition: Vec<&IgdbGame> = eligible
        .iter()
        .copied()
        .filter(|g| {
            let words = title_match::fold_words(&g.name);
            title_match::without_edition(&words) == base
                && match (year, g.release_year()) {
                    (Some(a), Some(b)) => a.abs_diff(b) <= title_match::YEAR_SLACK,
                    _ => true,
                }
        })
        .collect();
    if !edition.is_empty() {
        return pick(edition);
    }
    let confident: Vec<&IgdbGame> = eligible
        .into_iter()
        .filter(|g| title_match::same_game(title, year, &g.name, g.release_year()))
        .collect();
    pick(confident)
}

/// Fill what the store page leaves empty with what IGDB knows: the
/// description, genres, release date and screenshots. The store's own
/// values stay. Returns whether anything was added.
pub fn fill_extra(info: &mut ExtraInfo, game: &IgdbGame) -> bool {
    let mut filled = false;
    let empty = |s: &Option<String>| s.as_deref().is_none_or(|s| s.trim().is_empty());
    if empty(&info.description)
        && empty(&info.short_description)
        && let Some(summary) = &game.summary
    {
        info.description = Some(summary.clone());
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
    if info.series.is_none()
        && let Some(series) = &game.series
    {
        info.series = Some(series.clone());
        filled = true;
    }
    if info.game_modes.is_empty() && !game.game_modes.is_empty() {
        info.game_modes = game.game_modes.clone();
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
    if info.art_cover.is_none()
        && let Some(cover) = game.cover_url(ImageSize::HD)
    {
        info.art_cover = Some(cover);
        filled = true;
    }
    if info.art_background.is_none()
        && let Some(bg) = game
            .artworks
            .first()
            .or_else(|| game.screenshots.first())
            .and_then(|id| image_url(id, ImageSize::FullHD))
    {
        info.art_background = Some(bg);
        filled = true;
    }
    if empty(&info.release_date)
        && let Some(date) = &game.release_date
    {
        info.release_date = Some(date.clone());
        filled = true;
    }
    let before = info.age_ratings.len();
    age_rating::merge(&mut info.age_ratings, &game.age_ratings);
    if info.age_ratings.len() > before {
        filled = true;
    }
    if info.screenshots.is_empty() && !game.screenshots.is_empty() {
        info.screenshots = game
            .screenshots
            .iter()
            .filter_map(|id| image_url(id, ImageSize::FullHD))
            .collect();
        filled = !info.screenshots.is_empty() || filled;
    }
    if filled {
        info.note_source(SOURCE_NAME);
    }
    // A score names its own source, so it doesn't make the page IGDB's.
    if let Some(rating) = game
        .critic_rating
        .and_then(irori_core::ReviewScores::normalize)
    {
        info.scores.igdb = Some(rating);
        if info.score.is_none() {
            info.score = CriticScore::new(SOURCE_NAME, f64::from(rating));
        }
    }
    filled
}

#[cfg(test)]
mod tests;

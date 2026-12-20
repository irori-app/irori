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
pub(crate) const GAME_FIELDS: &str = "name,summary,storyline,first_release_date,genres.name,\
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
pub(crate) fn search_query(title: &str) -> String {
    format!(
        "search \"{}\"; fields {GAME_FIELDS}; limit {SEARCH_LIMIT};",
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
    let wanted = title_match::fold_words(title);
    if wanted.is_empty() {
        return None;
    }
    let pick = |candidates: Vec<&'a IgdbGame>| -> Option<&'a IgdbGame> {
        let Some(y) = year else {
            return candidates.first().copied();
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
    let exact: Vec<&IgdbGame> = found
        .iter()
        .filter(|g| title_match::fold_words(&g.name) == wanted)
        .collect();
    if !exact.is_empty() {
        return pick(exact);
    }
    let base = title_match::without_edition(&wanted);
    let edition: Vec<&IgdbGame> = found
        .iter()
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
    let confident: Vec<&IgdbGame> = found
        .iter()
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
mod tests {
    use super::*;

    const ANSWER: &str = r#"[{
        "id": 1942, "name": "The Witcher 3: Wild Hunt",
        "summary": "  RPG in a world at war.  ",
        "first_release_date": 1431993600,
        "genres": [{"id": 12, "name": "Role-playing (RPG)"}, {"id": 31, "name": "Adventure"}],
        "involved_companies": [
            {"id": 1, "company": {"id": 908, "name": "CD Projekt RED"}, "developer": true, "publisher": false},
            {"id": 2, "company": {"id": 909, "name": "CD Projekt"}, "developer": false, "publisher": true},
            {"id": 3, "company": {"id": 910, "name": "Bandai Namco"}, "developer": false, "publisher": true}
        ],
        "cover": {"id": 89386, "image_id": "coaarl"},
        "artworks": [{"id": 1, "image_id": "ar5x1"}, {"id": 2, "image_id": "../etc"}],
        "screenshots": [{"id": 3, "image_id": "em1y2ugcwy2myuhvb9db"}],
        "url": "https://www.igdb.com/games/the-witcher-3-wild-hunt",
        "rating": 93.2
    }, {"id": 0}]"#;

    #[test]
    fn parses_an_answer() {
        let games = parse_games(ANSWER.as_bytes()).unwrap();
        assert_eq!(games.len(), 1);
        let g = &games[0];
        assert_eq!(g.summary.as_deref(), Some("RPG in a world at war."));
        assert_eq!(g.release_date.as_deref(), Some("2015-05-19"));
        assert_eq!(g.release_year(), Some(2015));
        assert_eq!(g.developers, ["CD Projekt RED"]);
        assert_eq!(g.publishers, ["CD Projekt", "Bandai Namco"]);
        assert_eq!(g.artworks, ["ar5x1"]);
        assert_eq!(
            g.cover_url(ImageSize::CoverBig).as_deref(),
            Some("https://images.igdb.com/igdb/image/upload/t_cover_big/coaarl.jpg")
        );
        let json = serde_json::to_value(g).unwrap();
        assert_eq!(serde_json::from_value::<IgdbGame>(json).unwrap(), *g);
    }

    #[test]
    fn reads_age_ratings_and_an_editions_parents() {
        let answer = r#"[{
            "id": 1, "name": "Hades",
            "age_ratings": [
                {"id": 1, "organization": {"id": 2, "name": "PEGI"},
                 "rating_category": {"id": 9, "rating": "Twelve"},
                 "rating_content_descriptions": [{"id": 3, "description": "Violence"}]},
                {"id": 2, "organization": {"id": 1, "name": "ESRB"},
                 "rating_category": {"id": 4, "rating": "T"}},
                {"id": 3, "organization": {"id": 6, "name": "CLASS_IND"},
                 "rating_category": {"id": 30, "rating": "Fourteen"}},
                {"id": 4, "organization": {"id": 99, "name": "A board from later"},
                 "rating_category": {"id": 99, "rating": "X"}}
            ]
        }, {
            "id": 2, "name": "Hades: Deluxe Edition",
            "version_parent": {"id": 1, "age_ratings": [
                {"organization": {"name": "USK"}, "rating_category": {"rating": "Sixteen"}}
            ]}
        }]"#;
        let games = parse_games(answer.as_bytes()).unwrap();
        let titles: Vec<String> = games[0].age_ratings.iter().map(AgeRating::title).collect();
        assert_eq!(titles, ["PEGI 12", "ESRB T", "ClassInd 14"]);
        assert_eq!(games[0].age_ratings[0].descriptors, ["Violence"]);
        assert_eq!(games[0].age_ratings[0].age, Some(12));
        let edition: Vec<String> = games[1].age_ratings.iter().map(AgeRating::title).collect();
        assert_eq!(edition, ["USK 16"]);

        // They fill a store page that names none and merge missing boards
        // without replacing boards the store already named.
        let mut info = ExtraInfo::default();
        assert!(fill_extra(&mut info, &games[1]));
        assert_eq!(info.age_ratings.len(), 1);
        assert_eq!(info.age_ratings[0].system, RatingSystem::Usk);
        assert!(fill_extra(&mut info, &games[0]));
        let merged: Vec<String> = info.age_ratings.iter().map(AgeRating::title).collect();
        assert_eq!(merged, ["USK 16", "PEGI 12", "ESRB T", "ClassInd 14"]);
        assert!(!fill_extra(&mut info, &games[0]));
    }

    #[test]
    fn reads_records_with_unknown_and_missing_fields() {
        let g: IgdbGame =
            serde_json::from_str(r#"{"id": 5, "name": "X", "aNewerField": [1]}"#).unwrap();
        assert_eq!((g.id, g.name.as_str(), g.cover), (5, "X", None));
        let games =
            parse_games(br#"[{"id": 7, "storyline": "Story", "url": "http://x"}]"#).unwrap();
        assert_eq!(games[0].summary.as_deref(), Some("Story"));
        assert_eq!(games[0].url, None);
    }

    #[test]
    fn image_ids_cannot_name_another_address() {
        assert_eq!(image_url("a/../b", ImageSize::HD), None);
        assert_eq!(image_url("", ImageSize::HD), None);
        assert_eq!(image_url("x?y", ImageSize::HD), None);
        assert!(image_url("sc6m-x_1", ImageSize::HD).is_some());
    }

    #[test]
    fn escapes_search_text() {
        assert_eq!(
            search_query("Say \"Hi\"\\\n; fields *"),
            format!(
                "search \"Say \\\"Hi\\\"\\\\ ; fields *\"; fields {GAME_FIELDS}; limit {SEARCH_LIMIT};"
            )
        );
        assert_eq!(
            game_query(42),
            format!("fields {GAME_FIELDS}; where id = 42; limit 1;")
        );
    }

    #[test]
    fn matches_only_the_same_title() {
        let game = |id, name: &str, date: Option<&str>| IgdbGame {
            id,
            name: name.into(),
            release_date: date.map(str::to_string),
            ..Default::default()
        };
        let found = [
            game(1, "Doom Eternal", None),
            game(2, "DOOM", Some("1993-12-10")),
            game(3, "Doom", Some("2016-05-13")),
        ];
        assert_eq!(best_match(&found, "Doom", Some(2016)).unwrap().id, 3);
        assert_eq!(best_match(&found, "doom", None).unwrap().id, 2);
        assert_eq!(best_match(&found, "Doom 3", None), None);
        assert_eq!(best_match(&found, "™", None), None);
        let sequel = [game(9, "Final Fantasy VII", None)];
        assert_eq!(best_match(&sequel, "Final Fantasy 7", None).unwrap().id, 9);
        // Subtitle and edition matches pass, while sequels, add-ons, and distant years are rejected.
        let witcher = [
            game(
                10,
                "The Witcher 3: Wild Hunt - Soundtrack",
                Some("2015-05-19"),
            ),
            game(11, "The Witcher 3: Wild Hunt", Some("2015-05-19")),
        ];
        assert_eq!(
            best_match(&witcher, "The Witcher 3", Some(2015))
                .unwrap()
                .id,
            11
        );
        assert_eq!(
            best_match(&witcher, "The Witcher 3", Some(2016))
                .unwrap()
                .id,
            11
        );
        assert_eq!(best_match(&witcher, "The Witcher 3", Some(2005)), None);
        assert_eq!(
            best_match(&[game(12, "Portal 2", Some("2011-04-19"))], "Portal", None),
            None
        );
        assert_eq!(
            best_match(
                &[game(13, "Hades: Demo", Some("2020-09-17"))],
                "Hades",
                None
            ),
            None
        );
    }

    #[test]
    fn fills_only_what_the_store_lacks() {
        let igdb = IgdbGame {
            summary: Some("From IGDB".into()),
            genres: vec!["Shooter".into()],
            release_date: Some("2016-05-13".into()),
            screenshots: vec!["sc1".into()],
            ..Default::default()
        };
        let mut store = ExtraInfo {
            description: Some("The store's own".into()),
            genres: vec!["Action".into()],
            ..Default::default()
        };
        assert!(fill_extra(&mut store, &igdb));
        assert_eq!(store.description.as_deref(), Some("The store's own"));
        assert_eq!(store.genres, ["Action"]);
        assert_eq!(store.release_date.as_deref(), Some("2016-05-13"));
        assert_eq!(
            store.screenshots,
            ["https://images.igdb.com/igdb/image/upload/t_1080p/sc1.jpg"]
        );
        assert_eq!(store.details_from.as_deref(), Some(SOURCE_NAME));

        let mut full = store.clone();
        full.details_from = None;
        assert!(!fill_extra(&mut full, &igdb));
        assert_eq!(full.details_from, None);

        let mut empty = ExtraInfo::default();
        assert!(fill_extra(&mut empty, &igdb));
        assert_eq!(empty.description.as_deref(), Some("From IGDB"));
    }

    #[test]
    fn fill_extra_records_igdb_score_even_when_store_score_exists() {
        let igdb = IgdbGame {
            critic_rating: Some(88),
            ..Default::default()
        };
        let mut store = ExtraInfo {
            score: CriticScore::new("Metacritic", 92.0),
            ..Default::default()
        };
        fill_extra(&mut store, &igdb);
        // Existing Metacritic score stays intact while IGDB score is also recorded.
        assert_eq!(
            store.score,
            Some(CriticScore {
                source: "Metacritic".into(),
                score: 92,
            })
        );
        assert_eq!(store.scores.igdb, Some(88));
        assert_eq!(store.scores.metacritic, None);
    }
}

//! The account's games: owned games (`IPlayerService/GetOwnedGames`), the
//! Steam Family library shared with it (`IFamilyGroupsService`), and store
//! details of one app (`store.steampowered.com/api/appdetails`).
//!
//! Steam writes 64-bit ids as strings and is loose about some numbers, so
//! those fields accept either form.

use anyhow::{Context as _, Result};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::api::Client;

/// A game the account owns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct OwnedGame {
    pub appid: u32,
    #[serde(default)]
    pub name: String,
    /// Minutes played in total.
    #[serde(default)]
    pub playtime_forever: u64,
    /// Minutes played in the last two weeks.
    #[serde(default)]
    pub playtime_2weeks: u64,
    #[serde(default)]
    pub playtime_windows_forever: u64,
    #[serde(default)]
    pub playtime_mac_forever: u64,
    #[serde(default)]
    pub playtime_linux_forever: u64,
    #[serde(default)]
    pub playtime_deck_forever: u64,
    /// Unix time of the last session, 0 if never played.
    #[serde(default)]
    pub rtime_last_played: u64,
    /// Hash naming the icon on Steam's CDN.
    #[serde(default)]
    pub img_icon_url: String,
    /// Capsule art file name on Steam's CDN.
    #[serde(default)]
    pub capsule_filename: String,
    #[serde(default)]
    pub has_dlc: bool,
    #[serde(default)]
    pub has_workshop: bool,
}

/// A game another member of the account's Steam Family shares with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SharedApp {
    pub appid: u32,
    pub name: String,
    /// Steam ids of the members who own it.
    #[serde(deserialize_with = "strings")]
    pub owner_steamids: Vec<String>,
    pub capsule_filename: String,
    pub img_icon_hash: String,
    /// Why Steam won't share it (0 when it does).
    pub exclude_reason: i32,
    pub rt_time_acquired: u64,
    pub rt_last_played: u64,
    /// Minutes played.
    pub rt_playtime: u64,
    /// `EProtoAppType` (1 is a game).
    pub app_type: i32,
}

/// What the store page says about an app.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AppDetails {
    pub name: String,
    pub short_description: String,
    /// HTML.
    pub about_the_game: String,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub platforms: Platforms,
    pub release_date: ReleaseDate,
    pub genres: Vec<Genre>,
    /// Store features ("Single-player", "Online Co-op", "Steam Cloud").
    pub categories: Vec<Category>,
    pub header_image: String,
    #[serde(deserialize_with = "lenient_u64")]
    pub required_age: u64,
    /// `full` or `partial`, when the game supports controllers.
    pub controller_support: Option<String>,
    pub metacritic: Option<Metacritic>,
    pub screenshots: Vec<Screenshot>,
    /// Trailers; entries that aren't objects are left out.
    #[serde(deserialize_with = "movies")]
    pub movies: Vec<Movie>,
    /// Background art without the store's tint.
    pub background_raw: String,
    /// HTML, with the languages that have full audio marked.
    pub supported_languages: String,
    #[serde(deserialize_with = "requirements")]
    pub pc_requirements: Requirements,
    #[serde(deserialize_with = "requirements")]
    pub mac_requirements: Requirements,
    #[serde(deserialize_with = "requirements")]
    pub linux_requirements: Requirements,
    /// Age ratings by board, as the store names them (`esrb`, `pegi`,
    /// `usk`, `cero`, `dejus`, `oflc`, `kgrb`, `csrr`, `steam_germany`…).
    #[serde(deserialize_with = "ratings")]
    pub ratings: Vec<(String, StoreRating)>,
}

/// One board's rating on the store page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct StoreRating {
    /// The board's code in lower case (`m`, `e10`, `16`, `ma15`).
    #[serde(deserialize_with = "lenient_string")]
    pub rating: String,
    /// One descriptor per line.
    #[serde(deserialize_with = "lenient_string")]
    pub descriptors: String,
    #[serde(deserialize_with = "lenient_u64")]
    pub required_age: u64,
}

impl AppDetails {
    /// The long description (HTML) when there is one, else the short one.
    pub fn description(&self) -> &str {
        if self.about_the_game.trim().is_empty() {
            &self.short_description
        } else {
            &self.about_the_game
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Screenshot {
    pub path_thumbnail: String,
    pub path_full: String,
}

/// A trailer on the store page. Older pages name MP4 and WebM files by
/// height (`480`, `max`); newer ones name adaptive streams instead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Movie {
    #[serde(deserialize_with = "lenient_string")]
    pub id: String,
    pub name: String,
    /// A still of the trailer.
    pub thumbnail: String,
    #[serde(deserialize_with = "renditions")]
    pub mp4: Vec<(String, String)>,
    #[serde(deserialize_with = "renditions")]
    pub webm: Vec<(String, String)>,
    /// An HLS playlist of H.264 renditions.
    pub hls_h264: String,
    /// A DASH manifest of H.264 renditions.
    pub dash_h264: String,
    /// The store's pick among several.
    pub highlight: bool,
}

impl Movie {
    /// The address that plays the trailer most cheaply at a small size:
    /// the 480p MP4 or WebM, else a stream (which starts small), else the
    /// largest file. Always `https`: the store still writes some CDN
    /// addresses as `http`, which its CDN also serves securely.
    pub fn stream_url(&self) -> Option<String> {
        let file = |list: &[(String, String)], size: &str| {
            list.iter().find(|(k, _)| k == size).map(|(_, v)| v.clone())
        };
        [
            file(&self.mp4, "480"),
            file(&self.webm, "480"),
            Some(self.hls_h264.clone()),
            Some(self.dash_h264.clone()),
            file(&self.mp4, "max"),
            file(&self.webm, "max"),
        ]
        .into_iter()
        .flatten()
        .map(|u| secure(u.trim()))
        .find(|u| u.starts_with("https://"))
    }

    /// The still's address, `https` only.
    pub fn thumbnail_url(&self) -> Option<String> {
        Some(secure(self.thumbnail.trim())).filter(|u| u.starts_with("https://"))
    }
}

/// `http://` turned into `https://`; anything else as it is.
fn secure(url: &str) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    }
}

/// Files by size: an object of texts; anything else is none.
fn renditions<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(String, String)>, D::Error> {
    let Value::Object(sizes) = Value::deserialize(d)? else {
        return Ok(Vec::new());
    };
    Ok(sizes
        .into_iter()
        .filter_map(|(k, v)| Some((k, v.as_str()?.to_string())))
        .collect())
}

fn movies<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Movie>, D::Error> {
    let Value::Array(items) = Value::deserialize(d)? else {
        return Ok(Vec::new());
    };
    Ok(items
        .into_iter()
        .filter(Value::is_object)
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

/// System requirements for one operating system, as HTML.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Requirements {
    pub minimum: Option<String>,
    pub recommended: Option<String>,
}

/// Operating systems an app runs on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Platforms {
    pub windows: bool,
    pub mac: bool,
    pub linux: bool,
}

impl Platforms {
    /// Whether at least one operating system is marked supported.
    pub fn any(self) -> bool {
        self.windows || self.mac || self.linux
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ReleaseDate {
    pub coming_soon: bool,
    /// As the store shows it, in the requested language ("21 Aug, 2012").
    pub date: String,
}

impl ReleaseDate {
    /// The year in the date: its four-digit number from 1950 on ("21 Aug,
    /// 2012", "2012年8月21日"); `None` for "Coming soon" and the like.
    pub fn year(&self) -> Option<u32> {
        self.date
            .split(|c: char| !c.is_ascii_digit())
            .filter(|w| w.len() == 4)
            .filter_map(|w| w.parse().ok())
            .find(|y| (1950..=2200).contains(y))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Genre {
    pub description: String,
}

/// One store feature: Steam's id (2 is "Single-player", 38 "Online
/// Co-op"…) and its name in the page's language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Category {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Metacritic {
    pub score: u32,
}

/// The `{"response": …}` wrapper of Web API answers.
#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    response: Option<T>,
}

impl Client {
    /// The account's games, with playtime. A session or key that may not see
    /// the games gets an empty list (Steam answers `{"response": {}}`).
    pub async fn owned_games(
        &self,
        auth: crate::auth::SteamAuth<'_>,
        steamid: u64,
    ) -> Result<Vec<OwnedGame>> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Owned {
            games: Vec<OwnedGame>,
        }
        let url = format!("{}/IPlayerService/GetOwnedGames/v1/", self.endpoints().api);
        let query = [
            auth.query_param(),
            ("steamid", steamid.to_string()),
            ("include_appinfo", "1".into()),
            ("include_played_free_games", "1".into()),
            ("include_extended_appinfo", "1".into()),
            ("skip_unvetted_apps", "0".into()),
            ("format", "json".into()),
        ];
        let answer: Envelope<Owned> = self
            .get_json(url, &query, "the list of owned games")
            .await?;
        Ok(answer.response.unwrap_or_default().games)
    }

    /// The Steam Family the account belongs to, if any.
    pub async fn family_group(&self, access_token: &str, steamid: u64) -> Result<Option<u64>> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Group {
            #[serde(deserialize_with = "lenient_u64")]
            family_groupid: u64,
            is_not_member_of_any_group: bool,
        }
        let url = format!(
            "{}/IFamilyGroupsService/GetFamilyGroupForUser/v1/",
            self.endpoints().api
        );
        let query = [
            ("access_token", access_token.to_string()),
            ("steamid", steamid.to_string()),
        ];
        let answer: Envelope<Group> = self.get_json(url, &query, "the Steam Family").await?;
        let group = answer.response.unwrap_or_default();
        Ok(
            (!group.is_not_member_of_any_group && group.family_groupid != 0)
                .then_some(group.family_groupid),
        )
    }

    /// Games other members of the Steam Family share with the account (its
    /// own games, free games and non-games left out).
    pub async fn family_shared_apps(
        &self,
        access_token: &str,
        family_groupid: u64,
        steamid: u64,
    ) -> Result<Vec<SharedApp>> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Shared {
            apps: Vec<SharedApp>,
        }
        let url = format!(
            "{}/IFamilyGroupsService/GetSharedLibraryApps/v1/",
            self.endpoints().api
        );
        let query = [
            ("access_token", access_token.to_string()),
            ("family_groupid", family_groupid.to_string()),
            ("steamid", steamid.to_string()),
            ("include_own", "false".into()),
            ("include_excluded", "false".into()),
            ("include_free", "false".into()),
            ("include_non_games", "false".into()),
        ];
        let answer: Envelope<Shared> = self
            .get_json(url, &query, "the Steam Family library")
            .await?;
        Ok(answer.response.unwrap_or_default().apps)
    }

    /// Store details of an app in `language` (Steam's language names:
    /// `english`, `german`, `schinese`…). `None` when the store has no page
    /// for it in this region.
    pub async fn app_details(&self, appid: u32, language: &str) -> Result<Option<AppDetails>> {
        let url = format!("{}/api/appdetails", self.endpoints().store);
        let query = [("appids", appid.to_string()), ("l", language.to_string())];
        let answer: Value = self
            .get_json(url, &query, "the game's store details")
            .await?;
        let Some(entry) = answer.get(appid.to_string()) else {
            return Ok(None);
        };
        if entry.get("success").and_then(Value::as_bool) != Some(true) {
            return Ok(None);
        }
        match entry.get("data") {
            Some(data) if data.is_object() => serde_json::from_value(data.clone())
                .map(Some)
                .context("Steam sent unexpected store details for the game"),
            _ => Ok(None),
        }
    }
}

/// A number written as a number or a string; anything else is 0.
pub(crate) fn lenient_u64<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => n.as_u64().unwrap_or_default(),
        Value::String(s) => s.trim().parse().unwrap_or_default(),
        _ => 0,
    })
}

/// A text, or a number written as one; anything else is empty.
fn lenient_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s,
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

/// Ratings: an object of boards (`null` or missing when the page has none),
/// sorted by board; entries that aren't objects are left out.
fn ratings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(String, StoreRating)>, D::Error> {
    let Value::Object(boards) = Value::deserialize(d)? else {
        return Ok(Vec::new());
    };
    let mut out: Vec<(String, StoreRating)> = boards
        .into_iter()
        .filter(|(_, v)| v.is_object())
        .filter_map(|(k, v)| Some((k, serde_json::from_value(v).ok()?)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Requirements: an object, or `[]` when the store lists none.
fn requirements<'de, D: Deserializer<'de>>(d: D) -> Result<Requirements, D::Error> {
    Ok(match Value::deserialize(d)? {
        v @ Value::Object(_) => serde_json::from_value(v).unwrap_or_default(),
        _ => Requirements::default(),
    })
}

/// A list of ids written as strings or numbers.
fn strings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Endpoints;
    use crate::error::SteamError;
    use irori_depot::test_server::{Resp, TestServer};
    use serde_json::json;

    const STEAMID: u64 = 76561197960265729;

    #[test]
    fn release_years_in_any_language() {
        let year = |date: &str| {
            ReleaseDate {
                coming_soon: false,
                date: date.into(),
            }
            .year()
        };
        assert_eq!(year("21 Aug, 2012"), Some(2012));
        assert_eq!(year("2012年8月21日"), Some(2012));
        assert_eq!(year("Coming soon"), None);
        assert_eq!(year("Q4 0000"), None);
    }

    fn client(server: &TestServer) -> Client {
        Client::with_endpoints(Endpoints {
            api: server.base(),
            store: server.base(),
            login: server.base(),
            assets: server.base(),
        })
        .unwrap()
    }

    #[tokio::test]
    async fn reads_owned_games() {
        use crate::auth::SteamAuth;

        let server = TestServer::start(|req| {
            if !req.path.starts_with("/IPlayerService/GetOwnedGames/v1/?") {
                return Resp::status(404);
            }
            if req.path.contains("access_token=hidden") {
                return Resp::json(json!({"response": {}}));
            }
            if req.path.contains("access_token=revoked") || req.path.contains("key=badkey") {
                return Resp::status(401);
            }
            Resp::json(json!({"response": {
                "game_count": 2,
                "games": [
                    {
                        "appid": 220,
                        "name": "Half-Life 2",
                        "playtime_forever": 612,
                        "playtime_2weeks": 30,
                        "img_icon_url": "fcfb366051782b8ebf2aa297f3b746395858cb62",
                        "has_community_visible_stats": true,
                        "playtime_windows_forever": 600,
                        "playtime_mac_forever": 0,
                        "playtime_linux_forever": 12,
                        "playtime_deck_forever": 5,
                        "rtime_last_played": 1_700_000_000u64,
                        "capsule_filename": "library_600x900.jpg",
                        "has_workshop": false,
                        "has_market": false,
                        "has_dlc": true,
                        "content_descriptorids": [2, 5]
                    },
                    {"appid": 10}
                ]
            }}))
        });
        let api = client(&server);
        let games = api
            .owned_games(SteamAuth::WebSession("token"), STEAMID)
            .await
            .unwrap();
        assert_eq!(games.len(), 2);
        let hl2 = &games[0];
        assert_eq!((hl2.appid, hl2.name.as_str()), (220, "Half-Life 2"));
        assert_eq!((hl2.playtime_forever, hl2.playtime_2weeks), (612, 30));
        assert_eq!(hl2.playtime_linux_forever, 12);
        assert_eq!(hl2.playtime_deck_forever, 5);
        assert_eq!(hl2.rtime_last_played, 1_700_000_000);
        assert_eq!(hl2.capsule_filename, "library_600x900.jpg");
        assert!(hl2.has_dlc && !hl2.has_workshop);
        assert_eq!(
            games[1],
            OwnedGame {
                appid: 10,
                ..Default::default()
            }
        );
        let path = &server.requests()[0].path;
        for part in [
            "access_token=token",
            &format!("steamid={STEAMID}"),
            "include_appinfo=1",
            "include_played_free_games=1",
            "include_extended_appinfo=1",
            "skip_unvetted_apps=0",
            "format=json",
        ] {
            assert!(path.contains(part), "{path} lacks {part}");
        }

        let key_games = api
            .owned_games(SteamAuth::ApiKey("myapikey"), STEAMID)
            .await
            .unwrap();
        assert_eq!(key_games.len(), 2);
        assert!(server.requests()[1].path.contains("key=myapikey"));

        assert!(
            api.owned_games(SteamAuth::WebSession("hidden"), STEAMID)
                .await
                .unwrap()
                .is_empty()
        );
        let e = api
            .owned_games(SteamAuth::WebSession("revoked"), STEAMID)
            .await
            .unwrap_err();
        assert_eq!(e.downcast_ref(), Some(&SteamError::SessionRejected));
        assert!(!format!("{e:#}").contains("revoked"), "{e:#}");

        let key_err = api
            .owned_games(SteamAuth::ApiKey("badkey"), STEAMID)
            .await
            .unwrap_err();
        assert_eq!(key_err.downcast_ref(), Some(&SteamError::SessionRejected));
        assert!(!format!("{key_err:#}").contains("badkey"), "{key_err:#}");
    }

    #[tokio::test]
    async fn reads_the_family_library() {
        let server = TestServer::start(|req| {
            let path = req.path.as_str();
            if path.starts_with("/IFamilyGroupsService/GetFamilyGroupForUser/v1/?") {
                if path.contains("steamid=1&") || path.ends_with("steamid=1") {
                    Resp::json(json!({"response": {"is_not_member_of_any_group": true}}))
                } else {
                    Resp::json(json!({"response": {
                        "family_groupid": "4242",
                        "is_not_member_of_any_group": false,
                        "role": 1
                    }}))
                }
            } else if path.starts_with("/IFamilyGroupsService/GetSharedLibraryApps/v1/?") {
                Resp::json(json!({"response": {
                    "apps": [
                        {
                            "appid": 570,
                            "owner_steamids": ["76561197960265731", 76561197960265732u64],
                            "name": "Portal",
                            "capsule_filename": "capsule.jpg",
                            "img_icon_hash": "abc",
                            "exclude_reason": 0,
                            "rt_time_acquired": 1_600_000_000u64,
                            "rt_last_played": 1_650_000_000u64,
                            "rt_playtime": 90,
                            "app_type": 1,
                            "content_descriptors": []
                        },
                        {"appid": 400}
                    ],
                    "owner_steamid": "76561197960265729"
                }}))
            } else {
                Resp::status(404)
            }
        });
        let api = client(&server);
        assert_eq!(api.family_group("t", STEAMID).await.unwrap(), Some(4242));
        assert_eq!(api.family_group("t", 1).await.unwrap(), None);
        let apps = api.family_shared_apps("t", 4242, STEAMID).await.unwrap();
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Portal");
        assert_eq!(
            apps[0].owner_steamids,
            ["76561197960265731", "76561197960265732"]
        );
        assert_eq!(apps[0].rt_playtime, 90);
        assert_eq!(apps[0].app_type, 1);
        assert_eq!(apps[1].appid, 400);
        let shared = server
            .requests()
            .into_iter()
            .find(|r| r.path.contains("GetSharedLibraryApps"))
            .unwrap();
        for part in [
            "family_groupid=4242",
            "include_own=false",
            "include_excluded=false",
            "include_free=false",
            "include_non_games=false",
        ] {
            assert!(shared.path.contains(part), "{} lacks {part}", shared.path);
        }
    }

    #[tokio::test]
    async fn reads_app_details() {
        let server = TestServer::start(|req| {
            let path = req.path.as_str();
            if path == "/api/appdetails?appids=220&l=english" {
                Resp::json(json!({"220": {"success": true, "data": {
                    "type": "game",
                    "name": "Half-Life 2",
                    "steam_appid": 220,
                    "required_age": "16",
                    "short_description": "The sequel.",
                    "about_the_game": "<p>Long text</p>",
                    "header_image": "https://cdn.example/header.jpg",
                    "developers": ["Valve"],
                    "publishers": ["Valve"],
                    "platforms": {"windows": true, "mac": false, "linux": true},
                    "metacritic": {"score": 96, "url": "https://example"},
                    "controller_support": "full",
                    "genres": [{"id": "1", "description": "Action"}],
                    "release_date": {"coming_soon": false, "date": "16 Nov, 2004"},
                    "screenshots": [
                        {"id": 0, "path_thumbnail": "https://cdn.example/s0.116x65.jpg",
                         "path_full": "https://cdn.example/s0.1920x1080.jpg"}
                    ],
                    "movies": [
                        {"id": 256, "name": "Trailer", "highlight": true,
                         "thumbnail": "http://cdn.example/movie.jpg",
                         "webm": {"480": "http://cdn.example/movie480.webm"},
                         "mp4": {"480": "http://cdn.example/movie480.mp4",
                                 "max": "http://cdn.example/movie_max.mp4"}},
                        {"id": "257", "name": "Gameplay",
                         "hls_h264": "https://video.example/hls_264_master.m3u8",
                         "dash_h264": "https://video.example/dash_h264.mpd"},
                        {"id": 258, "name": "Nothing to play", "mp4": []},
                        "not a movie"
                    ],
                    "background_raw": "https://cdn.example/page_bg_raw.jpg",
                    "supported_languages": "English<strong>*</strong>, German",
                    "pc_requirements": {"minimum": "<ul>1.2 GHz</ul>", "recommended": "<ul>2 GHz</ul>"},
                    "mac_requirements": [],
                    "linux_requirements": {"minimum": "<ul>Ubuntu</ul>"},
                    "categories": [{"id": 2, "description": "Single-player"},
                                   {"id": "38", "description": "Online Co-op"}],
                    "ratings": {
                        "esrb": {"rating": "m", "descriptors": "Blood and Gore\r\nIntense Violence",
                                 "use_age_gate": "true", "required_age": "17"},
                        "pegi": {"rating": "16", "descriptors": "Violence"},
                        "usk": {"rating": 16},
                        "broken": "x"
                    }
                }}}))
            } else if path == "/api/appdetails?appids=4&l=english" {
                Resp::json(json!({"4": {"success": true, "data": {
                    "name": "Short",
                    "short_description": "Only short.",
                    "about_the_game": ""
                }}}))
            } else if path == "/api/appdetails?appids=1&l=english" {
                Resp::json(json!({"1": {"success": false}}))
            } else if path == "/api/appdetails?appids=2&l=english" {
                Resp::json(json!(null))
            } else if path == "/api/appdetails?appids=3&l=english" {
                Resp::status(429)
            } else {
                Resp::status(404)
            }
        });
        let api = client(&server);
        let d = api.app_details(220, "english").await.unwrap().unwrap();
        assert_eq!(d.name, "Half-Life 2");
        assert_eq!(d.required_age, 16);
        let boards: Vec<&str> = d.ratings.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(boards, ["esrb", "pegi", "usk"]);
        assert_eq!(d.ratings[0].1.rating, "m");
        assert_eq!(d.ratings[0].1.required_age, 17);
        assert_eq!(d.ratings[2].1.rating, "16");
        let categories: Vec<u64> = d.categories.iter().map(|c| c.id).collect();
        assert_eq!(categories, [2, 38]);
        assert_eq!(d.developers, ["Valve"]);
        assert_eq!(
            d.platforms,
            Platforms {
                windows: true,
                mac: false,
                linux: true
            }
        );
        assert_eq!(d.genres[0].description, "Action");
        assert_eq!(d.release_date.date, "16 Nov, 2004");
        assert_eq!(d.controller_support.as_deref(), Some("full"));
        assert_eq!(d.metacritic.as_ref().map(|m| m.score), Some(96));
        assert!(d.description().contains("Long text"));
        assert_eq!(
            d.screenshots[0].path_full,
            "https://cdn.example/s0.1920x1080.jpg"
        );
        assert_eq!(d.background_raw, "https://cdn.example/page_bg_raw.jpg");
        // The small file first, made secure; else the stream.
        assert_eq!(d.movies.len(), 3);
        assert_eq!(
            d.movies[0].stream_url().as_deref(),
            Some("https://cdn.example/movie480.mp4")
        );
        assert_eq!(
            d.movies[0].thumbnail_url().as_deref(),
            Some("https://cdn.example/movie.jpg")
        );
        assert!(d.movies[0].highlight);
        assert_eq!(d.movies[1].id, "257");
        assert_eq!(
            d.movies[1].stream_url().as_deref(),
            Some("https://video.example/hls_264_master.m3u8")
        );
        assert_eq!(d.movies[2].stream_url(), None);
        assert!(d.supported_languages.starts_with("English"));
        assert_eq!(
            d.pc_requirements.recommended.as_deref(),
            Some("<ul>2 GHz</ul>")
        );
        assert_eq!(d.mac_requirements, Requirements::default());
        assert_eq!(
            d.linux_requirements.minimum.as_deref(),
            Some("<ul>Ubuntu</ul>")
        );
        assert_eq!(d.linux_requirements.recommended, None);
        let short = api.app_details(4, "english").await.unwrap().unwrap();
        assert_eq!(short.description(), "Only short.");
        assert_eq!(api.app_details(1, "english").await.unwrap(), None);
        assert_eq!(api.app_details(2, "english").await.unwrap(), None);
        let e = api.app_details(3, "english").await.unwrap_err();
        assert_eq!(e.downcast_ref(), Some(&SteamError::RateLimited));
    }
}

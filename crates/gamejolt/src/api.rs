//! Game Jolt site-api HTTP client (`https://gamejolt.com/site-api`),
//! authenticated with the user's `frontend` session cookie.

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use futures::stream::{self, StreamExt as _};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::model::{
    ClientSyncRequest, ClientSyncResponse, CollectionKind, Game, GameHeader, GameOverview,
    GameToken, LibraryCollections, TrophiesResponse, User, lenient_vec,
};

/// Game Jolt's site-api base URL.
pub const API_BASE: &str = "https://gamejolt.com/site-api";

/// Maximum JSON response body read from Game Jolt (8 MiB).
const MAX_API_BYTES: usize = 8 * 1024 * 1024;

/// Maximum library collection pages fetched per collection (~3,600 games).
const MAX_PAGES: usize = 100;

/// Concurrent page fetches for large collections (e.g. `followed`).
const PAGE_CONCURRENCY: usize = 4;

/// Game Jolt refused a request or the session cookie expired.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Game Jolt answered {status}: {message}")]
pub struct ApiError {
    pub status: u16,
    pub message: String,
    pub unauthorized: bool,
    pub rate_limited: bool,
}

#[derive(Debug, serde::Deserialize)]
struct Envelope<T> {
    payload: Option<T>,
    user: Option<User>,
}

/// An authenticated Game Jolt site-api client. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    frontend_cookie: String,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl Client {
    pub fn new(frontend_cookie: &str) -> Result<Self> {
        Self::with_base(API_BASE, frontend_cookie)
    }

    /// A client pointed at another base URL (for tests).
    pub fn with_base(base: &str, frontend_cookie: &str) -> Result<Self> {
        let cookie = frontend_cookie.trim();
        if cookie.is_empty() || cookie.bytes().any(|b| b <= 0x20 || b == b';') {
            bail!("Invalid Game Jolt session cookie");
        }
        static SHARED: std::sync::OnceLock<std::result::Result<reqwest::Client, String>> =
            std::sync::OnceLock::new();
        let http = SHARED
            .get_or_init(|| {
                reqwest::Client::builder()
                    .user_agent(concat!("Irori/", env!("CARGO_PKG_VERSION")))
                    .connect_timeout(Duration::from_secs(10))
                    .timeout(Duration::from_secs(30))
                    .build()
                    .map_err(|e| e.to_string())
            })
            .clone()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            frontend_cookie: cookie.to_string(),
        })
    }

    fn cookie_header(&self) -> String {
        format!("frontend={}", self.frontend_cookie)
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{}{path}", self.base))
            .header(reqwest::header::COOKIE, self.cookie_header())
            .header(reqwest::header::ACCEPT, "application/json")
    }

    fn post_json<B: Serialize + ?Sized>(&self, path: &str, body: &B) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}{path}", self.base))
            .header(reqwest::header::COOKIE, self.cookie_header())
            .header(reqwest::header::ACCEPT, "application/json")
            .json(body)
    }

    async fn read_bytes(&self, mut resp: reqwest::Response) -> Result<(u16, Vec<u8>)> {
        let status = resp.status().as_u16();
        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Game Jolt's answer was cut off")?
        {
            if buf.len().saturating_add(chunk.len()) > MAX_API_BYTES {
                bail!("Game Jolt sent a response larger than {MAX_API_BYTES} bytes");
            }
            buf.extend_from_slice(&chunk);
        }
        Ok((status, buf))
    }

    fn check_status(status: u16, bytes: &[u8]) -> Result<()> {
        if (200..300).contains(&status) {
            return Ok(());
        }
        let value: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
        let message = value
            .get("payload")
            .and_then(|p| p.get("message").or_else(|| p.get("reason")))
            .and_then(Value::as_str)
            .or_else(|| value.get("message").and_then(Value::as_str))
            .unwrap_or("request failed")
            .to_string();
        Err(ApiError {
            status,
            message,
            unauthorized: matches!(status, 401 | 403),
            rate_limited: status == 429,
        }
        .into())
    }

    async fn get_envelope<T: DeserializeOwned>(
        &self,
        path: &str,
        require_auth: bool,
    ) -> Result<(T, Option<User>)> {
        let resp = self
            .get(path)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Could not reach Game Jolt")?;
        let (status, bytes) = self.read_bytes(resp).await?;
        Self::check_status(status, &bytes)?;
        let env: Envelope<T> = serde_json::from_slice(&bytes)
            .with_context(|| format!("unexpected answer from Game Jolt for {path}"))?;
        if require_auth && env.user.is_none() {
            return Err(ApiError {
                status: 401,
                message: "Game Jolt session expired".into(),
                unauthorized: true,
                rate_limited: false,
            }
            .into());
        }
        let payload = env
            .payload
            .with_context(|| format!("Game Jolt returned no payload for {path}"))?;
        Ok((payload, env.user))
    }

    async fn post_envelope<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
        require_auth: bool,
    ) -> Result<(T, Option<User>)> {
        let resp = self
            .post_json(path, body)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Could not reach Game Jolt")?;
        let (status, bytes) = self.read_bytes(resp).await?;
        Self::check_status(status, &bytes)?;
        let env: Envelope<T> = serde_json::from_slice(&bytes)
            .with_context(|| format!("unexpected answer from Game Jolt for {path}"))?;
        if require_auth && env.user.is_none() {
            return Err(ApiError {
                status: 401,
                message: "Game Jolt session expired".into(),
                unauthorized: true,
                rate_limited: false,
            }
            .into());
        }
        let payload = env
            .payload
            .with_context(|| format!("Game Jolt returned no payload for {path}"))?;
        Ok((payload, env.user))
    }

    /// Verify the saved `frontend` session cookie and return the signed-in user.
    pub async fn touch(&self) -> Result<User> {
        let (_, user) = self.get_envelope::<Value>("/web/touch", true).await?;
        user.filter(|u| u.id > 0 && !u.username.trim().is_empty())
            .ok_or_else(|| {
                ApiError {
                    status: 401,
                    message: "Game Jolt session expired".into(),
                    unauthorized: true,
                    rate_limited: false,
                }
                .into()
            })
    }

    /// Fetch the user's library collections (`owned`, `followed`, `developer`,
    /// and playlists).
    pub async fn library_collections(&self) -> Result<LibraryCollections> {
        #[derive(serde::Deserialize)]
        struct CollectionsField(
            #[serde(deserialize_with = "lenient_vec")] Vec<crate::model::GameCollection>,
        );
        struct Payload(LibraryCollections);
        impl<'de> serde::Deserialize<'de> for Payload {
            fn deserialize<D: serde::Deserializer<'de>>(
                de: D,
            ) -> std::result::Result<Self, D::Error> {
                struct V;
                impl<'de> serde::de::Visitor<'de> for V {
                    type Value = LibraryCollections;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a Game Jolt library object or empty array")
                    }
                    fn visit_seq<A: serde::de::SeqAccess<'de>>(
                        self,
                        mut seq: A,
                    ) -> std::result::Result<Self::Value, A::Error> {
                        while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                        Ok(LibraryCollections::default())
                    }
                    fn visit_map<A: serde::de::MapAccess<'de>>(
                        self,
                        mut map: A,
                    ) -> std::result::Result<Self::Value, A::Error> {
                        let mut out = LibraryCollections::default();
                        while let Some(k) = map.next_key::<String>()? {
                            match k.as_str() {
                                "ownedCollection" => out.owned = map.next_value()?,
                                "followedCollection" => out.followed = map.next_value()?,
                                "developerCollection" => out.developer = map.next_value()?,
                                "collections" => {
                                    out.collections = map.next_value::<CollectionsField>()?.0
                                }
                                _ => {
                                    map.next_value::<serde::de::IgnoredAny>()?;
                                }
                            }
                        }
                        Ok(out)
                    }
                }
                de.deserialize_any(V).map(Payload)
            }
        }
        let (payload, _) = self.get_envelope::<Payload>("/web/library", true).await?;
        Ok(payload.0)
    }

    /// Fetch every page of one collection (`owned`, `followed`, `developer`,
    /// or `playlist`) using bounded concurrency after page 1.
    pub async fn collection_games(&self, kind: CollectionKind, raw_id: &str) -> Result<Vec<Game>> {
        #[derive(serde::Deserialize, Default)]
        #[serde(default)]
        struct Page {
            #[serde(deserialize_with = "lenient_vec")]
            games: Vec<Game>,
            #[serde(rename = "gamesCount")]
            games_count: Option<u64>,
            #[serde(rename = "perPage")]
            per_page: Option<u64>,
        }

        let clean = raw_id.trim().trim_start_matches('@');
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        let id_segment = if kind.is_user_collection() {
            format!("@{clean}")
        } else {
            clean.to_string()
        };
        let base_path = format!("/web/library/games/{}/{id_segment}", kind.as_str());

        let (first, _) = self
            .get_envelope::<Page>(&format!("{base_path}?page=1"), true)
            .await?;
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        for g in first.games {
            if g.id > 0 && seen.insert(g.id) {
                all.push(g);
            }
        }
        let per_page = first
            .per_page
            .filter(|&p| p > 0)
            .unwrap_or(all.len().max(1) as u64);
        let total = first.games_count.unwrap_or(all.len() as u64);
        if total <= all.len() as u64 || all.is_empty() {
            return Ok(all);
        }

        let total_pages = total.div_ceil(per_page).min(MAX_PAGES as u64) as usize;
        let pages: Vec<Result<Page>> = stream::iter(2..=total_pages)
            .map(|page| {
                let path = format!("{base_path}?page={page}");
                async move { self.get_envelope::<Page>(&path, true).await.map(|(p, _)| p) }
            })
            .buffer_unordered(PAGE_CONCURRENCY)
            .collect()
            .await;

        for result in pages {
            let page = result?;
            for g in page.games {
                if g.id > 0 && seen.insert(g.id) {
                    all.push(g);
                }
            }
        }
        Ok(all)
    }

    /// Game header details (full ProseMirror description, category, trophies count).
    pub async fn game_header(&self, game_id: u64) -> Result<GameHeader> {
        let (payload, _) = self
            .get_envelope::<GameHeader>(&format!("/web/discover/games/{game_id}"), false)
            .await?;
        Ok(payload)
    }

    /// Game overview (packages, releases, builds, launch options, sellables, media).
    pub async fn game_overview(&self, game_id: u64) -> Result<GameOverview> {
        let (payload, _) = self
            .get_envelope::<GameOverview>(&format!("/web/discover/games/overview/{game_id}"), false)
            .await?;
        Ok(payload)
    }

    /// Temporary signed download URL for `build_id` on `download.gamejolt.net`.
    pub async fn download_url(&self, build_id: u64) -> Result<String> {
        #[derive(serde::Deserialize, Default)]
        #[serde(default)]
        struct Answer {
            url: Option<String>,
        }
        let (payload, _) = self
            .post_envelope::<_, Answer>(
                &format!("/web/discover/games/builds/get-download-url/{build_id}"),
                &json!({ "forceDownload": true }),
                false,
            )
            .await?;
        payload
            .url
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty())
            .context("Game Jolt did not return a download address for this build")
    }

    /// Batch update check for installed games and builds on one target OS.
    pub async fn client_sync(&self, req: &ClientSyncRequest) -> Result<ClientSyncResponse> {
        let (payload, _) = self
            .post_envelope::<_, ClientSyncResponse>("/web/client/sync", req, false)
            .await?;
        Ok(payload)
    }

    /// All trophies for `game_id` together with the signed-in user's unlocks.
    pub async fn game_trophies(&self, game_id: u64) -> Result<TrophiesResponse> {
        let (payload, _) = self
            .get_envelope::<TrophiesResponse>(
                &format!("/web/discover/games/trophies/{game_id}"),
                false,
            )
            .await?;
        Ok(payload)
    }

    /// Per-game credentials (`username` + `token`) for `.gj-credentials`.
    pub async fn game_token(&self, game_id: u64) -> Result<GameToken> {
        let (payload, _) = self
            .get_envelope::<GameToken>(
                &format!("/web/dash/token/get-for-game?game_id={game_id}"),
                true,
            )
            .await?;
        if payload.username.trim().is_empty() || payload.token.trim().is_empty() {
            bail!("Game Jolt did not return credentials for game {game_id}");
        }
        Ok(payload)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use irori_depot::test_server::{Resp, TestServer};
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn touch_verifies_cookie_and_detects_expired_session() {
        let server = TestServer::start(|req| {
            let cookie = req.header("cookie").unwrap_or("");
            if req.path == "/web/touch" && cookie == "frontend=validtoken12345678" {
                Resp::json(json!({
                    "payload": [],
                    "user": {"id": 42, "username": "ada", "display_name": "Ada"}
                }))
            } else {
                Resp::json(json!({"payload": [], "user": null}))
            }
        });

        let ok_client = Client::with_base(&server.base(), "validtoken12345678").expect("client");
        let user = ok_client.touch().await.expect("touch");
        assert_eq!(user.id, 42);
        assert_eq!(user.username, "ada");
        assert_eq!(user.name(), "Ada");

        let bad_client = Client::with_base(&server.base(), "expiredtoken123456").expect("client");
        let err = bad_client.touch().await.expect_err("must reject null user");
        let api = err.downcast_ref::<ApiError>().expect("ApiError");
        assert!(api.unauthorized);
    }

    #[tokio::test]
    async fn collection_games_paginates_and_formats_user_vs_playlist_paths() {
        let server = TestServer::start(|req| match req.path.as_str() {
            "/web/library/games/followed/@ada?page=1" => Resp::json(json!({
                "user": {"id": 1, "username": "ada"},
                "payload": {
                    "gamesCount": 3,
                    "perPage": 2,
                    "games": [{"id": 10, "title": "A"}, {"id": 11, "title": "B"}]
                }
            })),
            "/web/library/games/followed/@ada?page=2" => Resp::json(json!({
                "user": {"id": 1, "username": "ada"},
                "payload": {
                    "gamesCount": 3,
                    "perPage": 2,
                    "games": [{"id": 11, "title": "B"}, {"id": 12, "title": "C"}]
                }
            })),
            "/web/library/games/playlist/999?page=1" => Resp::json(json!({
                "user": {"id": 1, "username": "ada"},
                "payload": {
                    "gamesCount": 1,
                    "perPage": 36,
                    "games": [{"id": 77, "title": "Playlist Game"}]
                }
            })),
            _ => Resp::status(404),
        });

        let client = Client::with_base(&server.base(), "validtoken12345678").expect("client");
        let followed = client
            .collection_games(CollectionKind::Followed, "ada")
            .await
            .expect("followed");
        let mut ids: Vec<u64> = followed.iter().map(|g| g.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![10, 11, 12]);

        let playlist = client
            .collection_games(CollectionKind::Playlist, "999")
            .await
            .expect("playlist");
        assert_eq!(playlist.len(), 1);
        assert_eq!(playlist[0].id, 77);
    }

    #[tokio::test]
    async fn download_url_sync_trophies_and_game_token_parse_live_shapes() {
        let server = TestServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
            ("POST", "/web/discover/games/builds/get-download-url/328404") => Resp::json(json!({
                "payload": {"url": "https://download.gamejolt.net/file.zip"},
                "user": null
            })),
            ("POST", "/web/client/sync") => Resp::json(json!({
                "payload": {"updateBuilds": [{"packageId": 5, "newBuildId": 999}]},
                "user": null
            })),
            ("GET", "/web/discover/games/trophies/18991") => Resp::json(json!({
                "payload": {
                    "trophies": [{
                        "id": 4798,
                        "game_id": 18991,
                        "difficulty": 3,
                        "title": "Gold",
                        "description": "Win",
                        "experience": 25,
                        "img_thumbnail": "https://m.gjcdn.net/t.jpg",
                        "has_thumbnail": true,
                        "secret": false,
                        "visible": true
                    }],
                    "trophiesAchieved": [{
                        "id": 1,
                        "game_id": 18991,
                        "game_trophy_id": 4798,
                        "logged_on": "1700000000000"
                    }]
                },
                "user": {"id": 1, "username": "ada"}
            })),
            ("GET", "/web/dash/token/get-for-game?game_id=18991") => Resp::json(json!({
                "payload": {"username": "ada", "token": "tok123"},
                "user": {"id": 1, "username": "ada"}
            })),
            _ => Resp::status(404),
        });

        let client = Client::with_base(&server.base(), "validtoken12345678").expect("client");
        assert_eq!(
            client.download_url(328404).await.expect("url"),
            "https://download.gamejolt.net/file.zip"
        );

        let sync = client
            .client_sync(&ClientSyncRequest {
                games: HashMap::from([("18991".into(), 100)]),
                builds: HashMap::from([("328404".into(), 100)]),
                os: "windows".into(),
                arch: "64".into(),
            })
            .await
            .expect("sync");
        assert_eq!(sync.update_builds.len(), 1);
        assert_eq!(sync.update_builds[0].package_id, 5);
        assert_eq!(sync.update_builds[0].new_build_id, 999);

        let trophies = client.game_trophies(18991).await.expect("trophies");
        assert_eq!(trophies.trophies.len(), 1);
        assert_eq!(trophies.trophies[0].difficulty_label(), "Gold");
        assert_eq!(trophies.achieved.len(), 1);
        assert_eq!(trophies.achieved[0].logged_on, Some(1_700_000_000_000));

        let token = client.game_token(18991).await.expect("token");
        assert_eq!(token.username, "ada");
        assert_eq!(token.token, "tok123");
    }
}

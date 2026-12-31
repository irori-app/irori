//! IGDB, Twitch's games database: descriptions, genres, release dates,
//! companies, covers, artworks and screenshots for games the stores say
//! little about (added games, ROMs, launchers' games).
//!
//! IGDB has no keyless access: the user registers an application of their
//! own with Twitch and enters its client ID and secret ([`Credentials`],
//! kept by services through `irori_secrets`, never logged). The client
//! credentials grant (`id.twitch.tv/oauth2/token`) gives an app token, held
//! in memory only. Requests are Apicalypse queries `POST`ed to
//! `api.igdb.com/v4/games`, spaced to IGDB's limit of four a second
//! ([`RateLimiter`]); a 401 asks for a new token once.
//!
//! A library game's record is found by title (an exact folded match, the
//! release year deciding between several) or is the one the user chose,
//! and is cached on disk under `<cache>/igdb` ([`game_for`]).

mod model;

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result};
use irori_core::Runner;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use model::best_match_for_platforms;
pub use model::{IgdbGame, ImageSize, SOURCE_NAME, TimeToBeat, best_match, fill_extra, image_url};

use crate::util;

/// Where the user registers an application and finds its client ID and
/// secret (IGDB's own account guide).
pub const ACCOUNT_GUIDE: &str = "https://api-docs.igdb.com/#account-creation";
/// The per-game choice (`iroriIgdbId`) that says IGDB doesn't have the game.
pub const IGDB_NONE: &str = "none";
/// IGDB answers at most four requests a second per client.
pub const REQUEST_SPACING: Duration = Duration::from_millis(250);
/// Lifetime of a cached record.
pub const FOUND_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
/// Lifetime of a cached "IGDB has no such game".
pub const MISSING_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const TIMEOUT: Duration = Duration::from_secs(20);

/// Server addresses (overridable for tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The OAuth token endpoint.
    pub token: String,
    /// The API base, without a trailing slash.
    pub api: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            token: "https://id.twitch.tv/oauth2/token".into(),
            api: "https://api.igdb.com/v4".into(),
        }
    }
}

/// A Twitch application's client ID and secret. `Debug` leaves the secret
/// out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub client_id: String,
    pub client_secret: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

impl Credentials {
    /// Trimmed, both present.
    pub fn new(client_id: &str, client_secret: &str) -> Option<Self> {
        let (id, secret) = (client_id.trim(), client_secret.trim());
        (!id.is_empty() && !secret.is_empty()).then(|| Self {
            client_id: id.to_string(),
            client_secret: secret.to_string(),
        })
    }
}

/// What IGDB or Twitch refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IgdbError {
    #[error("Twitch refused the IGDB client ID or secret; check them in Settings")]
    BadCredentials,
    #[error("IGDB is busy; try again in a moment")]
    TooManyRequests,
    #[error("IGDB answered with HTTP status {0}")]
    Status(u16),
}

/// Spaces requests at least `spacing` apart, in the order they ask.
#[derive(Debug)]
pub struct RateLimiter {
    spacing: Duration,
    next: tokio::sync::Mutex<Option<Instant>>,
}

impl RateLimiter {
    pub fn new(spacing: Duration) -> Self {
        Self {
            spacing,
            next: tokio::sync::Mutex::new(None),
        }
    }

    /// Wait for this request's turn. Holding the lock while waiting keeps
    /// later callers behind.
    pub async fn wait(&self) {
        let mut next = self.next.lock().await;
        let now = Instant::now();
        let start = next.map_or(now, |n| n.max(now));
        tokio::time::sleep_until(start).await;
        *next = Some(start + self.spacing);
    }
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

struct AppToken {
    value: String,
    expires: Instant,
}

/// An IGDB client for one Twitch application. Holds its app token in
/// memory; share one per application so the rate limit holds.
pub struct Client {
    endpoints: Endpoints,
    credentials: Credentials,
    token: tokio::sync::Mutex<Option<AppToken>>,
    limiter: RateLimiter,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("credentials", &self.credentials)
            .finish_non_exhaustive()
    }
}

impl Client {
    pub fn new(credentials: Credentials) -> Self {
        Self::with_endpoints(credentials, Endpoints::default(), REQUEST_SPACING)
    }

    /// A client for other servers (a test server).
    pub fn with_endpoints(
        credentials: Credentials,
        endpoints: Endpoints,
        spacing: Duration,
    ) -> Self {
        Self {
            endpoints,
            credentials,
            token: tokio::sync::Mutex::new(None),
            limiter: RateLimiter::new(spacing),
        }
    }

    pub fn credentials(&self) -> &Credentials {
        &self.credentials
    }

    /// Ask Twitch for an app token: proves the credentials.
    pub async fn verify(&self) -> Result<()> {
        self.app_token(true).await.map(|_| ())
    }

    async fn app_token(&self, renew: bool) -> Result<String> {
        let mut held = self.token.lock().await;
        if !renew && let Some(t) = held.as_ref().filter(|t| t.expires > Instant::now()) {
            return Ok(t.value.clone());
        }
        let resp = irori_core_io::http::client()
            .post(&self.endpoints.token)
            .form(&[
                ("client_id", self.credentials.client_id.as_str()),
                ("client_secret", self.credentials.client_secret.as_str()),
                ("grant_type", "client_credentials"),
            ])
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Could not reach Twitch to sign in to IGDB")?;
        let status = resp.status().as_u16();
        match status {
            200..=299 => {}
            400 | 401 | 403 => return Err(IgdbError::BadCredentials.into()),
            429 => return Err(IgdbError::TooManyRequests.into()),
            s => return Err(IgdbError::Status(s).into()),
        }
        let answer: TokenAnswer = resp
            .json()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Twitch sent an unexpected answer to IGDB's sign-in")?;
        // A minute's margin, so a token never runs out mid-request.
        let life = Duration::from_secs(answer.expires_in.max(120) - 60);
        *held = Some(AppToken {
            value: answer.access_token.clone(),
            expires: Instant::now() + life,
        });
        Ok(answer.access_token)
    }

    async fn post(&self, endpoint: &str, body: &str, token: &str) -> Result<reqwest::Response> {
        self.limiter.wait().await;
        irori_core_io::http::client()
            .post(format!("{}/{endpoint}", self.endpoints.api))
            .header("Client-ID", &self.credentials.client_id)
            .bearer_auth(token)
            .header("Accept", "application/json")
            .body(body.to_string())
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Could not reach IGDB")
    }

    /// Run an Apicalypse query against `endpoint`, with a new token once
    /// when IGDB says the old one ran out.
    async fn query<T>(
        &self,
        endpoint: &str,
        body: &str,
        parse: fn(&[u8]) -> serde_json::Result<T>,
    ) -> Result<T> {
        let mut resp = self
            .post(endpoint, body, &self.app_token(false).await?)
            .await?;
        if resp.status().as_u16() == 401 {
            resp = self
                .post(endpoint, body, &self.app_token(true).await?)
                .await?;
        }
        let status = resp.status().as_u16();
        tracing::debug!(status, endpoint, "igdb call");
        match status {
            200..=299 => {}
            401 | 403 => return Err(IgdbError::BadCredentials.into()),
            429 => return Err(IgdbError::TooManyRequests.into()),
            s => return Err(IgdbError::Status(s).into()),
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(reqwest::Error::without_url)
            .context("IGDB's answer was cut off")?;
        parse(&bytes).context("IGDB sent an unexpected answer")
    }

    /// Games named like `title`, IGDB's best matches first.
    pub async fn search(&self, title: &str) -> Result<Vec<IgdbGame>> {
        self.search_for_platforms(title, &[]).await
    }

    /// Games named like `title`, optionally constrained to IGDB `platforms`.
    pub(crate) async fn search_for_platforms(
        &self,
        title: &str,
        platforms: &[u64],
    ) -> Result<Vec<IgdbGame>> {
        if model::escape(title).is_empty() {
            return Ok(Vec::new());
        }
        self.query(
            "games",
            &model::search_query_for_platforms(title, platforms),
            model::parse_games,
        )
        .await
    }

    /// Game `id`, if IGDB has it.
    pub async fn game(&self, id: u64) -> Result<Option<IgdbGame>> {
        let games = self
            .query("games", &model::game_query(id), model::parse_games)
            .await?;
        Ok(games.into_iter().find(|g| g.id == id))
    }

    /// Game linked to Steam app `steam_app_id` via IGDB's `/external_games`.
    pub async fn game_by_steam_id(&self, steam_app_id: u32) -> Result<Option<IgdbGame>> {
        let Some(igdb_id) = self
            .query(
                "external_games",
                &model::steam_external_query(steam_app_id),
                model::parse_external_game_id,
            )
            .await?
        else {
            return Ok(None);
        };
        self.game(igdb_id).await
    }

    /// Completion time estimates for IGDB game `game_id` via
    /// `/game_time_to_beats`.
    pub async fn time_to_beat(&self, game_id: u64) -> Result<Option<TimeToBeat>> {
        self.query(
            "game_time_to_beats",
            &model::time_to_beat_query(game_id),
            model::parse_time_to_beat,
        )
        .await
    }
}

/// Which library game to find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub runner: Runner,
    pub app_name: String,
    pub title: String,
    pub release_year: Option<u32>,
    /// Official IGDB platform IDs known for this game; empty leaves search unconstrained.
    pub platforms: Vec<u64>,
    /// Verified Steam App ID (own or linked), queried via `external_games` before title search.
    pub steam_app_id: Option<u32>,
    /// The user's choice (`iroriIgdbId`): an IGDB id or [`IGDB_NONE`];
    /// `None` finds the game by Steam ID then title.
    pub chosen: Option<String>,
}

/// Where records are cached.
pub fn cache_dir() -> PathBuf {
    util::cache_dir("igdb")
}

fn cache_file(dir: &Path, lookup: &Lookup) -> PathBuf {
    // Include choice, non-native Steam link, and platform IDs so changes and
    // platform constraints read their own cache entries without stale hits.
    let suffix = if let Some(c) = lookup.chosen.as_deref() {
        format!("-id{}", irori_core::paths::sanitize(c))
    } else {
        let mut out = String::new();
        if lookup.runner != Runner::Steam
            && let Some(app) = lookup.steam_app_id
        {
            out.push_str(&format!("-s{app}"));
        }
        if !lookup.platforms.is_empty() {
            let mut ids = lookup.platforms.clone();
            ids.sort_unstable();
            ids.dedup();
            out.push_str("-p");
            for (ix, id) in ids.iter().enumerate() {
                if ix > 0 {
                    out.push('_');
                }
                out.push_str(&id.to_string());
            }
        }
        out
    };
    dir.join(format!(
        "{}-{}{suffix}.json",
        lookup.runner.id(),
        irori_core::paths::sanitize(&lookup.app_name)
    ))
}

/// Forget the cached answer for `lookup`, so the next one asks IGDB.
pub async fn forget(dir: &Path, lookup: &Lookup) {
    match tokio::fs::remove_file(cache_file(dir, lookup)).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!("forgetting an IGDB answer: {e}");
        }
        _ => {}
    }
}

/// The cached answer for `lookup`, without asking IGDB.
pub async fn cached(dir: &Path, lookup: &Lookup) -> Option<Option<IgdbGame>> {
    let (found, age) = util::cache_read_entry::<Option<IgdbGame>>(&cache_file(dir, lookup)).await?;
    let ttl = if found.is_some() {
        FOUND_TTL
    } else {
        MISSING_TTL
    };
    (age <= ttl).then_some(found)
}

fn ttb_cache_file(dir: &Path, game_id: u64) -> PathBuf {
    dir.join(format!("ttb-{game_id}.json"))
}

/// Cached `/game_time_to_beats` result for IGDB `game_id`, without network I/O.
pub async fn cached_time_to_beat(dir: &Path, game_id: u64) -> Option<Option<TimeToBeat>> {
    let (found, age) =
        util::cache_read_entry::<Option<TimeToBeat>>(&ttb_cache_file(dir, game_id)).await?;
    let ttl = if found.is_some() {
        FOUND_TTL
    } else {
        MISSING_TTL
    };
    (age <= ttl).then_some(found)
}

/// Completion times for IGDB `game_id`: cached under `dir`, else queried from
/// `/game_time_to_beats`. Transient errors are never cached.
pub async fn time_to_beat_for(
    client: &Client,
    dir: &Path,
    game_id: u64,
) -> Result<Option<TimeToBeat>> {
    if let Some(found) = cached_time_to_beat(dir, game_id).await {
        return Ok(found);
    }
    let found = client.time_to_beat(game_id).await?;
    if let Err(e) = util::cache_write(&ttb_cache_file(dir, game_id), &found).await {
        tracing::warn!("caching IGDB time-to-beat: {e:#}");
    }
    Ok(found)
}

/// The IGDB record of a library game: the cached one, else the user's
/// choice or the search result that is the game. `Ok(None)` when IGDB
/// has no such game (or the user said so).
pub async fn game_for(client: &Client, dir: &Path, lookup: &Lookup) -> Result<Option<IgdbGame>> {
    if lookup.chosen.as_deref() == Some(IGDB_NONE) {
        return Ok(None);
    }
    if let Some(found) = cached(dir, lookup).await {
        return Ok(found);
    }
    let found = match lookup.chosen.as_deref().map(str::parse::<u64>) {
        Some(Ok(id)) => client.game(id).await?,
        Some(Err(_)) => None,
        None => {
            let by_steam = match lookup.steam_app_id {
                Some(app_id) => client.game_by_steam_id(app_id).await.ok().flatten(),
                None => None,
            };
            match by_steam {
                Some(found) => Some(found),
                None => {
                    let results = client
                        .search_for_platforms(&lookup.title, &lookup.platforms)
                        .await?;
                    best_match_for_platforms(
                        &results,
                        &lookup.title,
                        lookup.release_year,
                        &lookup.platforms,
                    )
                    .cloned()
                }
            }
        }
    };
    if let Err(e) = util::cache_write(&cache_file(dir, lookup), &found).await {
        tracing::warn!("caching IGDB's answer: {e:#}");
    }
    Ok(found)
}

#[cfg(test)]
mod tests;

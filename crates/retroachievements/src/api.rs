//! [`Client`]: RetroAchievements' Web API (`/API/API_*.php`, signed with the
//! user's Web API key in `y`) and the emulators' login
//! (`/dorequest.php?r=login2`).
//!
//! Requests are throttled to at most two in flight with a minimum 250 ms
//! spacing, honor HTTP `429 Retry-After` headers, and verify `Content-Type`
//! contains `json` so Cloudflare challenge or maintenance HTML pages surface
//! as [`RaError::Maintenance`].

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use reqwest::header::{CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use serde::de::DeserializeOwned;
use tokio::sync::{Mutex, Semaphore};
use tokio::time::Instant;

use crate::model::{
    CompletionProgressPage, ConnectLogin, GameEntry, GameProgress, RecentAchievement, UserProfile,
};

/// RetroAchievements' site, which serves the Web API.
pub const SITE_BASE: &str = "https://retroachievements.org";

const MAX_CONCURRENT_REQUESTS: usize = 2;
const REQUEST_SPACING: Duration = Duration::from_millis(250);
const MAX_429_RETRIES: usize = 2;
const DEFAULT_RETRY_AFTER_SECS: u64 = 1;
const MAX_RETRY_AFTER_SECS: u64 = 30;

/// Server base addresses (overridable for tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub site: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            site: SITE_BASE.into(),
        }
    }
}

/// A username and its Web API key. `Debug` leaves the key out.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub username: String,
    pub api_key: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// RetroAchievements refused a request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RaError {
    /// The Web API key (or the password, for the emulators' login) was
    /// refused; only new credentials fix it.
    #[error("RetroAchievements refused the sign-in: {0}")]
    Unauthorized(String),
    #[error("RetroAchievements is busy; try again in a minute")]
    TooManyRequests,
    /// RetroAchievements returned an HTML maintenance or Cloudflare page
    /// instead of JSON.
    #[error("RetroAchievements is temporarily unavailable (maintenance or challenge page)")]
    Maintenance,
    #[error("RetroAchievements answered with HTTP status {0}")]
    Status(u16),
}

struct Throttle {
    sem: Semaphore,
    next_allowed: Mutex<Option<Instant>>,
    spacing: Duration,
}

impl fmt::Debug for Throttle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Throttle")
            .field("spacing", &self.spacing)
            .finish_non_exhaustive()
    }
}

impl Throttle {
    fn new(spacing: Duration) -> Self {
        Self {
            sem: Semaphore::new(MAX_CONCURRENT_REQUESTS),
            next_allowed: Mutex::new(None),
            spacing,
        }
    }

    async fn acquire(&self) -> Result<tokio::sync::SemaphorePermit<'_>> {
        let permit = self
            .sem
            .acquire()
            .await
            .context("RetroAchievements request limiter closed")?;
        if !self.spacing.is_zero() {
            let sleep_for = {
                let mut next = self.next_allowed.lock().await;
                let now = Instant::now();
                let target = next.map_or(now, |t| t.max(now));
                *next = Some(target + self.spacing);
                target.saturating_duration_since(now)
            };
            if !sleep_for.is_zero() {
                tokio::time::sleep(sleep_for).await;
            }
        }
        Ok(permit)
    }
}

/// A RetroAchievements client. Holds no credentials; cheap to clone.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    site: String,
    throttle: Arc<Throttle>,
}

impl Client {
    pub fn new() -> Result<Self> {
        Self::with_endpoints(Endpoints::default())
    }

    /// A client for another server (a test server).
    pub fn with_endpoints(endpoints: Endpoints) -> Result<Self> {
        Self::with_endpoints_and_spacing(endpoints, REQUEST_SPACING)
    }

    fn with_endpoints_and_spacing(endpoints: Endpoints, spacing: Duration) -> Result<Self> {
        static HTTP: std::sync::OnceLock<std::result::Result<reqwest::Client, String>> =
            std::sync::OnceLock::new();
        let http = HTTP
            .get_or_init(|| {
                reqwest::Client::builder()
                    .user_agent(concat!("Irori/", env!("CARGO_PKG_VERSION")))
                    .connect_timeout(Duration::from_secs(10))
                    .timeout(Duration::from_secs(60))
                    .build()
                    .map_err(|e| e.to_string())
            })
            .as_ref()
            .cloned()
            .map_err(|e| anyhow::anyhow!("{e}"))
            .context("Could not set up the connection to RetroAchievements")?;
        Ok(Self {
            http,
            site: endpoints.site.trim_end_matches('/').to_string(),
            throttle: Arc::new(Throttle::new(spacing)),
        })
    }

    async fn web<T: DeserializeOwned>(
        &self,
        method: &str,
        creds: &Credentials,
        query: &[(&str, String)],
    ) -> Result<T> {
        let mut params = vec![("y", creds.api_key.trim().to_string())];
        params.extend(query.iter().cloned());
        let url = format!("{}/API/{method}.php", self.site);

        for attempt in 0..=MAX_429_RETRIES {
            let resp = {
                let _permit = self.throttle.acquire().await?;
                self.http
                    .get(&url)
                    .query(&params)
                    .send()
                    .await
                    .map_err(reqwest::Error::without_url)
                    .context("Could not reach RetroAchievements")?
            };
            let status = resp.status().as_u16();
            let headers = resp.headers().clone();
            tracing::debug!(method, status, attempt, "retroachievements call");

            if status == 429 {
                if attempt < MAX_429_RETRIES {
                    let wait = retry_after_delay(&headers);
                    tracing::debug!(
                        method,
                        wait_secs = wait.as_secs(),
                        "retroachievements rate-limited; honoring Retry-After"
                    );
                    tokio::time::sleep(wait).await;
                    continue;
                }
                return Err(RaError::TooManyRequests.into());
            }

            match status {
                200..=299 => {
                    if !content_type_is_json(&headers) {
                        return Err(RaError::Maintenance.into());
                    }
                    let body = resp
                        .bytes()
                        .await
                        .map_err(reqwest::Error::without_url)
                        .context("RetroAchievements' answer was cut off")?;
                    return serde_json::from_slice(&body).with_context(|| {
                        format!("RetroAchievements sent an unexpected answer for {method}")
                    });
                }
                401 | 403 => {
                    if content_type_is_html(&headers) {
                        return Err(RaError::Maintenance.into());
                    }
                    return Err(
                        RaError::Unauthorized("the Web API key was not accepted".into()).into(),
                    );
                }
                502..=504 if content_type_is_html(&headers) => {
                    return Err(RaError::Maintenance.into());
                }
                s => return Err(RaError::Status(s).into()),
            }
        }
        Err(RaError::TooManyRequests.into())
    }

    /// The account of `creds`; fails with [`RaError::Unauthorized`] when the
    /// key is not this user's.
    pub async fn user_profile(&self, creds: &Credentials) -> Result<UserProfile> {
        let profile: UserProfile = self
            .web(
                "API_GetUserProfile",
                creds,
                &[("u", creds.username.trim().to_string())],
            )
            .await?;
        if profile.user.is_empty() {
            return Err(RaError::Unauthorized(format!(
                "there is no user named {}",
                creds.username.trim()
            ))
            .into());
        }
        Ok(profile)
    }

    /// The games of a console that have achievements, with their hashes.
    pub async fn game_list(&self, creds: &Credentials, console: u32) -> Result<Vec<GameEntry>> {
        self.web(
            "API_GetGameList",
            creds,
            &[
                ("i", console.to_string()),
                ("f", "1".into()),
                ("h", "1".into()),
            ],
        )
        .await
    }

    /// A game's achievements with the player's unlocks.
    pub async fn game_progress(&self, creds: &Credentials, game: u64) -> Result<GameProgress> {
        self.web(
            "API_GetGameInfoAndUserProgress",
            creds,
            &[
                ("g", game.to_string()),
                ("u", creds.username.trim().to_string()),
                ("a", "1".into()),
            ],
        )
        .await
    }

    /// Paginated batch completion progress across the user's played games
    /// (`API_GetUserCompletionProgress.php`).
    pub async fn user_completion_progress(
        &self,
        creds: &Credentials,
        offset: u32,
        count: u32,
    ) -> Result<CompletionProgressPage> {
        self.web(
            "API_GetUserCompletionProgress",
            creds,
            &[
                ("u", creds.username.trim().to_string()),
                ("o", offset.to_string()),
                ("c", count.clamp(1, 500).to_string()),
            ],
        )
        .await
    }

    /// Achievements the user unlocked within the last `minutes`
    /// (`API_GetUserRecentAchievements.php`).
    pub async fn user_recent_achievements(
        &self,
        creds: &Credentials,
        minutes: u32,
    ) -> Result<Vec<RecentAchievement>> {
        self.web(
            "API_GetUserRecentAchievements",
            creds,
            &[
                ("u", creds.username.trim().to_string()),
                ("m", minutes.max(1).to_string()),
            ],
        )
        .await
    }

    /// Sign in the way emulators do, for the token they keep. The password
    /// goes in the request body, never the address.
    pub async fn connect_login(&self, username: &str, password: &str) -> Result<ConnectLogin> {
        let url = format!("{}/dorequest.php", self.site);
        let trimmed = username.trim();
        for attempt in 0..=MAX_429_RETRIES {
            let resp = {
                let _permit = self.throttle.acquire().await?;
                self.http
                    .post(&url)
                    .form(&[("r", "login2"), ("u", trimmed), ("p", password)])
                    .send()
                    .await
                    .map_err(reqwest::Error::without_url)
                    .context("Could not reach RetroAchievements")?
            };
            let status = resp.status().as_u16();
            let headers = resp.headers().clone();
            if status == 429 {
                if attempt < MAX_429_RETRIES {
                    tokio::time::sleep(retry_after_delay(&headers)).await;
                    continue;
                }
                return Err(RaError::TooManyRequests.into());
            }
            if content_type_is_html(&headers)
                || ((200..=299).contains(&status) && !content_type_is_json(&headers))
            {
                return Err(RaError::Maintenance.into());
            }
            let body = resp
                .bytes()
                .await
                .map_err(reqwest::Error::without_url)
                .context("RetroAchievements' answer was cut off")?;
            let login: ConnectLogin = serde_json::from_slice(&body).map_err(|_| match status {
                429 => anyhow::Error::from(RaError::TooManyRequests),
                s => RaError::Status(s).into(),
            })?;
            if !login.success || login.token.is_empty() {
                let why = login
                    .error
                    .clone()
                    .unwrap_or_else(|| "the username or password is wrong".into());
                return Err(RaError::Unauthorized(why).into());
            }
            return Ok(login);
        }
        Err(RaError::TooManyRequests.into())
    }
}

fn content_type_is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("json"))
}

fn content_type_is_html(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("html"))
}

fn retry_after_delay(headers: &HeaderMap) -> Duration {
    let secs = headers
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_RETRY_AFTER_SECS)
        .min(MAX_RETRY_AFTER_SECS);
    Duration::from_secs(secs)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use irori_depot::test_server::{Resp, TestServer};
    use serde_json::json;

    const KEY: &str = "AbCdEf0123456789AbCdEf0123456789";

    fn creds() -> Credentials {
        Credentials {
            username: "player".into(),
            api_key: KEY.into(),
        }
    }

    fn client(server: &TestServer) -> Client {
        Client::with_endpoints_and_spacing(
            Endpoints {
                site: server.base(),
            },
            Duration::ZERO,
        )
        .unwrap()
    }

    #[tokio::test]
    async fn signs_requests_and_reads_answers() {
        let server = TestServer::start(|req| {
            let p = req.path.as_str();
            if !p.contains(&format!("y={KEY}")) && p.starts_with("/API/") {
                return Resp::status(401);
            }
            if p.starts_with("/API/API_GetUserProfile.php") && p.contains("u=player") {
                Resp::json(
                    json!({"User": "player", "TotalPoints": "1200", "UserPic": "/UserPic/player.png"}),
                )
            } else if p.starts_with("/API/API_GetGameList.php")
                && p.contains("i=12")
                && p.contains("h=1")
            {
                Resp::json(json!([{"ID": 11, "Title": "Spyro", "Hashes": ["aa"]}]))
            } else if p.starts_with("/API/API_GetGameInfoAndUserProgress.php") && p.contains("g=11")
            {
                Resp::json(json!({"ID": 11, "NumDistinctPlayers": 4, "Achievements": {
                    "1": {"ID": 1, "Title": "Gems", "Points": 10, "NumAwarded": 2}}}))
            } else if p.starts_with("/API/API_GetUserCompletionProgress.php")
                && p.contains("o=10")
                && p.contains("c=50")
            {
                Resp::json(json!({
                    "Count": 1,
                    "Total": 1,
                    "Results": [{"GameID": 11, "Title": "Spyro", "ConsoleID": 12, "MaxPossible": 5, "NumAwarded": 5, "NumAwardedHardcore": 5, "HighestAwardKind": "mastered"}]
                }))
            } else if p.starts_with("/API/API_GetUserRecentAchievements.php") && p.contains("m=30")
            {
                Resp::json(json!([
                    {"AchievementID": 1, "Title": "Gems", "Points": 10, "HardcoreMode": 1, "GameID": 11}
                ]))
            } else if p.starts_with("/dorequest.php") {
                Resp::json(json!({"Success": true, "User": "player", "Token": "tok"}))
            } else {
                Resp::status(404)
            }
        });
        let c = client(&server);
        let profile = c.user_profile(&creds()).await.unwrap();
        assert_eq!(profile.total_points, 1200);
        let list = c.game_list(&creds(), 12).await.unwrap();
        assert_eq!(list[0].hashes, ["aa"]);
        let progress = c.game_progress(&creds(), 11).await.unwrap();
        assert_eq!(progress.achievements[0].num_awarded, 2);
        let batch = c.user_completion_progress(&creds(), 10, 50).await.unwrap();
        assert_eq!(batch.results.len(), 1);
        assert_eq!(
            batch.results[0].highest_award_kind.as_deref(),
            Some("mastered")
        );
        let recent = c.user_recent_achievements(&creds(), 30).await.unwrap();
        assert_eq!(recent.len(), 1);
        assert!(recent[0].hardcore_mode);
        let login = c.connect_login("player", "secret").await.unwrap();
        assert_eq!(login.token, "tok");
        assert!(!format!("{login:?}").contains("tok"));
        assert!(!format!("{:?}", creds()).contains(KEY));
    }

    #[tokio::test]
    async fn html_and_cloudflare_responses_surface_as_maintenance() {
        let server = TestServer::start(|req| {
            if req.path.contains("API_GetUserProfile") {
                Resp {
                    status: 200,
                    headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())],
                    body: b"<html><body>Under maintenance</body></html>".to_vec(),
                    ..Default::default()
                }
            } else {
                Resp {
                    status: 403,
                    headers: vec![("Content-Type".into(), "text/html".into())],
                    body: b"<html><body>Just a moment...</body></html>".to_vec(),
                    ..Default::default()
                }
            }
        });
        let c = client(&server);
        let e = c.user_profile(&creds()).await.unwrap_err();
        assert!(matches!(
            e.downcast_ref::<RaError>(),
            Some(RaError::Maintenance)
        ));
        let e = c.game_list(&creds(), 12).await.unwrap_err();
        assert!(matches!(
            e.downcast_ref::<RaError>(),
            Some(RaError::Maintenance)
        ));
    }

    #[tokio::test]
    async fn honors_retry_after_on_429_and_surfaces_exhausted_rate_limit() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        let server = TestServer::start(move |_| {
            let n = hits_clone.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Resp {
                    status: 429,
                    headers: vec![("Retry-After".into(), "0".into())],
                    ..Default::default()
                }
            } else {
                Resp::json(json!({"User": "player"}))
            }
        });
        let c = client(&server);
        let profile = c.user_profile(&creds()).await.unwrap();
        assert_eq!(profile.user, "player");
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // Exhausted 429 retries return TooManyRequests.
        let always_429 = TestServer::start(|_| Resp {
            status: 429,
            headers: vec![("Retry-After".into(), "0".into())],
            ..Default::default()
        });
        let err = client(&always_429)
            .user_profile(&creds())
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<RaError>(),
            Some(RaError::TooManyRequests)
        ));
    }

    #[tokio::test]
    async fn refusals_are_typed_and_keep_the_key_out() {
        let server = TestServer::start(|req| {
            if req.path.starts_with("/dorequest.php") {
                Resp::json(json!({"Success": false, "Error": "Invalid username/password."}))
            } else {
                Resp::status(401)
            }
        });
        let c = client(&server);
        let e = c.user_profile(&creds()).await.unwrap_err();
        assert!(matches!(
            e.downcast_ref::<RaError>(),
            Some(RaError::Unauthorized(_))
        ));
        assert!(!format!("{e:#}").contains(KEY));
        let e = c.connect_login("player", "wrong").await.unwrap_err();
        assert!(format!("{e:#}").contains("Invalid username/password"));
        assert!(!format!("{e:#}").contains("wrong"));
    }

    #[tokio::test]
    async fn an_empty_profile_is_an_unknown_user() {
        let server = TestServer::start(|_| Resp::json(json!({})));
        let e = client(&server).user_profile(&creds()).await.unwrap_err();
        assert!(matches!(
            e.downcast_ref::<RaError>(),
            Some(RaError::Unauthorized(_))
        ));
    }
}

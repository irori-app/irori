//! PlayStation Network HTTP client, endpoints, and typed errors.

use std::time::Duration;

use reqwest::header::{AUTHORIZATION, COOKIE, LOCATION, RETRY_AFTER, USER_AGENT};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::{
    BASIC_AUTH, CLIENT_ID, OAUTH_USER_AGENT, REDIRECT_URI, SCOPE, X_REQUESTED_WITH,
    extract_code_from_location, extract_npsso,
};
use crate::model::{Title, TitlesPage, Tokens};

/// Maximum response body size read for auth/token requests (256 KiB).
pub const MAX_AUTH_BYTES: usize = 256 * 1024;

/// Maximum response body size read for a single game list page (8 MiB).
pub const MAX_GAMELIST_BYTES: usize = 8 * 1024 * 1024;

/// Number of titles requested per gamelist page (Sony's maximum is 200).
const DEFAULT_PAGE_LIMIT: u32 = 200;

/// Hard pagination bound to prevent infinite loops on malformed responses.
const MAX_PAGES: usize = 100;

/// Base URLs for PlayStation Network services (overridable for offline tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub auth_base: String,
    pub api_base: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            auth_base: "https://ca.account.sony.com".into(),
            api_base: "https://m.np.playstation.com".into(),
        }
    }
}

impl Endpoints {
    /// Route all PSN requests to a single base address (for loopback test servers).
    pub fn all_at(base: &str) -> Self {
        let base = base.trim_end_matches('/').to_string();
        Self {
            auth_base: base.clone(),
            api_base: base,
        }
    }
}

/// Typed errors returned by the PlayStation Network protocol client.
/// Never carries tokens, cookies, or authorization headers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PsnError {
    #[error("Invalid NPSSO cookie. Paste the 64-character NPSSO value or JSON from Sony.")]
    InvalidNpsso,

    #[error("PlayStation sign-in expired or was rejected: {0}")]
    Unauthorized(String),

    #[error("{}", format_rate_limit(*.retry_after_secs))]
    RateLimited { retry_after_secs: Option<u64> },

    #[error("PlayStation Network answered with HTTP status {0}")]
    HttpStatus(u16),

    #[error("PlayStation Network response exceeded the {limit}-byte safety limit")]
    ResponseTooLarge { limit: usize },

    #[error("Could not reach PlayStation Network: {0}")]
    Network(String),

    #[error("Could not decode PlayStation Network response: {0}")]
    Decode(String),
}

fn format_rate_limit(retry_after_secs: Option<u64>) -> String {
    match retry_after_secs {
        Some(secs) if secs > 0 => {
            format!("PlayStation Network rate limit reached. Try again in {secs} seconds.")
        }
        _ => {
            "PlayStation Network rate limit reached (300 requests per 15 minutes). Try again later."
                .to_string()
        }
    }
}

#[derive(Deserialize, Default)]
struct OAuthErrorBody {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

/// Stateless PlayStation Network HTTP client. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    endpoints: Endpoints,
}

impl Client {
    /// Build a client pointing at Sony's production endpoints with automatic
    /// redirects disabled (required to capture the OAuth `Location` header).
    pub fn new() -> Result<Self, PsnError> {
        Self::with_endpoints(Endpoints::default())
    }

    /// Build a client pointing at custom endpoints (such as a loopback test server).
    pub fn with_endpoints(endpoints: Endpoints) -> Result<Self, PsnError> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| PsnError::Network(e.without_url().to_string()))?;
        Ok(Self { http, endpoints })
    }

    /// Build a client with a caller-supplied `reqwest::Client` (for example one
    /// wired with Irori's offline-aware DNS resolver and `redirect::Policy::none()`).
    pub fn with_http_and_endpoints(http: reqwest::Client, endpoints: Endpoints) -> Self {
        Self { http, endpoints }
    }

    /// Step 1 of NPSSO login: exchange a validated 64-character NPSSO cookie for
    /// a short-lived OAuth authorization `code` from the `Location` header.
    pub async fn authorize_with_npsso(&self, npsso: &str) -> Result<String, PsnError> {
        let token = extract_npsso(npsso)?;
        let cid = Uuid::new_v4().to_string();
        let url = format!("{}/api/authz/v3/oauth/authorize", self.endpoints.auth_base);

        let resp = self
            .http
            .get(&url)
            .query(&[
                ("access_type", "offline"),
                ("cid", cid.as_str()),
                ("client_id", CLIENT_ID),
                ("device_base_font_size", "10"),
                ("device_profile", "mobile"),
                ("elements_visibility", "no_aclink"),
                ("enable_scheme_error_code", "true"),
                ("no_captcha", "true"),
                ("PlatformPrivacyWs1", "minimal"),
                ("redirect_uri", REDIRECT_URI),
                ("response_type", "code"),
                ("scope", SCOPE),
                ("service_entity", "urn:service-entity:psn"),
                ("service_logo", "ps"),
            ])
            .header(COOKIE, format!("npsso={token}"))
            .header("X-Requested-With", X_REQUESTED_WITH)
            .send()
            .await
            .map_err(network_error)?;

        let status = resp.status();
        if status.as_u16() == 429 {
            return Err(rate_limited(&resp));
        }
        if status.is_redirection() {
            let location = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| {
                    PsnError::Unauthorized(
                        "PlayStation sign-in redirect did not include a Location header".into(),
                    )
                })?;
            return extract_code_from_location(location);
        }
        if status.as_u16() == 400 || status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(PsnError::Unauthorized(format!(
                "PlayStation rejected the NPSSO cookie (HTTP {})",
                status.as_u16()
            )));
        }
        Err(PsnError::HttpStatus(status.as_u16()))
    }

    /// Step 2 of NPSSO login: exchange an OAuth authorization `code` for access
    /// and refresh tokens.
    pub async fn exchange_code(&self, code: &str) -> Result<Tokens, PsnError> {
        self.request_token(&[
            ("code", code),
            ("grant_type", "authorization_code"),
            ("redirect_uri", REDIRECT_URI),
            ("scope", SCOPE),
            ("token_format", "jwt"),
        ])
        .await
    }

    /// Complete the full NPSSO sign-in flow (parse -> authorize -> token exchange).
    pub async fn login_with_npsso(&self, input: &str) -> Result<Tokens, PsnError> {
        let code = self.authorize_with_npsso(input).await?;
        self.exchange_code(&code).await
    }

    /// Refresh an expired access token using a saved `refresh_token`.
    pub async fn refresh_token(&self, refresh_token: &str) -> Result<Tokens, PsnError> {
        self.request_token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("scope", SCOPE),
            ("token_format", "jwt"),
        ])
        .await
    }

    async fn request_token(&self, form: &[(&str, &str)]) -> Result<Tokens, PsnError> {
        let url = format!("{}/api/authz/v3/oauth/token", self.endpoints.auth_base);
        let resp = self
            .http
            .post(&url)
            .header(AUTHORIZATION, BASIC_AUTH)
            .header(USER_AGENT, OAUTH_USER_AGENT)
            .form(form)
            .send()
            .await
            .map_err(network_error)?;

        let status = resp.status();
        if status.as_u16() == 429 {
            return Err(rate_limited(&resp));
        }
        let body = read_bounded(resp, MAX_AUTH_BYTES).await?;
        if status.as_u16() == 400 || status.as_u16() == 401 || status.as_u16() == 403 {
            let reason = parse_oauth_error(&body).unwrap_or_else(|| {
                format!(
                    "PlayStation rejected the sign-in credentials (HTTP {})",
                    status.as_u16()
                )
            });
            return Err(PsnError::Unauthorized(reason));
        }
        if !status.is_success() {
            return Err(PsnError::HttpStatus(status.as_u16()));
        }
        serde_json::from_slice::<Tokens>(&body).map_err(|e| PsnError::Decode(e.to_string()))
    }

    /// Fetch one page of the signed-in user's played titles.
    pub async fn titles_page(
        &self,
        access_token: &str,
        offset: u32,
        limit: u32,
    ) -> Result<TitlesPage, PsnError> {
        let url = format!(
            "{}/api/gamelist/v2/users/me/titles",
            self.endpoints.api_base
        );
        let offset_str = offset.to_string();
        let limit_str = limit.clamp(1, DEFAULT_PAGE_LIMIT).to_string();

        let resp = self
            .http
            .get(&url)
            .query(&[
                ("offset", offset_str.as_str()),
                ("limit", limit_str.as_str()),
            ])
            .header(AUTHORIZATION, format!("Bearer {access_token}"))
            .header("Accept-Language", "en-US")
            .send()
            .await
            .map_err(network_error)?;

        let status = resp.status();
        if status.as_u16() == 429 {
            return Err(rate_limited(&resp));
        }
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(PsnError::Unauthorized(format!(
                "PlayStation access token was rejected (HTTP {})",
                status.as_u16()
            )));
        }
        if !status.is_success() {
            return Err(PsnError::HttpStatus(status.as_u16()));
        }
        let body = read_bounded(resp, MAX_GAMELIST_BYTES).await?;
        serde_json::from_slice::<TitlesPage>(&body).map_err(|e| PsnError::Decode(e.to_string()))
    }

    /// Fetch every page of the signed-in user's played titles using `offset` /
    /// `nextOffset` pagination.
    pub async fn all_titles(&self, access_token: &str) -> Result<Vec<Title>, PsnError> {
        self.all_titles_with_limit(access_token, DEFAULT_PAGE_LIMIT)
            .await
    }

    /// Fetch every page with an explicit page size (used by tests to exercise
    /// multi-page pagination cleanly).
    pub async fn all_titles_with_limit(
        &self,
        access_token: &str,
        limit: u32,
    ) -> Result<Vec<Title>, PsnError> {
        let mut all = Vec::new();
        let mut offset = 0u32;
        for _ in 0..MAX_PAGES {
            let page = self.titles_page(access_token, offset, limit).await?;
            let count = page.titles.len();
            all.extend(page.titles);
            match page.next_offset {
                Some(next) if next > offset && count > 0 => offset = next,
                _ => break,
            }
        }
        Ok(all)
    }
}

fn network_error(err: reqwest::Error) -> PsnError {
    PsnError::Network(err.without_url().to_string())
}

fn rate_limited(resp: &reqwest::Response) -> PsnError {
    let retry_after_secs = resp
        .headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    PsnError::RateLimited { retry_after_secs }
}

fn parse_oauth_error(body: &[u8]) -> Option<String> {
    let err: OAuthErrorBody = serde_json::from_slice(body).ok()?;
    err.error_description
        .filter(|s| !s.trim().is_empty())
        .or_else(|| err.error.filter(|s| !s.trim().is_empty()))
}

async fn read_bounded(mut resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, PsnError> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(PsnError::ResponseTooLarge { limit: max_bytes });
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(network_error)? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(PsnError::ResponseTooLarge { limit: max_bytes });
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

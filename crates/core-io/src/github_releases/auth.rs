//! Optional GitHub API token authentication, strict `api.github.com` host
//! scoping, HTTP 401 detection, and on-demand `/rate_limit` verification.

use std::fmt;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use parking_lot::RwLock;
use reqwest::header::{AUTHORIZATION, HeaderValue};
use serde::Deserialize;

use super::{
    Budget, STATE_LOCK, budget_from_headers, legacy_state_file, read_state_at, refusal, state_file,
    update_state, write_state_at,
};
use irori_core::{Paths, util};

/// GitHub API endpoint used strictly on demand to verify a token and read its
/// current core rate-limit quota without consuming quota.
pub const GITHUB_RATE_LIMIT_URL: &str = "https://api.github.com/rate_limit";

/// Pre-filled GitHub fine-grained personal access token creation page for
/// read-only public repository access.
pub const NEW_TOKEN_URL: &str = "https://github.com/settings/personal-access-tokens/new?name=Irori&description=Higher+GitHub+API+rate+limit+for+Irori+release+checks";

/// Upper bound on `/rate_limit` JSON responses so an unexpected body cannot
/// allocate unbounded memory.
const MAX_RATE_LIMIT_BYTES: usize = 64 * 1024;

/// In-memory GitHub personal access token loaded from `irori-secrets`.
static API_TOKEN: RwLock<Option<String>> = RwLock::new(None);

/// Live quota returned by GitHub's `/rate_limit` endpoint on demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenQuota {
    pub limit: u32,
    pub remaining: u32,
    pub reset: u64,
    pub authenticated: bool,
}

/// GitHub rejected the configured API token with HTTP 401 Unauthorized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidToken;

impl fmt::Display for InvalidToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "Your GitHub API token was rejected (HTTP 401). Check or replace it in Settings.",
        )
    }
}

impl std::error::Error for InvalidToken {}

/// Whether `err` (or its cause chain) is an invalid/expired GitHub API token.
pub fn invalid_token(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.is::<InvalidToken>())
}

/// Whether `api_url` is strictly GitHub's HTTPS API (`https://api.github.com/...`),
/// whose calls are counted and eligible for Bearer token authentication.
pub fn is_github(api_url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(api_url) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.host_str() == Some("api.github.com")
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.port().is_none()
}

/// Trim and validate a candidate GitHub API token so malformed header values
/// are rejected cleanly before storing or sending.
pub fn validate_token(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("GitHub API token is empty");
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("GitHub API token must not contain spaces or line breaks");
    }
    let header_str = format!("Bearer {trimmed}");
    if HeaderValue::from_str(&header_str).is_err() {
        bail!("GitHub API token contains invalid characters");
    }
    Ok(trimmed.to_string())
}

fn clean_token(token: Option<String>) -> Option<String> {
    token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn env_token() -> Option<String> {
    clean_token(std::env::var("GITHUB_TOKEN").ok())
}

fn resolve_token_with_env(stored: Option<String>, env: Option<String>) -> Option<String> {
    stored.or(env)
}

pub(super) fn active_token() -> Option<String> {
    let stored = API_TOKEN.read().clone();
    resolve_token_with_env(stored, env_token())
}

/// Store (or clear) the in-memory GitHub API token. Trims whitespace; an empty
/// string clears the stored token. Clears the persisted GitHub rate-limit
/// budget whenever the token changes so a new token recovers immediately.
pub fn set_api_token(token: Option<String>) {
    let next = clean_token(token);
    let changed = {
        let mut guard = API_TOKEN.write();
        if *guard == next {
            false
        } else {
            *guard = next;
            true
        }
    };
    if changed && Paths::try_get().is_some() {
        clear_budget();
    }
}

/// Whether an in-memory GitHub API token has been set via [`set_api_token`].
pub fn has_stored_token() -> bool {
    API_TOKEN.read().is_some()
}

/// Whether a non-empty `GITHUB_TOKEN` environment variable is present.
pub fn has_env_token() -> bool {
    env_token().is_some()
}

/// Whether either a stored token or `GITHUB_TOKEN` fallback is available.
pub fn has_api_token() -> bool {
    has_stored_token() || has_env_token()
}

/// Clear only the saved GitHub rate-limit budget while keeping Atom feed
/// fingerprints and HTTP ETags intact.
pub fn clear_budget() {
    clear_budget_at(&state_file(), Some(&legacy_state_file()));
}

fn clear_budget_at(path: &Path, fallback: Option<&Path>) {
    let _guard = STATE_LOCK.lock();
    if !path.is_file() && fallback.is_none_or(|p| !p.is_file()) {
        return;
    }
    let mut state = read_state_at(path, fallback);
    if state.github.take().is_some() {
        write_state_at(path, &state);
    }
}

pub(super) fn github_get(url: &str, treat_as_github: bool) -> reqwest::RequestBuilder {
    let req = crate::http::client()
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    let req = attach_github_auth(req, url);
    #[cfg(test)]
    if treat_as_github && !is_github(url) && is_loopback_http(url) {
        return attach_bearer_header(req, active_token().as_deref());
    }
    let _ = treat_as_github;
    req
}

/// Attach `Authorization: Bearer <token>` strictly when `url` is a verified
/// `https://api.github.com/` endpoint and a valid token is configured.
///
/// Non-GitHub hosts (such as `dawn.wine`, `umu.openwinecomponents.org`,
/// `githubusercontent.com`, or plain `http://` URLs) never receive the token.
pub fn attach_github_auth(req: reqwest::RequestBuilder, url: &str) -> reqwest::RequestBuilder {
    if !is_github(url) {
        return req;
    }
    attach_bearer_header(req, active_token().as_deref())
}

pub(super) fn attach_bearer_header(
    req: reqwest::RequestBuilder,
    token: Option<&str>,
) -> reqwest::RequestBuilder {
    let Some(token) = token.map(str::trim).filter(|t| !t.is_empty()) else {
        return req;
    };
    let Ok(mut value) = HeaderValue::from_str(&format!("Bearer {token}")) else {
        return req;
    };
    value.set_sensitive(true);
    req.header(AUTHORIZATION, value)
}

#[cfg(test)]
pub(super) fn is_loopback_http(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "http" && matches!(parsed.host_str(), Some("127.0.0.1" | "localhost"))
}

#[derive(Deserialize)]
struct RateLimitBody {
    resources: RateLimitResources,
}

#[derive(Deserialize)]
struct RateLimitResources {
    core: Budget,
}

/// Verify the currently active GitHub API token (stored or `GITHUB_TOKEN`)
/// against `https://api.github.com/rate_limit` strictly on demand.
pub async fn test_github_token() -> Result<TokenQuota> {
    test_github_token_with(None).await
}

/// Like [`test_github_token`], optionally testing `override_token` (for
/// example, a freshly pasted token in Settings before saving) instead of the
/// currently active token.
pub async fn test_github_token_with(override_token: Option<&str>) -> Result<TokenQuota> {
    test_github_token_at(GITHUB_RATE_LIMIT_URL, override_token).await
}

async fn test_github_token_at(endpoint: &str, override_token: Option<&str>) -> Result<TokenQuota> {
    let candidate = match override_token.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(validate_token(raw)?),
        None => match active_token() {
            Some(raw) => Some(validate_token(&raw)?),
            None => None,
        },
    };
    let authenticated = candidate.is_some();

    let mut req = crate::http::client()
        .get(endpoint)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    #[cfg(test)]
    let allow_auth = is_github(endpoint) || is_loopback_http(endpoint);
    #[cfg(not(test))]
    let allow_auth = is_github(endpoint);
    if allow_auth {
        req = attach_bearer_header(req, candidate.as_deref());
    }

    let response = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("Could not reach GitHub to check the token")?;
    let status = response.status();
    let headers = response.headers().clone();
    let now = util::unix_now();

    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(anyhow::Error::new(InvalidToken));
    }
    if !status.is_success() {
        if let Some(limited) = refusal(status.as_u16(), &headers, now) {
            return Err(anyhow::Error::new(limited));
        }
        bail!("GitHub returned HTTP {}", status.as_u16());
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| e.without_url())
        .context("Could not read GitHub's rate-limit response")?;
    if bytes.len() > MAX_RATE_LIMIT_BYTES {
        bail!("GitHub's rate-limit response was unexpectedly large");
    }

    let budget = serde_json::from_slice::<RateLimitBody>(&bytes)
        .ok()
        .map(|b| b.resources.core)
        .or_else(|| budget_from_headers(&headers))
        .context("GitHub returned an unexpected rate-limit response")?;

    if override_token.is_none() && Paths::try_get().is_some() {
        update_state(|state| {
            state.github = Some(budget);
        });
    }

    Ok(TokenQuota {
        limit: budget.limit,
        remaining: budget.remaining,
        reset: budget.reset,
        authenticated,
    })
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]
mod tests {
    use super::*;
    use crate::github_releases::tests::{TestResp, spawn_server};
    use crate::github_releases::{CheckKind, CheckState, fetch_guarded_json_with, rate_limited};

    static TOKEN_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    struct TokenGuard {
        previous: Option<String>,
    }

    impl TokenGuard {
        fn set(token: Option<&str>) -> Self {
            let previous = API_TOKEN.read().clone();
            *API_TOKEN.write() = token
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            Self { previous }
        }
    }

    impl Drop for TokenGuard {
        fn drop(&mut self) {
            *API_TOKEN.write() = self.previous.take();
        }
    }

    fn resp(status: u16, body: impl Into<String>) -> TestResp {
        TestResp {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    #[test]
    fn is_github_strictly_matches_https_api_host() {
        assert!(is_github("https://api.github.com/repos/a/b/releases"));
        assert!(is_github("https://api.github.com/rate_limit"));
        assert!(is_github("https://api.github.com:443/repos/a/b/releases"));
        assert!(!is_github("http://api.github.com/repos/a/b/releases"));
        assert!(!is_github("https://api.github.com:8443/repos/a/b/releases"));
        assert!(!is_github("https://user@api.github.com/repos/a/b/releases"));
        assert!(!is_github("https://api.github.com@evil.test/repos/a/b"));
        assert!(!is_github("https://api.github.com.evil.test/repos/a/b"));
        assert!(!is_github("https://github.com/o/r/releases.atom"));
        assert!(!is_github("https://objects.githubusercontent.com/asset"));
        assert!(!is_github("https://dawn.wine/api/v1/repos/a/b/releases"));
        assert!(!is_github("https://umu.openwinecomponents.org/umu_api.php"));
    }

    #[tokio::test]
    async fn attach_github_auth_never_leaks_to_non_github_hosts() {
        let _lock = TOKEN_TEST_LOCK.lock().await;
        let _guard = TokenGuard::set(Some("github_pat_secret_test_value"));
        let client = reqwest::Client::new();

        let allowed = attach_github_auth(
            client.get("https://api.github.com/repos/irori-app/irori/releases/latest"),
            "https://api.github.com/repos/irori-app/irori/releases/latest",
        )
        .build()
        .unwrap();
        let auth = allowed
            .headers()
            .get(AUTHORIZATION)
            .expect("api.github.com should receive Authorization header");
        assert_eq!(auth, "Bearer github_pat_secret_test_value");
        assert!(auth.is_sensitive());

        for non_github in [
            "https://dawn.wine/api/v1/repos/dawn-winery/dwproton/releases",
            "https://umu.openwinecomponents.org/umu_api.php?codename=123",
            "https://objects.githubusercontent.com/github-production-release-asset/foo",
            "https://github.com/GloriousEggroll/proton-ge-custom/releases.atom",
            "http://api.github.com/repos/a/b/releases",
            "https://api.github.com.evil.test/repos/a/b/releases",
            "https://api.github.com@evil.test/repos/a/b/releases",
        ] {
            assert!(
                !is_github(non_github),
                "{non_github} must not match is_github"
            );
            let req = attach_github_auth(client.get(non_github), non_github)
                .build()
                .unwrap();
            let leaked = req
                .headers()
                .get(AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.contains("github_pat_secret_test_value"));
            assert!(!leaked, "token must never leak to {non_github}");
        }
    }

    #[test]
    fn token_resolution_prefers_stored_over_env_and_validates_chars() {
        assert_eq!(
            resolve_token_with_env(Some("stored".into()), Some("env".into())).as_deref(),
            Some("stored")
        );
        assert_eq!(
            resolve_token_with_env(None, Some("env".into())).as_deref(),
            Some("env")
        );
        assert_eq!(resolve_token_with_env(None, None), None);

        assert_eq!(validate_token("  ghp_abc123  ").unwrap(), "ghp_abc123");
        assert!(validate_token("   ").is_err());
        assert!(validate_token("ghp_bad\nheader").is_err());
        assert!(validate_token("ghp_bad token").is_err());
    }

    #[tokio::test]
    async fn set_api_token_trims_clears_and_resets_persisted_budget() {
        let _lock = TOKEN_TEST_LOCK.lock().await;
        let _guard = TokenGuard::set(None);

        set_api_token(Some("  ghp_trimmed_123  ".into()));
        assert!(has_stored_token());
        assert_eq!(API_TOKEN.read().as_deref(), Some("ghp_trimmed_123"));

        set_api_token(Some("   ".into()));
        assert!(!has_stored_token());

        let dir = tempfile::tempdir().unwrap();
        let state_path = dir.path().join("github-release-checks.json");
        let mut state = CheckState {
            github: Some(Budget {
                limit: 60,
                remaining: 0,
                reset: util::unix_now() + 3600,
            }),
            ..Default::default()
        };
        state.feeds.insert("dxvk".into(), "fp-1".into());
        state.etags.insert("dxvk".into(), "\"etag-1\"".into());
        write_state_at(&state_path, &state);

        clear_budget_at(&state_path, None);
        let after = read_state_at(&state_path, None);
        assert_eq!(after.github, None);
        assert_eq!(after.feeds.get("dxvk").map(String::as_str), Some("fp-1"));
        assert_eq!(
            after.etags.get("dxvk").map(String::as_str),
            Some("\"etag-1\"")
        );
    }

    #[tokio::test]
    async fn fetch_guarded_json_surfaces_401_as_invalid_token_distinct_from_rate_limit() {
        let _lock = TOKEN_TEST_LOCK.lock().await;
        let _guard = TokenGuard::set(Some("ghp_bad_token"));
        let (base, server) = spawn_server(|_path, req| {
            assert!(
                req.to_ascii_lowercase()
                    .contains("authorization: bearer ghp_bad_token"),
                "expected Bearer token on GitHub loopback request"
            );
            resp(401, r#"{"message":"Bad credentials"}"#)
        })
        .await;

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let err = fetch_guarded_json_with(
            &format!("{base}/releases"),
            None,
            "test-401",
            false,
            CheckKind::Manual,
            &state,
            None,
            true,
        )
        .await
        .unwrap_err();
        assert!(invalid_token(&err), "expected InvalidToken, got {err:#}");
        assert!(rate_limited(&err).is_none());
        server.abort();
    }

    #[tokio::test]
    async fn test_github_token_checks_quota_and_rejects_401_against_loopback() {
        let _lock = TOKEN_TEST_LOCK.lock().await;
        let _guard = TokenGuard::set(Some("ghp_good_token"));
        let reset = util::unix_now() + 3600;

        let (base, server) = spawn_server(move |_path, req| {
            let lower = req.to_ascii_lowercase();
            if lower.contains("authorization: bearer ghp_good_token") {
                resp(
                    200,
                    format!(
                        r#"{{"resources":{{"core":{{"limit":5000,"remaining":4998,"reset":{reset}}}}}}}"#
                    ),
                )
            } else if lower.contains("authorization: bearer ghp_expired") {
                resp(401, r#"{"message":"Bad credentials"}"#)
            } else {
                resp(
                    200,
                    format!(
                        r#"{{"resources":{{"core":{{"limit":60,"remaining":58,"reset":{reset}}}}}}}"#
                    ),
                )
            }
        })
        .await;

        let endpoint = format!("{base}/rate_limit");
        let quota = test_github_token_at(&endpoint, None).await.unwrap();
        assert_eq!(
            quota,
            TokenQuota {
                limit: 5000,
                remaining: 4998,
                reset,
                authenticated: true,
            }
        );

        let err = test_github_token_at(&endpoint, Some("ghp_expired"))
            .await
            .unwrap_err();
        assert!(invalid_token(&err), "expected InvalidToken, got {err:#}");

        let bad_chars = test_github_token_at(&endpoint, Some("bad\ntoken"))
            .await
            .unwrap_err();
        assert!(!invalid_token(&bad_chars));

        *API_TOKEN.write() = None;
        let unauth = test_github_token_at(&endpoint, None).await.unwrap();
        assert_eq!(unauth.limit, 60);
        assert_eq!(unauth.remaining, 58);
        assert!(!unauth.authenticated);
        server.abort();
    }
}

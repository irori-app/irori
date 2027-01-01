//! Shared GitHub (and Forgejo) release-check rate-limit protection.
//!
//! GitHub allows 60 unauthenticated `api.github.com` requests per hour per IP,
//! shared with every other process on the host and devices behind the same NAT.
//! Callers across Irori (Wine/Proton manager, DXVK/VKD3D-Proton/DXVK-NVAPI,
//! emulator engine releases, OptiScaler/RenoDX, and app update checks) route
//! through this module so they:
//!
//! 1. Pre-check the uncounted Atom release feed (`releases.atom`) when cached
//!    data exists, skipping `api.github.com` entirely when nothing changed.
//! 2. Send `If-None-Match` with the saved `ETag` so `304 Not Modified` answers
//!    do not spend hourly API quota.
//! 3. Share one persisted `x-ratelimit-*` budget (`state/github-release-checks.json`,
//!    migrating from legacy `state/wine-release-checks.json`), keeping [`RESERVE`]
//!    calls free for manual user-triggered refreshes and installs.
//! 4. Surface a clean [`RateLimited`] error with the reset timestamp instead of
//!    raw `reqwest` 403/429 error URLs.

mod auth;
pub use auth::*;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};

use irori_core::{Paths, util};

use crate::json_store;

/// API calls automatic checks leave for the ones the user asks for.
pub const RESERVE: u32 = 10;

/// Feed entries the fingerprint covers: enough to see a new or edited
/// release, few enough that a long history doesn't matter.
const FINGERPRINT_ENTRIES: usize = 10;

/// Serializes read-modify-write updates to the shared rate-limit state file so
/// concurrent release checks never overwrite each other's budget or feed map.
static STATE_LOCK: Mutex<()> = Mutex::new(());

/// Number of active `api.github.com` requests currently in flight per state
/// file, used to prevent concurrent bursts from overshooting [`Budget::remaining`]
/// or [`RESERVE`] before the first response headers are persisted.
static IN_FLIGHT: Lazy<Mutex<BTreeMap<PathBuf, u32>>> = Lazy::new(Default::default);

struct GithubFlightGuard {
    key: PathBuf,
}

impl GithubFlightGuard {
    fn try_acquire(
        state_path: &Path,
        legacy_path: Option<&Path>,
        now: u64,
        check: CheckKind,
    ) -> Result<Self, RateLimited> {
        let _guard = STATE_LOCK.lock();
        let state = read_state_at(state_path, legacy_path);
        let mut inflight = IN_FLIGHT.lock();
        let active = inflight.get(state_path).copied().unwrap_or(0);
        let effective = state.github.map(|mut b| {
            b.remaining = b.remaining.saturating_sub(active);
            b
        });
        may_call_api(effective, now, check)?;
        let entry = inflight.entry(state_path.to_path_buf()).or_insert(0);
        *entry = entry.saturating_add(1);
        Ok(Self {
            key: state_path.to_path_buf(),
        })
    }
}

impl Drop for GithubFlightGuard {
    fn drop(&mut self) {
        let mut inflight = IN_FLIGHT.lock();
        if let Some(count) = inflight.get_mut(&self.key) {
            if *count <= 1 {
                inflight.remove(&self.key);
            } else {
                *count -= 1;
            }
        }
    }
}

/// Who asked for a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckKind {
    /// The user (Refresh, an install): may use the whole budget.
    Manual,
    /// Irori on its own (a page opening, the daily update check): keeps
    /// [`RESERVE`] calls.
    Automatic,
}

/// GitHub's API budget as its last answer gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    pub limit: u32,
    pub remaining: u32,
    /// Unix time the budget refills.
    pub reset: u64,
}

/// What the checks remember between runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckState {
    pub github: Option<Budget>,
    /// The release feed's fingerprint per source key when its list was last
    /// fetched.
    pub feeds: BTreeMap<String, String>,
    /// The last HTTP `ETag` per source key for conditional `If-None-Match`
    /// requests.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub etags: BTreeMap<String, String>,
}

/// GitHub refused a check, or would: its API budget is used up until
/// `reset` (unix time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited {
    pub reset: u64,
}

impl RateLimited {
    /// Whole minutes until the budget refills, at least one.
    pub fn minutes_left(&self, now: u64) -> u64 {
        self.reset.saturating_sub(now).div_ceil(60).max(1)
    }
}

impl fmt::Display for RateLimited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let minutes = self.minutes_left(util::unix_now());
        write!(
            f,
            "GitHub's limit for release checks is used up; it resets in {minutes} min"
        )
    }
}

impl std::error::Error for RateLimited {}

/// Outcome of a guarded GitHub/Forgejo release API request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardedFetch {
    /// The upstream release feed fingerprint or HTTP `ETag` (`304 Not Modified`)
    /// confirmed nothing changed since the cached payload was stored.
    Unchanged,
    /// A fresh response body was fetched from the API.
    Updated(String),
    /// The API returned HTTP 404 (for example, a repository with no published
    /// releases yet).
    NotFound,
}

/// The rate limit in `err`'s chain, if that is why it failed.
pub fn rate_limited(err: &anyhow::Error) -> Option<RateLimited> {
    err.chain()
        .find_map(|e| e.downcast_ref::<RateLimited>().copied())
}

/// Path to the shared persisted release-check state file.
pub fn state_file() -> PathBuf {
    Paths::get().state_dir().join("github-release-checks.json")
}

fn legacy_state_file() -> PathBuf {
    Paths::get().state_dir().join("wine-release-checks.json")
}

fn read_state_at(path: &Path, fallback: Option<&Path>) -> CheckState {
    if path.is_file() {
        return json_store::read_or_default(path);
    }
    if let Some(legacy) = fallback
        && legacy.is_file()
    {
        return json_store::read_or_default(legacy);
    }
    CheckState::default()
}

fn write_state_at(path: &Path, state: &CheckState) {
    if let Err(e) = json_store::write(path, state) {
        tracing::warn!("saving the release check state: {e:#}");
    }
}

/// Read the shared release-check state (migrating from the legacy Wine file if
/// the new file has not been written yet).
pub fn read_state() -> CheckState {
    let _guard = STATE_LOCK.lock();
    read_state_at(&state_file(), Some(&legacy_state_file()))
}

/// Persist the shared release-check state.
pub fn write_state(state: &CheckState) {
    let _guard = STATE_LOCK.lock();
    write_state_at(&state_file(), state);
}

/// Atomically read, update, and persist the shared release-check state.
pub fn update_state<R>(f: impl FnOnce(&mut CheckState) -> R) -> R {
    let _guard = STATE_LOCK.lock();
    let path = state_file();
    let legacy = legacy_state_file();
    let mut state = read_state_at(&path, Some(&legacy));
    let out = f(&mut state);
    write_state_at(&path, &state);
    out
}

fn update_state_at<R>(
    path: &Path,
    fallback: Option<&Path>,
    f: impl FnOnce(&mut CheckState) -> R,
) -> R {
    let _guard = STATE_LOCK.lock();
    let mut state = read_state_at(path, fallback);
    let out = f(&mut state);
    write_state_at(path, &state);
    out
}

/// When GitHub's budget is used up, the time it refills. No network.
pub fn exhausted_until(now: u64) -> Option<u64> {
    read_state()
        .github
        .filter(|b| b.remaining == 0 && b.reset > now)
        .map(|b| b.reset)
}

fn record_response_at(
    path: &Path,
    fallback: Option<&Path>,
    headers: &HeaderMap,
    status: u16,
    now: u64,
) -> Option<RateLimited> {
    let budget = budget_from_headers(headers);
    let refused = refusal(status, headers, now);
    if budget.is_some() || refused.is_some() {
        update_state_at(path, fallback, |state| {
            if let Some(b) = budget {
                state.github = Some(b);
            } else if let Some(limited) = refused {
                let limit = state.github.map_or(60, |b| b.limit);
                state.github = Some(Budget {
                    limit,
                    remaining: 0,
                    reset: limited.reset,
                });
            }
        });
    }
    refused
}

/// The Atom feed of a releases API address: GitHub's
/// `https://github.com/<owner>/<repo>/releases.atom`, or a Forgejo's
/// `https://<host>/<owner>/<repo>/releases.atom`.
///
/// Accepts `/releases`, `/releases/latest`, and `/releases/tags/<tag>` URLs.
pub fn feed_url(api_url: &str) -> Option<String> {
    static API: Lazy<Regex> = lazy_regex::lazy_regex!(
        r"^https://([^/]+)/(?:api/v1/)?repos/([^/?#]+)/([^/?#]+)/releases(?:/(?:latest|tags/[^/?#]+))?/?(?:\?.*)?$"
    );
    let c = API.captures(api_url)?;
    let host = match &c[1] {
        "api.github.com" => "github.com",
        other => other,
    };
    Some(format!("https://{host}/{}/{}/releases.atom", &c[2], &c[3]))
}

/// What identifies a feed's newest releases: the id and update time of its
/// first entries. A new release, or an edited one, changes it.
fn feed_fingerprint(xml: &str) -> Option<String> {
    static ENTRY: Lazy<Regex> = lazy_regex::lazy_regex!(r"(?s)<entry\b.*?</entry>");
    static ID: Lazy<Regex> = lazy_regex::lazy_regex!(r"(?s)<id>\s*(.*?)\s*</id>");
    static UPDATED: Lazy<Regex> = lazy_regex::lazy_regex!(r"(?s)<updated>\s*(.*?)\s*</updated>");
    if !xml.contains("<feed") {
        return None;
    }
    let parts: Vec<String> = ENTRY
        .find_iter(xml)
        .take(FINGERPRINT_ENTRIES)
        .map(|entry| {
            let entry = entry.as_str();
            let field = |re: &Regex| {
                re.captures(entry)
                    .map(|c| c[1].to_string())
                    .unwrap_or_default()
            };
            format!("{}@{}", field(&ID), field(&UPDATED))
        })
        .collect();
    // A feed without releases says nothing a list couldn't; ask the API.
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// GitHub's budget from an API answer's headers.
fn budget_from_headers(headers: &HeaderMap) -> Option<Budget> {
    let number =
        |name: &str| -> Option<u64> { headers.get(name)?.to_str().ok()?.trim().parse().ok() };
    Some(Budget {
        limit: u32::try_from(number("x-ratelimit-limit")?).ok()?,
        remaining: u32::try_from(number("x-ratelimit-remaining")?).ok()?,
        reset: number("x-ratelimit-reset")?,
    })
}

/// Whether a check may call GitHub's API with `budget` left at `now`. A
/// budget whose reset time has passed is full again.
fn may_call_api(budget: Option<Budget>, now: u64, check: CheckKind) -> Result<(), RateLimited> {
    let Some(b) = budget.filter(|b| b.reset > now) else {
        return Ok(());
    };
    let floor = match check {
        CheckKind::Manual => 1,
        CheckKind::Automatic => RESERVE,
    };
    if b.remaining < floor {
        return Err(RateLimited { reset: b.reset });
    }
    Ok(())
}

/// Whether a refused API call (`status`) was GitHub's rate limit: a 403 or
/// 429 with no calls left, or with a `retry-after` (its secondary limit).
pub fn refusal(status: u16, headers: &HeaderMap, now: u64) -> Option<RateLimited> {
    if status != 403 && status != 429 {
        return None;
    }
    let retry_after = headers
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    if let Some(secs) = retry_after {
        return Some(RateLimited { reset: now + secs });
    }
    budget_from_headers(headers)
        .filter(|b| b.remaining == 0)
        .map(|b| RateLimited {
            reset: b.reset.max(now),
        })
}

/// Check the Atom feed (when `has_cached` is true), enforce the shared GitHub
/// rate-limit budget, send conditional `If-None-Match`, and fetch JSON text
/// from `api_url`.
pub async fn fetch_guarded_json(
    api_url: &str,
    cache_key: &str,
    has_cached: bool,
    check: CheckKind,
) -> Result<GuardedFetch> {
    fetch_guarded_json_with(
        api_url,
        feed_url(api_url).as_deref(),
        cache_key,
        has_cached,
        check,
        &state_file(),
        Some(&legacy_state_file()),
        is_github(api_url),
    )
    .await
}

/// Like [`fetch_guarded_json`], with explicit feed URL, state path, and GitHub
/// flag so offline unit tests can exercise the full flow against a local server.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub async fn fetch_guarded_json_with(
    api_url: &str,
    feed_override: Option<&str>,
    cache_key: &str,
    has_cached: bool,
    check: CheckKind,
    state_path: &Path,
    legacy_path: Option<&Path>,
    treat_as_github: bool,
) -> Result<GuardedFetch> {
    let fingerprint = match feed_override {
        Some(feed) => match crate::http::client()
            .get(feed)
            .header("Accept", "application/atom+xml, application/xml, text/xml")
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                resp.text().await.ok().and_then(|x| feed_fingerprint(&x))
            }
            Ok(resp) => {
                tracing::debug!("{cache_key} release feed returned {}", resp.status());
                None
            }
            Err(e) => {
                tracing::debug!("{cache_key} release feed: {e:#}");
                None
            }
        },
        None => None,
    };

    let (saved_feed, saved_etag) = {
        let _guard = STATE_LOCK.lock();
        let state = read_state_at(state_path, legacy_path);
        (
            state.feeds.get(cache_key).cloned(),
            state.etags.get(cache_key).cloned(),
        )
    };

    if has_cached && fingerprint.is_some() && saved_feed == fingerprint {
        tracing::debug!("{cache_key}: release feed unchanged, no API call");
        return Ok(GuardedFetch::Unchanged);
    }

    let now = util::unix_now();
    let flight = if treat_as_github {
        Some(GithubFlightGuard::try_acquire(
            state_path,
            legacy_path,
            now,
            check,
        )?)
    } else {
        None
    };

    let mut req = auth::github_get(api_url, treat_as_github);
    if has_cached && let Some(etag) = saved_etag.as_deref() {
        req = req.header("If-None-Match", etag);
    }

    let response = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("could not reach release API for {cache_key}"))?;
    let status = response.status();
    if treat_as_github && status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(anyhow::Error::new(InvalidToken));
    }
    let new_etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let refused = treat_as_github
        .then(|| {
            record_response_at(
                state_path,
                legacy_path,
                response.headers(),
                status.as_u16(),
                now,
            )
        })
        .flatten();
    drop(flight);

    if status == reqwest::StatusCode::NOT_MODIFIED && has_cached {
        update_state_at(state_path, legacy_path, |state| {
            if let Some(f) = fingerprint {
                state.feeds.insert(cache_key.to_string(), f);
            }
            if let Some(etag) = new_etag {
                state.etags.insert(cache_key.to_string(), etag);
            }
        });
        return Ok(GuardedFetch::Unchanged);
    }

    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(GuardedFetch::NotFound);
    }

    if !status.is_success() {
        if let Some(limited) = refused {
            return Err(anyhow::Error::new(limited));
        }
        bail!("the server answered {status}");
    }

    let body = response
        .text()
        .await
        .with_context(|| format!("could not read release API response for {cache_key}"))?;

    update_state_at(state_path, legacy_path, |state| {
        if let Some(f) = fingerprint {
            state.feeds.insert(cache_key.to_string(), f);
        } else {
            state.feeds.remove(cache_key);
        }
        if let Some(etag) = new_etag {
            state.etags.insert(cache_key.to_string(), etag);
        }
    });

    Ok(GuardedFetch::Updated(body))
}

/// Default freshness window (24 h) for automatic cached release checks.
pub const RELEASE_CACHE_FRESH_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedReleaseBody {
    url: String,
    #[serde(default)]
    fetched_at: u64,
    body: String,
}

/// Parameters for [`fetch_cached_json`].
pub struct CachedReleaseRequest<'a> {
    pub api_url: &'a str,
    pub cache_key: &'a str,
    pub cache_path: &'a Path,
    pub state_path: &'a Path,
    pub check: CheckKind,
    pub treat_as_github: bool,
    pub fresh_secs: u64,
}

/// Fetch a GitHub/Forgejo release JSON payload with an on-disk TTL cache for
/// [`CheckKind::Automatic`] checks and Atom-feed + `If-None-Match` ETag
/// revalidation via [`fetch_guarded_json_with`]. Returns `Ok(None)` on HTTP 404.
pub async fn fetch_cached_json(req: CachedReleaseRequest<'_>) -> Result<Option<String>> {
    let now = util::unix_now();
    let cached = json_store::read::<CachedReleaseBody>(req.cache_path)
        .ok()
        .flatten()
        .filter(|c| c.url == req.api_url);

    if req.check == CheckKind::Automatic
        && let Some(entry) = cached.as_ref()
        && entry.fetched_at > 0
        && now.saturating_sub(entry.fetched_at) < req.fresh_secs
    {
        return Ok(Some(entry.body.clone()));
    }

    let feed = feed_url(req.api_url);
    match fetch_guarded_json_with(
        req.api_url,
        feed.as_deref(),
        req.cache_key,
        cached.is_some(),
        req.check,
        req.state_path,
        None,
        req.treat_as_github,
    )
    .await?
    {
        GuardedFetch::Updated(body) => {
            let entry = CachedReleaseBody {
                url: req.api_url.to_string(),
                fetched_at: now,
                body: body.clone(),
            };
            if let Err(e) = json_store::write(req.cache_path, &entry) {
                tracing::warn!("caching {} release metadata: {e:#}", req.cache_key);
            }
            Ok(Some(body))
        }
        GuardedFetch::Unchanged => {
            let Some(mut entry) = cached else {
                return Ok(None);
            };
            entry.fetched_at = now;
            if let Err(e) = json_store::write(req.cache_path, &entry) {
                tracing::warn!("updating {} release cache timestamp: {e:#}", req.cache_key);
            }
            Ok(Some(entry.body))
        }
        GuardedFetch::NotFound => Ok(None),
    }
}

/// Send a guarded GitHub API `GET` request (used by non-release endpoints such
/// as Git trees) enforcing the shared in-flight budget, attaching optional
/// token auth, and recording `x-ratelimit-*` headers.
pub async fn send_guarded_github_get(
    url: &str,
    etag: Option<&str>,
    timeout: std::time::Duration,
    check: CheckKind,
    treat_as_github: bool,
) -> Result<reqwest::Response> {
    let now = util::unix_now();
    let state_path = state_file();
    let legacy_path = legacy_state_file();
    let flight = if treat_as_github {
        Some(GithubFlightGuard::try_acquire(
            &state_path,
            Some(&legacy_path),
            now,
            check,
        )?)
    } else {
        None
    };

    let mut req = auth::github_get(url, treat_as_github)
        .header(reqwest::header::USER_AGENT, "Irori")
        .timeout(timeout);
    if let Some(tag) = etag {
        req = req.header(reqwest::header::IF_NONE_MATCH, tag);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("could not reach GitHub API")?;
    let status = resp.status();
    let refused = treat_as_github
        .then(|| {
            record_response_at(
                &state_path,
                Some(&legacy_path),
                resp.headers(),
                status.as_u16(),
                now,
            )
        })
        .flatten();
    drop(flight);

    if treat_as_github && status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(anyhow::Error::new(InvalidToken));
    }
    if let Some(limited) = refused {
        return Err(anyhow::Error::new(limited));
    }
    Ok(resp)
}

#[cfg(test)]
mod tests;

//! Nexus Mods: the public API v1 with the user's personal API key, and its
//! documented GraphQL API v2 (`/v2/graphql`) for finding a game's mods by
//! name, which v1 can't.
//!
//! Premium accounts may ask for download links directly. Free accounts get
//! one from the site's "Mod manager download" button: it opens an `nxm://`
//! link carrying a key and expiry for that one file ([`NxmLink`]), which
//! Irori receives through its link handler.
//!
//! The key is a secret: it travels only in the `apikey` header, never in
//! addresses, logs or errors.

pub mod collections;
mod detail;
pub use detail::{NexusModDetail, NexusRequirement, fetch_detail_graphql};

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use reqwest::StatusCode;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const API: &str = "https://api.nexusmods.com";

/// Minimum spacing between live Nexus Mods API calls to avoid burst limits.
const MIN_REQUEST_GAP: Duration = Duration::from_millis(200);
/// Default cooldown (seconds) when Nexus returns 429 or zero remaining quota
/// without a `Retry-After` header.
const DEFAULT_COOLDOWN_SECS: u64 = 60;
const MAX_COOLDOWN_SECS: u64 = 3600;

static REQUEST_PACING: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
static COOLDOWN_UNTIL: AtomicU64 = AtomicU64::new(0);

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Inspect a Nexus Mods HTTP response for rate-limit exhaustion (`429` or
/// `x-rl-hourly-remaining: 0` / `x-rl-daily-remaining: 0`) and return the
/// cooldown duration in seconds when a cooldown should be entered.
fn parse_rate_limit_delay(status: StatusCode, headers: &HeaderMap) -> Option<u64> {
    let exhausted = ["x-rl-hourly-remaining", "x-rl-daily-remaining"]
        .iter()
        .any(|k| headers.get(*k).and_then(|v| v.to_str().ok()).map(str::trim) == Some("0"));
    if status != StatusCode::TOO_MANY_REQUESTS && !exhausted {
        return None;
    }
    let delay = headers
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_COOLDOWN_SECS)
        .clamp(1, MAX_COOLDOWN_SECS);
    Some(delay)
}

pub(super) async fn before_nexus_request(is_live_api: bool) -> Result<()> {
    if !is_live_api {
        return Ok(());
    }
    let now = unix_now_secs();
    let until = COOLDOWN_UNTIL.load(Ordering::Relaxed);
    if until > now {
        let wait = until - now;
        bail!("Nexus Mods rate limit active; try again in {wait}s");
    }
    let mut guard = REQUEST_PACING.lock().await;
    if let Some(last) = *guard {
        let remain = MIN_REQUEST_GAP.saturating_sub(last.elapsed());
        if !remain.is_zero() {
            tokio::time::sleep(remain).await;
        }
    }
    *guard = Some(Instant::now());
    Ok(())
}

pub(super) fn observe_nexus_response(is_live_api: bool, status: StatusCode, headers: &HeaderMap) {
    if !is_live_api {
        return;
    }
    if let Some(delay) = parse_rate_limit_delay(status, headers) {
        let until = unix_now_secs().saturating_add(delay);
        COOLDOWN_UNTIL.fetch_max(until, Ordering::Relaxed);
    }
}

/// The user's API key. `Debug` never prints it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiKey(pub String);

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(…)")
    }
}

/// The signed-in account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NexusUser {
    pub name: String,
    pub is_premium: bool,
}

/// A `nxm://<game>/mods/<mod>/files/<file>?key=…&expires=…` link.
#[derive(Clone, PartialEq, Eq)]
pub struct NxmLink {
    pub domain: String,
    pub mod_id: u64,
    pub file_id: u64,
    /// Present for free accounts; one download of this file.
    pub key: Option<String>,
    pub expires: Option<u64>,
}

impl fmt::Debug for NxmLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NxmLink")
            .field("domain", &self.domain)
            .field("mod_id", &self.mod_id)
            .field("file_id", &self.file_id)
            .field("key", &self.key.as_ref().map(|_| "…"))
            .field("expires", &self.expires)
            .finish()
    }
}

impl NxmLink {
    pub fn parse(link: &str) -> Option<Self> {
        let url = url::Url::parse(link.trim()).ok()?;
        if url.scheme() != "nxm" {
            return None;
        }
        let domain = url.host_str()?.to_ascii_lowercase();
        if !is_domain(&domain) {
            return None;
        }
        let parts: Vec<&str> = url.path().trim_matches('/').split('/').collect();
        let [mods, mod_id, files, file_id] = parts.as_slice() else {
            return None;
        };
        if *mods != "mods" || *files != "files" {
            return None;
        }
        let mut key = None;
        let mut expires = None;
        for (k, v) in url.query_pairs() {
            match k.as_ref() {
                "key" => key = Some(v.into_owned()),
                "expires" => expires = v.parse().ok(),
                _ => {}
            }
        }
        Some(Self {
            domain,
            mod_id: mod_id.parse().ok()?,
            file_id: file_id.parse().ok()?,
            key,
            expires,
        })
    }
}

/// A game's id on Nexus (`skyrimspecialedition`): letters, digits, `-`.
pub fn is_domain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `https://www.nexusmods.com/<game>/mods/<id>` (any query or tab) →
/// (game, mod id).
pub fn parse_mod_url(text: &str) -> Option<(String, u64)> {
    let url = url::Url::parse(text.trim()).ok()?;
    let host = url.host_str()?;
    if host != "nexusmods.com" && !host.ends_with(".nexusmods.com") {
        return None;
    }
    let mut parts = url.path().trim_matches('/').split('/');
    let domain = parts.next()?.to_ascii_lowercase();
    (parts.next()? == "mods").then_some(())?;
    let id = parts.next()?.parse().ok()?;
    is_domain(&domain).then_some((domain, id))
}

/// A mod's details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInfo {
    pub name: String,
    pub summary: String,
    pub version: String,
    pub author: String,
    pub picture: Option<String>,
}

/// One downloadable file of a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModFile {
    pub file_id: u64,
    pub name: String,
    pub version: String,
    /// `MAIN`, `OPTIONAL`, `UPDATE`, `MISCELLANEOUS`, `OLD_VERSION`…
    pub category: String,
    pub size_bytes: u64,
    pub file_name: String,
    pub uploaded: i64,
}

impl ModFile {
    /// Old and archived files are listed last and not offered by default.
    pub fn is_current(&self) -> bool {
        !matches!(
            self.category.as_str(),
            "OLD_VERSION" | "ARCHIVED" | "REMOVED"
        )
    }
}

/// A mod found by [`Client::search`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSummary {
    pub mod_id: u64,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub version: String,
    pub downloads: u64,
    pub endorsements: u64,
    pub thumbnail: Option<String>,
    pub category: Option<String>,
    pub updated_at: Option<String>,
}

/// One page of [`Client::search`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPage {
    pub mods: Vec<ModSummary>,
    pub total: u64,
}

/// Mods per search page.
pub const SEARCH_PAGE: u32 = 20;

const SEARCH_QUERY: &str = "query IroriSearch($filter: ModsFilter, $sort: [ModsSort!], $offset: Int, $count: Int) { \
     mods(filter: $filter, sort: $sort, offset: $offset, count: $count) { \
     totalCount nodes { game { id domainName } modId name summary author version downloads endorsements thumbnailUrl updatedAt modCategory { name } adultContent } } }";

const GAMES_QUERY: &str = "query IroriGames($name: String!) { \
     games(filter: { name: [{ value: $name, op: WILDCARD }] }, count: 10) { \
     nodes { name domainName } } }";

static DOMAIN_CACHE: OnceLock<RwLock<HashMap<String, Option<String>>>> = OnceLock::new();

fn domain_cache() -> &'static RwLock<HashMap<String, Option<String>>> {
    DOMAIN_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn fold_alnum(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn trailing_digits(s: &str) -> &str {
    let prefix = s.trim_end_matches(|c: char| c.is_ascii_digit());
    s.strip_prefix(prefix).unwrap_or_default()
}

/// Extract the best matching Nexus `domainName` from a GraphQL `games` answer.
fn parse_game_domain(v: &Value, target_title: &str) -> Option<String> {
    let nodes = v.pointer("/data/games/nodes").and_then(Value::as_array)?;
    let target_folded = fold_alnum(target_title);
    if target_folded.is_empty() {
        return None;
    }
    let target_digits = trailing_digits(&target_folded);
    let mut best: Option<(u32, String)> = None;
    for node in nodes {
        let Some(domain) = node
            .get("domainName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|d| is_domain(d))
        else {
            continue;
        };
        let name = node.get("name").and_then(Value::as_str).unwrap_or(domain);
        let folded = fold_alnum(name);
        if folded.is_empty() {
            continue;
        }
        let score = if folded == target_folded || domain == target_folded {
            400
        } else if target_digits == trailing_digits(&folded)
            && (folded.starts_with(&target_folded) || target_folded.starts_with(&folded))
        {
            let min_len = folded.len().min(target_folded.len());
            let max_len = folded.len().max(target_folded.len());
            if min_len * 100 / max_len >= 65 {
                250
            } else {
                continue;
            }
        } else if target_digits == trailing_digits(&folded)
            && (folded.contains(&target_folded) || target_folded.contains(&folded))
            && target_folded.len() >= 6
        {
            150
        } else {
            continue;
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, domain.to_string()));
        }
    }
    best.map(|(_, d)| d)
}

/// Name variants to look up a store title on Nexus Mods, best match first.
fn domain_candidates(title: &str) -> Vec<String> {
    let mut candidates = crate::gamebanana::title_candidates(title);
    // Also try hyphen-to-space variant (e.g. "Middle-earth: Shadow of War" -> "Middle Earth: Shadow of War").
    let extra: Vec<String> = candidates
        .iter()
        .filter(|c| c.contains('-'))
        .map(|c| c.replace('-', " "))
        .collect();
    // Stores often prefix a series name that Nexus leaves out
    // ("The Elder Scrolls V: Skyrim Special Edition" -> "Skyrim Special Edition").
    let without_series: Vec<String> = candidates
        .iter()
        .filter_map(|c| c.split_once(':'))
        .map(|(_, rest)| rest.trim().to_string())
        .filter(|rest| rest.len() >= 5)
        .collect();
    for e in extra.into_iter().chain(without_series) {
        if !candidates.iter().any(|c| c.eq_ignore_ascii_case(&e)) {
            candidates.push(e);
        }
    }
    candidates
}

/// Resolve a game's real Nexus Mods `domainName` (e.g. `FINAL FANTASY VII REMAKE INTERGRADE`
/// -> `finalfantasy7remake`, `Crimson Desert Enhanced` -> `crimsondesert`) using the public
/// GraphQL API v2 (no API key required). Live results are cached in memory per title.
pub async fn resolve_game_domain(base: &str, title: &str) -> Result<Option<String>> {
    let base = base.trim_end_matches('/');
    let live = base == API;
    let cache_key = fold_alnum(title);
    if cache_key.is_empty() {
        return Ok(None);
    }
    if live
        && let Ok(guard) = domain_cache().read()
        && let Some(hit) = guard.get(&cache_key)
    {
        return Ok(hit.clone());
    }

    let candidates = domain_candidates(title);

    let mut resolved = None;
    for cand in &candidates {
        before_nexus_request(live).await?;
        let resp = irori_core_io::http::client()
            .post(format!("{base}/v2/graphql"))
            .header("Application-Name", "Irori")
            .header("Application-Version", env!("CARGO_PKG_VERSION"))
            .json(&serde_json::json!({
                "query": GAMES_QUERY,
                "variables": { "name": cand },
            }))
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("Nexus Mods could not be reached: {}", e.without_url()))?;
        let status = resp.status();
        observe_nexus_response(live, status, resp.headers());
        if !status.is_success() {
            continue;
        }
        if let Ok(v) =
            crate::net::read_json_bounded::<Value>(resp, crate::net::MAX_API_BYTES, "Nexus Mods")
                .await
            && let Some(dom) = parse_game_domain(&v, cand)
        {
            resolved = Some(dom);
            break;
        }
    }

    if live && let Ok(mut guard) = domain_cache().write() {
        if guard.len() >= 512 {
            guard.clear();
        }
        guard.insert(cache_key, resolved.clone());
    }
    Ok(resolved)
}

/// Public or authenticated GraphQL API v2 mod search for `domain`.
/// Works without an API key (Nexus GraphQL v2 allows public read queries),
/// and sends `apikey` when the user has signed in.
pub async fn search_graphql(
    base: &str,
    key: Option<&ApiKey>,
    domain: &str,
    query: &str,
    offset: u32,
) -> Result<SearchPage> {
    search_graphql_sorted(
        base,
        key,
        domain,
        query,
        crate::provider::ModSort::Endorsements,
        offset,
    )
    .await
}

/// Public or authenticated GraphQL API v2 mod search with explicit [`crate::provider::ModSort`].
pub async fn search_graphql_sorted(
    base: &str,
    key: Option<&ApiKey>,
    domain: &str,
    query: &str,
    sort: crate::provider::ModSort,
    offset: u32,
) -> Result<SearchPage> {
    check_domain(domain)?;
    let base = base.trim_end_matches('/');
    let live = base == API;
    before_nexus_request(live).await?;
    let mut req = irori_core_io::http::client()
        .post(format!("{base}/v2/graphql"))
        .header("Application-Name", "Irori")
        .header("Application-Version", env!("CARGO_PKG_VERSION"))
        .json(&search_request_sorted(domain, query, sort, offset));
    if let Some(k) = key {
        req = req.header("apikey", &k.0);
    }
    let response = req
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("Nexus Mods could not be reached: {}", e.without_url()))?;
    let status = response.status();
    observe_nexus_response(live, status, response.headers());
    match status.as_u16() {
        200..=299 => {}
        401 => bail!("Nexus Mods refused the API key"),
        429 => bail!("Nexus Mods' hourly limit is reached; try again later"),
        _ => bail!("Nexus Mods answered {status}"),
    }
    let v: Value =
        crate::net::read_json_bounded(response, crate::net::MAX_API_BYTES, "Nexus Mods").await?;
    detail::game_id_from_result(domain, &v, live);
    parse_search(&v)
}

/// The GraphQL request for a game's mods whose name holds `query`, from `offset`.
#[cfg(test)]
pub(crate) fn search_request(domain: &str, query: &str, offset: u32) -> Value {
    search_request_sorted(
        domain,
        query,
        crate::provider::ModSort::Endorsements,
        offset,
    )
}

pub(crate) fn search_request_sorted(
    domain: &str,
    query: &str,
    sort: crate::provider::ModSort,
    offset: u32,
) -> Value {
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut filter = serde_json::json!({
        "gameDomainName": [{ "value": domain, "op": "EQUALS" }],
    });
    if !words.is_empty() {
        let text: String = words
            .join(" ")
            .chars()
            .filter(|c| !matches!(c, '*' | '?'))
            .take(100)
            .collect();
        filter["filter"] = serde_json::json!([{
            "op": "OR",
            "name": [{ "value": text, "op": "WILDCARD" }],
            "description": [{ "value": text, "op": "MATCHES" }],
        }]);
    }
    let sort_json = match sort {
        crate::provider::ModSort::Downloads => {
            serde_json::json!([{ "downloads": { "direction": "DESC" } }])
        }
        crate::provider::ModSort::Updated => {
            serde_json::json!([{ "updatedAt": { "direction": "DESC" } }])
        }
        crate::provider::ModSort::Popular | crate::provider::ModSort::Endorsements => {
            serde_json::json!([{ "endorsements": { "direction": "DESC" } }])
        }
    };
    serde_json::json!({
        "query": SEARCH_QUERY,
        "variables": {
            "filter": filter,
            "sort": sort_json,
            "offset": offset,
            "count": SEARCH_PAGE,
        },
    })
}

/// A GraphQL answer to [`search_request`]. Mods for adults are left out.
pub(crate) fn parse_search(v: &Value) -> Result<SearchPage> {
    if let Some(message) = v
        .get("errors")
        .and_then(Value::as_array)
        .and_then(|e| e.first())
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
    {
        bail!("Nexus Mods couldn't search: {message}");
    }
    let page = v
        .pointer("/data/mods")
        .context("Nexus Mods' search answer was not understood")?;
    let s = |m: &Value, k: &str| {
        m.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let n = |m: &Value, k: &str| {
        m.get(k)
            .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
            .unwrap_or(0)
    };
    let mods = page
        .get("nodes")
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .filter(|m| m.get("adultContent").and_then(Value::as_bool) != Some(true))
                .filter_map(|m| {
                    Some(ModSummary {
                        mod_id: m.get("modId").and_then(Value::as_u64)?,
                        name: s(m, "name"),
                        summary: s(m, "summary"),
                        author: s(m, "author"),
                        version: s(m, "version"),
                        downloads: n(m, "downloads"),
                        endorsements: n(m, "endorsements"),
                        thumbnail: m
                            .get("thumbnailUrl")
                            .and_then(Value::as_str)
                            .filter(|u| u.starts_with("https://"))
                            .map(str::to_string),
                        category: m
                            .pointer("/modCategory/name")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                            .map(str::to_string),
                        updated_at: m
                            .get("updatedAt")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                            .map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(SearchPage {
        mods,
        total: page.get("totalCount").and_then(Value::as_u64).unwrap_or(0),
    })
}

/// Calls the API with one key.
#[derive(Debug, Clone)]
pub struct Client {
    base: String,
    key: ApiKey,
}

impl Client {
    pub fn new(key: ApiKey) -> Self {
        Self::with_base(API, key)
    }

    pub fn with_base(base: &str, key: ApiKey) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            key,
        }
    }

    async fn get(&self, path: &str) -> Result<Value> {
        let live = self.base == API;
        before_nexus_request(live).await?;
        let response = irori_core_io::http::client()
            .get(format!("{}{path}", self.base))
            .header("apikey", &self.key.0)
            .header("Application-Name", "Irori")
            .header("Application-Version", env!("CARGO_PKG_VERSION"))
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("Nexus Mods could not be reached: {}", e.without_url()))?;
        let status = response.status();
        observe_nexus_response(live, status, response.headers());
        match status.as_u16() {
            200..=299 => {}
            401 => bail!("Nexus Mods refused the API key"),
            403 => bail!(
                "Nexus Mods only gives this download to Premium members; use “Mod manager download” on the mod's page instead"
            ),
            404 => bail!("Nexus Mods doesn't have this mod or file"),
            410 => {
                bail!("the download link from Nexus Mods has expired; start it again on the site")
            }
            429 => bail!("Nexus Mods' hourly limit is reached; try again later"),
            _ => bail!("Nexus Mods answered {status}"),
        }
        crate::net::read_json_bounded(response, crate::net::MAX_API_BYTES, "Nexus Mods").await
    }

    pub async fn validate(&self) -> Result<NexusUser> {
        let v = self.get("/v1/users/validate.json").await?;
        Ok(NexusUser {
            name: v
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            is_premium: v.get("is_premium").and_then(Value::as_bool) == Some(true),
        })
    }

    /// A page of the game's mods whose name holds `query`, through the
    /// GraphQL API v2.
    pub async fn search(&self, domain: &str, query: &str, offset: u32) -> Result<SearchPage> {
        search_graphql(&self.base, Some(&self.key), domain, query, offset).await
    }

    pub async fn search_sorted(
        &self,
        domain: &str,
        query: &str,
        sort: crate::provider::ModSort,
        offset: u32,
    ) -> Result<SearchPage> {
        search_graphql_sorted(&self.base, Some(&self.key), domain, query, sort, offset).await
    }

    pub async fn mod_info(&self, domain: &str, mod_id: u64) -> Result<ModInfo> {
        check_domain(domain)?;
        let v = self
            .get(&format!("/v1/games/{domain}/mods/{mod_id}.json"))
            .await?;
        Ok(parse_mod_info(&v))
    }

    pub async fn files(&self, domain: &str, mod_id: u64) -> Result<Vec<ModFile>> {
        check_domain(domain)?;
        let v = self
            .get(&format!("/v1/games/{domain}/mods/{mod_id}/files.json"))
            .await?;
        Ok(parse_files(&v))
    }

    /// Where to download a file from. Free accounts need the key and expiry
    /// of an `nxm://` link.
    pub async fn download_url(&self, link: &NxmLink) -> Result<String> {
        check_domain(&link.domain)?;
        let mut path = format!(
            "/v1/games/{}/mods/{}/files/{}/download_link.json",
            link.domain, link.mod_id, link.file_id
        );
        if let (Some(key), Some(expires)) = (&link.key, link.expires) {
            let query: String = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("key", key)
                .append_pair("expires", &expires.to_string())
                .finish();
            path = format!("{path}?{query}");
        }
        let v = self.get(&path).await?;
        v.as_array()
            .and_then(|mirrors| mirrors.first())
            .and_then(|m| m.get("URI"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .context("Nexus Mods offered no download for this file")
    }
}

pub(super) fn check_domain(domain: &str) -> Result<()> {
    if !is_domain(domain) {
        bail!("“{domain}” is not a Nexus Mods game");
    }
    Ok(())
}

fn parse_mod_info(v: &Value) -> ModInfo {
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    ModInfo {
        name: s("name"),
        summary: s("summary"),
        version: s("version"),
        author: s("author"),
        picture: v
            .get("picture_url")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

fn parse_files(v: &Value) -> Vec<ModFile> {
    let mut files: Vec<ModFile> = v
        .get("files")
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .filter_map(|f| {
                    let s = |k: &str| {
                        f.get(k)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string()
                    };
                    Some(ModFile {
                        file_id: f.get("file_id").and_then(Value::as_u64)?,
                        name: s("name"),
                        version: s("version"),
                        category: s("category_name"),
                        size_bytes: f
                            .get("size_in_bytes")
                            .and_then(Value::as_u64)
                            .or_else(|| f.get("size_kb").and_then(Value::as_u64).map(|k| k * 1024))
                            .unwrap_or(0),
                        file_name: s("file_name"),
                        uploaded: f
                            .get("uploaded_timestamp")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    // Current files first, newest first.
    irori_core::util::sort_by_key(&mut files, |f| {
        (!f.is_current(), std::cmp::Reverse(f.uploaded))
    });
    files
}

#[cfg(test)]
mod tests;

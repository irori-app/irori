//! Keyless last-resort localized description fallback from Wikipedia REST v1.
//!
//! Searches English Wikipedia strictly for pages whose short description ends
//! with `video game` (eliminating non-game articles), checks release year
//! slack (`+-1` year when known), and resolves the lead summary in the user's
//! interface language via `langlinks` before falling back to English.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{ExtraInfo, Runner};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::Instant;

use crate::{title_match, util};

pub const DEFAULT_EN_BASE: &str = "https://en.wikipedia.org";
pub const SOURCE_NAME: &str = "Wikipedia";

const REQUEST_GAP: Duration = Duration::from_millis(500);
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BODY_BYTES: usize = 512 * 1024;
const FOUND_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
const MISSING_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

/// Overridable Wikipedia base URLs for offline tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub en_base: String,
    /// Optional override for localized wikis (tests); in production
    /// `https://{lang}.wikipedia.org` is constructed from validated 2-3 letter codes.
    pub localized_base: Option<String>,
    pub pace: Duration,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            en_base: DEFAULT_EN_BASE.to_owned(),
            localized_base: None,
            pace: REQUEST_GAP,
        }
    }
}

/// Which game to look up on Wikipedia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub runner: Runner,
    pub app_name: String,
    pub title: String,
    pub release_year: Option<u32>,
    /// UI language code (e.g. `"pt_BR"`, `"en"`, `"ja"`).
    pub language: String,
}

/// Localized lead summary extracted from Wikipedia.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WikiSummary {
    pub title: String,
    pub description: String,
    pub year: Option<u32>,
}

/// Shared paced Wikipedia client.
pub struct Client {
    endpoints: Endpoints,
    pace: tokio::sync::Mutex<Option<Instant>>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        Self::with_endpoints(Endpoints::default())
    }

    pub fn with_endpoints(endpoints: Endpoints) -> Self {
        Self {
            endpoints,
            pace: tokio::sync::Mutex::new(None),
        }
    }

    async fn get_json(&self, url: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        irori_core::net::ensure_online()?;
        if !self.endpoints.pace.is_zero() {
            let mut next = self.pace.lock().await;
            let now = Instant::now();
            let start = next.map_or(now, |n| n.max(now));
            tokio::time::sleep_until(start).await;
            *next = Some(start + self.endpoints.pace);
        }
        let resp = irori_core::http::client()
            .get(url)
            .query(query)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Could not reach Wikipedia")?;
        let status = resp.status().as_u16();
        if status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&status) {
            bail!("Wikipedia returned HTTP {status}");
        }
        let bytes = util::read_bounded_bytes(resp, MAX_BODY_BYTES, "Wikipedia").await?;
        let val = serde_json::from_slice(&bytes).context("Wikipedia returned unexpected JSON")?;
        Ok(Some(val))
    }

    fn site_for(&self, lang: &str) -> Option<String> {
        if lang == "en" {
            return Some(self.endpoints.en_base.trim_end_matches('/').to_owned());
        }
        if let Some(ref custom) = self.endpoints.localized_base {
            return Some(format!("{}/{lang}", custom.trim_end_matches('/')));
        }
        let valid = (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase());
        valid.then(|| format!("https://{lang}.wikipedia.org"))
    }

    async fn fetch_summary(&self, site: &str, page_key: &str) -> Result<Option<Value>> {
        let encoded = util::encode_component(&page_key.replace(' ', "_"));
        let url = format!("{site}/api/rest_v1/page/summary/{encoded}");
        let Some(page) = self.get_json(&url, &[]).await? else {
            return Ok(None);
        };
        let is_standard = page.get("type").and_then(Value::as_str) == Some("standard");
        Ok(is_standard.then_some(page))
    }

    async fn localized_title(&self, en_key: &str, lang: &str) -> Result<Option<String>> {
        let url = format!("{}/w/api.php", self.endpoints.en_base.trim_end_matches('/'));
        let Some(body) = self
            .get_json(
                &url,
                &[
                    ("action", "query"),
                    ("titles", en_key),
                    ("prop", "langlinks"),
                    ("lllang", lang),
                    ("format", "json"),
                    ("formatversion", "2"),
                ],
            )
            .await?
        else {
            return Ok(None);
        };
        let title = body
            .pointer("/query/pages/0/langlinks/0/title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        Ok(title)
    }

    async fn resolve(
        &self,
        title: &str,
        year: Option<u32>,
        lang: &str,
    ) -> Result<Option<WikiSummary>> {
        let en = self.endpoints.en_base.trim_end_matches('/');
        let Some(search) = self
            .get_json(
                &format!("{en}/w/rest.php/v1/search/title"),
                &[("q", title.trim()), ("limit", "10")],
            )
            .await?
        else {
            return Ok(None);
        };

        let mut picked: Option<(String, Option<u32>)> = None;
        for page in search
            .get("pages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let desc = page
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !is_video_game(desc) {
                continue;
            }
            let raw_title = page.get("title").and_then(Value::as_str).unwrap_or("");
            let key = page.get("key").and_then(Value::as_str).unwrap_or("");
            if key.is_empty() {
                continue;
            }
            let page_year = year_of(desc);
            if !title_match::same_game(title, year, &strip_disambiguation(raw_title), page_year) {
                continue;
            }
            picked = Some((key.to_owned(), page_year));
            break;
        }

        let Some((en_key, _)) = picked else {
            return Ok(None);
        };
        let Some(english) = self.fetch_summary(en, &en_key).await? else {
            return Ok(None);
        };
        let en_desc = english
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !is_video_game(en_desc) {
            return Ok(None);
        }

        let mut extract = english
            .get("extract")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        if lang != "en"
            && let Some(local_site) = self.site_for(lang)
            && let Ok(Some(local_title)) = self.localized_title(&en_key, lang).await
            && let Ok(Some(local_page)) = self.fetch_summary(&local_site, &local_title).await
            && let Some(local_extract) = local_page
                .get("extract")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            extract = local_extract.to_owned();
        }
        if extract.is_empty() {
            return Ok(None);
        }
        let shown = strip_disambiguation(
            english
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(title),
        );
        Ok(Some(WikiSummary {
            title: shown,
            description: extract,
            year: year_of(en_desc),
        }))
    }

    /// Resolve a localized Wikipedia lead summary for a title directly (on demand).
    pub async fn summary_for_title(
        &self,
        title: &str,
        year: Option<u32>,
        language: &str,
    ) -> Result<Option<WikiSummary>> {
        let q = title.trim();
        if q.is_empty() {
            return Ok(None);
        }
        let lang = normalize_lang(language);
        self.resolve(q, year, &lang).await
    }
}

/// Normalize `"pt_BR"` -> `"pt"`, `"zh_Hans"` -> `"zh"`, defaulting to `"en"`.
pub fn normalize_lang(raw: &str) -> String {
    let base = raw
        .split(['-', '_'])
        .next()
        .unwrap_or("en")
        .trim()
        .to_ascii_lowercase();
    if (2..=3).contains(&base.len()) && base.bytes().all(|b| b.is_ascii_lowercase()) {
        base
    } else {
        "en".into()
    }
}

fn is_video_game(short_desc: &str) -> bool {
    lazy_regex::lazy_regex!(r"(?i)\bvideo game$").is_match(short_desc.trim())
}

fn year_of(short_desc: &str) -> Option<u32> {
    let cap =
        lazy_regex::lazy_regex!(r"(?i)^(\d{4})\b.*video game$").captures(short_desc.trim())?;
    cap.get(1)?.as_str().parse().ok()
}

fn strip_disambiguation(title: &str) -> String {
    lazy_regex::lazy_regex!(r"(?i)\s*\((?:\d{4}\s+)?(?:video\s+)?game\)$")
        .replace(title.trim(), "")
        .trim()
        .to_owned()
}

/// Disk cache folder for Wikipedia summaries.
pub fn cache_dir() -> PathBuf {
    util::cache_dir("wikipedia")
}

fn cache_file(dir: &Path, lookup: &Lookup, lang: &str) -> PathBuf {
    dir.join(format!(
        "{}-{}-{lang}.json",
        lookup.runner.id(),
        irori_core::paths::sanitize(&lookup.app_name)
    ))
}

/// Forget the cached Wikipedia summary for `lookup`.
pub async fn forget(dir: &Path, lookup: &Lookup) {
    let lang = normalize_lang(&lookup.language);
    let path = cache_file(dir, lookup, &lang);
    if let Err(e) = tokio::fs::remove_file(&path).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("forgetting Wikipedia answer: {e}");
    }
}

/// Resolve a localized Wikipedia lead summary (cached 30d hit / 7d miss).
pub async fn summary_for(
    client: &Client,
    dir: &Path,
    lookup: &Lookup,
) -> Result<Option<WikiSummary>> {
    if lookup.title.trim().is_empty() {
        return Ok(None);
    }
    let lang = normalize_lang(&lookup.language);
    let path = cache_file(dir, lookup, &lang);
    if let Some((found, age)) = util::cache_read_entry::<Option<WikiSummary>>(&path).await {
        let ttl = if found.is_some() {
            FOUND_TTL
        } else {
            MISSING_TTL
        };
        if age <= ttl {
            return Ok(found);
        }
    }
    let found = client
        .resolve(&lookup.title, lookup.release_year, &lang)
        .await?;
    if let Err(e) = util::cache_write(&path, &found).await {
        tracing::warn!("caching Wikipedia answer: {e:#}");
    }
    Ok(found)
}

/// Fill missing description (and fallback year) on `info` from Wikipedia.
pub fn fill_extra(info: &mut ExtraInfo, summary: &WikiSummary) -> bool {
    let empty = |s: &Option<String>| s.as_deref().is_none_or(|v| v.trim().is_empty());
    let mut filled = false;
    if empty(&info.description) && empty(&info.short_description) && !summary.description.is_empty()
    {
        info.description = Some(summary.description.clone());
        filled = true;
    }
    if empty(&info.release_date)
        && let Some(year) = summary.year
    {
        info.release_date = Some(year.to_string());
        filled = true;
    }
    if filled {
        info.note_source(SOURCE_NAME);
    }
    filled
}

#[cfg(test)]
mod tests {
    use irori_depot::test_server::{Resp, TestServer};

    use super::*;

    #[tokio::test]
    async fn resolves_localized_portuguese_summary_and_rejects_non_games() {
        let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
            "/en/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({
                "pages": [
                    {"key": "Portal", "title": "Portal", "description": "Opening in a wall"},
                    {"key": "Portal_2", "title": "Portal 2", "description": "2011 video game"}
                ]
            })),
            "/en/api/rest_v1/page/summary/Portal_2" => Resp::json(serde_json::json!({
                "type": "standard",
                "title": "Portal 2",
                "description": "2011 video game",
                "extract": "Portal 2 is a 2011 puzzle-platform game."
            })),
            "/en/w/api.php" => Resp::json(serde_json::json!({
                "query": {
                    "pages": [{"langlinks": [{"lang": "pt", "title": "Portal 2"}]}]
                }
            })),
            "/local/pt/api/rest_v1/page/summary/Portal_2" => Resp::json(serde_json::json!({
                "type": "standard",
                "title": "Portal 2",
                "extract": "Portal 2 é um jogo eletrônico de quebra-cabeça de 2011."
            })),
            _ => Resp::status(404),
        });
        let dir = tempfile::tempdir().unwrap();
        let client = Client::with_endpoints(Endpoints {
            en_base: server.url("/en"),
            localized_base: Some(server.url("/local")),
            pace: Duration::ZERO,
        });
        let lookup = Lookup {
            runner: Runner::Sideload,
            app_name: "p2".into(),
            title: "Portal 2".into(),
            release_year: Some(2011),
            language: "pt_BR".into(),
        };

        let found = summary_for(&client, dir.path(), &lookup)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.year, Some(2011));
        assert!(found.description.contains("quebra-cabeça"));

        let mut extra = ExtraInfo::default();
        assert!(fill_extra(&mut extra, &found));
        assert_eq!(extra.details_from.as_deref(), Some("Wikipedia"));
    }

    #[tokio::test]
    async fn ignores_articles_with_mismatched_release_year() {
        let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
            "/en/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({
                "pages": [
                    {"key": "Doom_(1993_video_game)", "title": "Doom (1993 video game)", "description": "1993 video game"}
                ]
            })),
            _ => Resp::status(404),
        });
        let dir = tempfile::tempdir().unwrap();
        let client = Client::with_endpoints(Endpoints {
            en_base: server.url("/en"),
            localized_base: None,
            pace: Duration::ZERO,
        });
        let lookup = Lookup {
            runner: Runner::Sideload,
            app_name: "doom2016".into(),
            title: "Doom".into(),
            release_year: Some(2016),
            language: "en".into(),
        };
        assert!(
            summary_for(&client, dir.path(), &lookup)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn falls_back_to_english_when_localized_is_disambiguation_and_caches() {
        let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
            "/en/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({
                "pages": [{"key": "Hades_(video_game)", "title": "Hades (video game)", "description": "2020 video game"}]
            })),
            "/en/w/api.php" => Resp::json(serde_json::json!({
                "query": {"pages": [{"langlinks": [{"lang": "pt", "title": "Hades"}]}]}
            })),
            "/loc/pt/api/rest_v1/page/summary/Hades" => Resp::json(serde_json::json!({
                "type": "disambiguation",
                "extract": "Hades may refer to..."
            })),
            "/en/api/rest_v1/page/summary/Hades_(video_game)" => Resp::json(serde_json::json!({
                "type": "standard",
                "title": "Hades (video game)",
                "description": "2020 video game",
                "extract": "Hades is a roguelike video game."
            })),
            _ => Resp::status(404),
        });
        let dir = tempfile::tempdir().unwrap();
        let client = Client::with_endpoints(Endpoints {
            en_base: server.url("/en"),
            localized_base: Some(server.url("/loc")),
            pace: Duration::ZERO,
        });
        let lookup = Lookup {
            runner: Runner::Sideload,
            app_name: "hades".into(),
            title: "Hades".into(),
            release_year: Some(2020),
            language: "pt_BR".into(),
        };
        let found = summary_for(&client, dir.path(), &lookup)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.description, "Hades is a roguelike video game.");
        let hits = server.requests().len();
        assert!(
            summary_for(&client, dir.path(), &lookup)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(server.requests().len(), hits);
        forget(dir.path(), &lookup).await;
        assert!(
            summary_for(&client, dir.path(), &lookup)
                .await
                .unwrap()
                .is_some()
        );
        assert!(server.requests().len() > hits);
    }
}

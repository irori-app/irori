// SPDX-License-Identifier: GPL-3.0-or-later
//! Async web account client for `https://account.battle.net/api/`.
//!
//! Uses caller-supplied session cookies and an injected [`reqwest::Client`].
//! Never connects to Blizzard's private `bgs` login server, never logs cookies
//! or tokens, and returns [`Error::SessionExpired`] strictly on HTTP 401/403 or
//! an explicit login redirect (never on timeouts, DNS failures, or 5xx).

use std::fmt;

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, COOKIE, LOCATION};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use crate::classic::{self, CdKey, Classic};
use crate::compat;
use crate::error::{Error, Result};
use crate::http::read_bounded;

mod cookies;
mod sso;

pub use cookies::is_account_cookie_domain;
use cookies::{build_cookie_header, unix_now};
pub use sso::{SSO_URL, sso_url_for_token};

/// Default Battle.net web account base URL.
pub const DEFAULT_ACCOUNT_BASE_URL: &str = "https://account.battle.net";

/// Official Battle.net web sign-in entry point (opened in `irori-sign-in`).
pub const LOGIN_AUTHORIZE_URL: &str =
    "https://account.battle.net/oauth2/authorization/account-settings";

/// Maximum JSON response size from `account.battle.net` endpoints (4 MiB).
const ACCOUNT_JSON_LIMIT: u64 = 4 * 1024 * 1024;

/// A web session cookie captured by `irori-sign-in` and stored in `irori-secrets`.
///
/// `Debug` redacts [`Self::value`] so session secrets cannot leak into logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCookie {
    pub name: String,
    pub value: String,
    #[serde(default = "default_cookie_domain")]
    pub domain: String,
    #[serde(default = "default_cookie_path")]
    pub path: String,
    #[serde(default = "default_true")]
    pub secure: bool,
    #[serde(default = "default_true", alias = "httpOnly")]
    pub http_only: bool,
    #[serde(default)]
    pub expires: Option<i64>,
}

fn default_cookie_domain() -> String {
    "account.battle.net".to_owned()
}

fn default_cookie_path() -> String {
    "/".to_owned()
}

fn default_true() -> bool {
    true
}

impl fmt::Debug for SessionCookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionCookie")
            .field("name", &self.name)
            .field("value", &"<redacted>")
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("secure", &self.secure)
            .field("http_only", &self.http_only)
            .field("expires", &self.expires)
            .finish()
    }
}

impl SessionCookie {
    /// Parse cookies from a JSON payload emitted by `irori-sign-in --battlenet-account`.
    ///
    /// Accepts a JSON array of [`SessionCookie`], an object `{"cookies": [...]}`,
    /// or a flat `{"COOKIE_NAME": "cookie_value"}` map.
    pub fn parse_json_payload(raw: &str) -> Result<Vec<Self>> {
        let value: Value =
            serde_json::from_str(raw).map_err(|err| redact_json_error("session cookies", &err))?;
        if value.is_array() {
            return serde_json::from_value(value)
                .map_err(|err| redact_json_error("session cookies", &err));
        }
        if let Some(obj) = value.as_object() {
            if let Some(arr) = obj.get("cookies").filter(|v| v.is_array()) {
                return serde_json::from_value(arr.clone())
                    .map_err(|err| redact_json_error("session cookies", &err));
            }
            let mut out = Vec::new();
            for (name, val) in obj {
                if let Some(secret) = val.as_str()
                    && !name.is_empty()
                    && !secret.is_empty()
                {
                    out.push(Self {
                        name: name.clone(),
                        value: secret.to_owned(),
                        domain: default_cookie_domain(),
                        path: default_cookie_path(),
                        secure: true,
                        http_only: true,
                        expires: None,
                    });
                }
            }
            if !out.is_empty() {
                return Ok(out);
            }
        }
        Err(Error::format(
            "session cookies",
            "expected JSON array or cookie map",
        ))
    }
}

/// Response from `GET /api/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionState {
    pub authenticated: bool,
    pub account_id: Option<u64>,
}

/// Account profile summary from `GET /api/overview`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountOverview {
    pub account_id: Option<u64>,
    pub battle_tag: Option<String>,
    pub region: Option<String>,
}

/// Game license / account entry from `GET /api/games-and-subs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameAccount {
    pub title_id: Option<u32>,
    /// Decoded FourCC program code (e.g. `"WoW"`, `"Fen"`, `"WTCG"`).
    pub program_code: Option<String>,
    /// Mapped NGDP product code (e.g. `"wow"`, `"fenris"`, `"hsb"`).
    pub product_code: Option<String>,
    pub name: Option<String>,
    pub status: Option<String>,
    pub region: Option<String>,
    pub account_name: Option<String>,
    pub account_id: Option<u64>,
    pub region_id: Option<u64>,
}

/// Classic game entry from `GET /api/classic-games`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassicGame {
    pub name: String,
    pub product_code: Option<String>,
}

/// Combined snapshot of an authenticated Battle.net web account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountLibrary {
    pub overview: AccountOverview,
    pub game_accounts: Vec<GameAccount>,
    pub classic_games: Vec<ClassicGame>,
}

/// Async client for Battle.net web account endpoints.
#[derive(Clone)]
pub struct AccountClient {
    client: reqwest::Client,
    base_url: String,
}

impl AccountClient {
    /// Create a client targeting `https://account.battle.net`.
    pub fn new(client: reqwest::Client) -> Self {
        Self::with_base(client, DEFAULT_ACCOUNT_BASE_URL)
    }

    /// Create a client targeting a custom base URL (for offline tests).
    pub fn with_base(client: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
        }
    }

    /// Check whether `cookies` represent an authenticated session via `GET /api/`.
    ///
    /// Returns [`Error::SessionExpired`] on HTTP 401/403 or login redirect,
    /// `Ok(SessionState { authenticated: false, .. })` if 200 reports unauthenticated,
    /// and [`Error::Http`] on transport errors or 5xx.
    pub async fn check_session(&self, cookies: &[SessionCookie]) -> Result<SessionState> {
        let url = format!("{}/api/", self.base_url);
        let value = self.get_json(&url, cookies, "session check").await?;
        let obj = value
            .as_object()
            .ok_or_else(|| Error::format("session check", "response is not a JSON object"))?;
        let authenticated = obj
            .get("authenticated")
            .and_then(Value::as_bool)
            .ok_or_else(|| Error::format("session check", "missing boolean `authenticated`"))?;
        Ok(SessionState {
            authenticated,
            account_id: obj.get("accountId").and_then(as_u64),
        })
    }

    /// Fetch BattleTag, account ID, and region from `GET /api/overview`.
    pub async fn overview(&self, cookies: &[SessionCookie]) -> Result<AccountOverview> {
        let url = format!("{}/api/overview", self.base_url);
        let value = self.get_json(&url, cookies, "account overview").await?;
        Ok(parse_overview(&value))
    }

    /// Fetch modern game accounts and licenses from `GET /api/games-and-subs`.
    pub async fn games_and_subs(&self, cookies: &[SessionCookie]) -> Result<Vec<GameAccount>> {
        let url = format!("{}/api/games-and-subs", self.base_url);
        let value = self.get_json(&url, cookies, "games-and-subs").await?;
        parse_game_accounts(&value)
    }

    /// Fetch classic Battle.net titles from `GET /api/classic-games`.
    pub async fn classic_games(&self, cookies: &[SessionCookie]) -> Result<Vec<ClassicGame>> {
        let url = format!("{}/api/classic-games", self.base_url);
        let value = self.get_json(&url, cookies, "classic-games").await?;
        Ok(parse_classic_games(&value))
    }

    /// Fetch the CD key for a classic title (`d2` or `d2lod`) on demand from
    /// `GET /api/classic-games`, strictly in memory without caching or logging.
    pub async fn classic_cd_key(
        &self,
        cookies: &[SessionCookie],
        classic: &Classic,
    ) -> Result<Option<CdKey>> {
        let url = format!("{}/api/classic-games", self.base_url);
        let value = self.get_json(&url, cookies, "classic-games").await?;
        Ok(parse_classic_cd_key(&value, classic))
    }

    /// Verify the session and fetch overview + games-and-subs + classic-games.
    ///
    /// Fails with [`Error::SessionExpired`] if `/api/` reports `authenticated == false`
    /// or any required endpoint rejects the session with 401/403/login redirect.
    /// `overview` and `classic_games` degrade gracefully on non-auth errors so
    /// owned modern titles still load.
    pub async fn fetch_library(&self, cookies: &[SessionCookie]) -> Result<AccountLibrary> {
        let state = self.check_session(cookies).await?;
        if !state.authenticated {
            return Err(Error::SessionExpired);
        }

        let mut overview = match self.overview(cookies).await {
            Ok(ov) => ov,
            Err(Error::SessionExpired) => return Err(Error::SessionExpired),
            Err(err) => {
                tracing::warn!("Battle.net overview unavailable: {err}");
                AccountOverview::default()
            }
        };
        if overview.account_id.is_none() {
            overview.account_id = state.account_id;
        }

        let game_accounts = self.games_and_subs(cookies).await?;

        let classic_games = match self.classic_games(cookies).await {
            Ok(list) => list,
            Err(Error::SessionExpired) => return Err(Error::SessionExpired),
            Err(err) => {
                tracing::warn!("Battle.net classic-games unavailable: {err}");
                Vec::new()
            }
        };

        Ok(AccountLibrary {
            overview,
            game_accounts,
            classic_games,
        })
    }

    async fn get_json(
        &self,
        url: &str,
        cookies: &[SessionCookie],
        context: &'static str,
    ) -> Result<Value> {
        let parsed_url =
            Url::parse(url).map_err(|err| Error::format(context, format!("invalid URL: {err}")))?;
        let mut req = self
            .client
            .get(parsed_url.clone())
            .header(ACCEPT, "application/json");
        if let Some(header) = build_cookie_header(&parsed_url, cookies, unix_now()) {
            req = req.header(COOKIE, header);
        }

        let resp = req
            .send()
            .await
            .map_err(|err| Error::from_reqwest(context, err))?;
        let status = resp.status();

        // Explicit auth rejection or login redirect -> SessionExpired.
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(Error::SessionExpired);
        }
        if status.is_redirection() {
            let location = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            if is_login_redirect(location) {
                return Err(Error::SessionExpired);
            }
            return Err(Error::Http {
                context,
                status: Some(status.as_u16()),
                message: format!("unexpected redirect HTTP {}", status.as_u16()),
            });
        }
        if is_login_redirect(resp.url().as_str()) {
            return Err(Error::SessionExpired);
        }
        if !status.is_success() {
            return Err(Error::Http {
                context,
                status: Some(status.as_u16()),
                message: format!("HTTP status {}", status.as_u16()),
            });
        }

        let is_json = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_none_or(|ct| ct.to_ascii_lowercase().contains("json"));
        let bytes = read_bounded(resp, ACCOUNT_JSON_LIMIT, context, None).await?;
        if !is_json {
            return Err(Error::format(
                context,
                "server returned non-JSON content type",
            ));
        }
        serde_json::from_slice(&bytes).map_err(|err| redact_json_error(context, &err))
    }
}

/// Format a `serde_json::Error` using only line/column so cookie values or
/// response body secrets (such as classic CD keys) can never be quoted.
fn redact_json_error(context: &'static str, err: &serde_json::Error) -> Error {
    Error::format(
        context,
        format!(
            "invalid JSON at line {}, column {}",
            err.line(),
            err.column()
        ),
    )
}

/// Whether `url_or_path` points to a Battle.net login or OAuth authorization flow.
fn is_login_redirect(url_or_path: &str) -> bool {
    let lower = url_or_path.to_ascii_lowercase();
    if let Ok(parsed) = Url::parse(&lower) {
        let path = parsed.path();
        if path.starts_with("/login") || path.starts_with("/oauth2/authorization") {
            return true;
        }
        if parsed.host_str() == Some("oauth.battle.net")
            && (path.starts_with("/authorize") || path.starts_with("/oauth"))
        {
            return true;
        }
        return false;
    }
    lower.starts_with("/login") || lower.starts_with("/oauth2/authorization")
}

/// Decode a big-endian FourCC `titleId` into an ASCII program code (e.g. `5730135` -> `"WoW"`).
pub fn decode_fourcc(title_id: u32) -> Option<String> {
    let bytes = title_id.to_be_bytes();
    let start = bytes.iter().position(|&b| b != 0)?;
    let slice = bytes.get(start..)?;
    slice
        .iter()
        .all(u8::is_ascii_alphanumeric)
        .then(|| slice.iter().map(|&b| char::from(b)).collect())
}

fn parse_overview(value: &Value) -> AccountOverview {
    AccountOverview {
        account_id: find_u64(value, "accountId"),
        battle_tag: find_string(value, "battleTag"),
        region: find_string(value, "region")
            .or_else(|| find_string(value, "country"))
            .or_else(|| find_string(value, "accountRegion")),
    }
}

fn parse_game_accounts(value: &Value) -> Result<Vec<GameAccount>> {
    let array = find_array(value, "gameAccounts")
        .ok_or_else(|| Error::format("games-and-subs", "missing `gameAccounts` array"))?;
    let mut out = Vec::new();
    for entry in array.iter().filter_map(Value::as_object) {
        let unique = entry.get("gameAccountUniqueId").and_then(Value::as_object);
        let title_id = entry
            .get("titleId")
            .and_then(as_u64)
            .and_then(|id| u32::try_from(id).ok());
        let program_code = title_id.and_then(decode_fourcc);
        let product_code = program_code
            .as_deref()
            .map(compat::product_for_program_code);
        let name = text(entry, "localizedGameName");
        if title_id.is_none() && name.is_none() {
            continue;
        }
        out.push(GameAccount {
            title_id,
            program_code,
            product_code,
            name,
            status: text(entry, "gameAccountStatus"),
            region: text(entry, "gameAccountRegion"),
            account_name: text(entry, "gameAccountName"),
            account_id: unique
                .and_then(|u| u.get("gameAccountId"))
                .or_else(|| entry.get("gameAccountId"))
                .and_then(as_u64),
            region_id: unique
                .and_then(|u| u.get("gameServiceRegionId"))
                .and_then(as_u64),
        });
    }
    Ok(out)
}

fn parse_classic_games(value: &Value) -> Vec<ClassicGame> {
    find_array(value, "classicGames")
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(|entry| {
            let name = text(entry, "localizedGameName")?;
            let product_code = classic_name_to_product(&name).map(str::to_owned);
            Some(ClassicGame { name, product_code })
        })
        .collect()
}

fn classic_name_to_product(name: &str) -> Option<&'static str> {
    if let Some(found) = classic::named(name) {
        return Some(found.product);
    }
    let lower = name
        .replace(['\u{ae}', '\u{2122}', '\u{a9}', '\u{a0}'], " ")
        .to_ascii_lowercase();
    if lower.contains("warcraft iii") {
        Some("w3")
    } else if lower.contains("starcraft") {
        Some("s1")
    } else if lower.contains("diablo")
        && !lower.contains("diablo ii")
        && !lower.contains("diablo 2")
        && !lower.contains("diablo iii")
        && !lower.contains("diablo iv")
        && !lower.contains("resurrected")
    {
        Some("drtl")
    } else {
        None
    }
}

fn parse_classic_cd_key(value: &Value, target: &Classic) -> Option<CdKey> {
    fn find_key(value: &Value) -> Option<CdKey> {
        match value {
            Value::String(text) => classic::cd_key(text),
            Value::Array(values) => values.iter().find_map(find_key),
            Value::Object(fields) => fields.values().find_map(find_key),
            _ => None,
        }
    }
    find_array(value, "classicGames")?
        .iter()
        .filter_map(Value::as_object)
        .filter(|entry| {
            text(entry, "localizedGameName").and_then(|name| classic::named(&name)) == Some(target)
        })
        .find_map(|entry| {
            ["cdKeys", "cdKey"]
                .iter()
                .find_map(|field| find_key(entry.get(*field)?))
        })
}

fn find_array<'a>(value: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    let obj = value.as_object()?;
    if let Some(Value::Array(arr)) = obj.get(key) {
        return Some(arr);
    }
    obj.values().find_map(|inner| {
        inner
            .as_object()
            .and_then(|map| map.get(key))
            .and_then(Value::as_array)
    })
}

fn find_string(value: &Value, key: &str) -> Option<String> {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(s)) = map.get(key) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            }
            map.values().find_map(|v| find_string(v, key))
        }
        Value::Array(arr) => arr.iter().find_map(|v| find_string(v, key)),
        _ => None,
    }
}

fn find_u64(value: &Value, key: &str) -> Option<u64> {
    match value {
        Value::Object(map) => {
            if let Some(found) = map.get(key).and_then(as_u64) {
                return Some(found);
            }
            map.values().find_map(|v| find_u64(v, key))
        }
        Value::Array(arr) => arr.iter().find_map(|v| find_u64(v, key)),
        _ => None,
    }
}

fn text(map: &Map<String, Value>, key: &str) -> Option<String> {
    match map.get(key)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn as_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_cookie_debug_redacts_secret_value() {
        let cookie = SessionCookie {
            name: "BA-tassadar".to_owned(),
            value: "SUPER-SECRET-TOKEN".to_owned(),
            domain: ".battle.net".to_owned(),
            path: "/".to_owned(),
            secure: true,
            http_only: true,
            expires: None,
        };
        let rendered = format!("{cookie:?}");
        assert!(rendered.contains("BA-tassadar"));
        assert!(rendered.contains("<redacted>"));
        assert!(!rendered.contains("SUPER-SECRET-TOKEN"));
    }

    #[test]
    fn parses_cookie_json_payload_shapes() {
        let arr = r#"[{"name":"JSESSIONID","value":"abc","domain":"account.battle.net","httpOnly":true}]"#;
        let parsed = SessionCookie::parse_json_payload(arr).expect("array");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "JSESSIONID");
        assert!(parsed[0].http_only);

        let wrapped = r#"{"cookies":[{"name":"A","value":"1"}]}"#;
        assert_eq!(
            SessionCookie::parse_json_payload(wrapped)
                .expect("wrapped")
                .len(),
            1
        );

        let flat = r#"{"SESSION":"xyz","BA-tassadar":"tok"}"#;
        assert_eq!(
            SessionCookie::parse_json_payload(flat).expect("flat").len(),
            2
        );

        // Malformed cookie JSON never quotes secret values in error messages.
        let bad = r#"[{"name":"SESSION","value":"SUPER-SECRET-999","secure":"not-a-bool"}]"#;
        let err = SessionCookie::parse_json_payload(bad)
            .expect_err("type error")
            .to_string();
        assert!(!err.contains("SUPER-SECRET-999"), "{err}");
        assert!(!err.contains("not-a-bool"), "{err}");
    }

    #[test]
    fn login_redirect_matches_oauth_authorize_and_login_paths() {
        assert!(is_login_redirect("/login/en/"));
        assert!(is_login_redirect("/oauth2/authorization/account-settings"));
        assert!(is_login_redirect(
            "https://us.account.battle.net/login/en/?ref=x"
        ));
        assert!(is_login_redirect(
            "https://oauth.battle.net/authorize?client_id=account-settings"
        ));
        assert!(!is_login_redirect("https://account.battle.net/overview"));
        assert!(!is_login_redirect("https://evil.example/authorize"));
    }

    #[test]
    fn decodes_fourcc_title_ids() {
        assert_eq!(decode_fourcc(5_730_135).as_deref(), Some("WoW"));
        assert_eq!(decode_fourcc(22_323).as_deref(), Some("W3"));
        assert_eq!(decode_fourcc(0x0046_656e).as_deref(), Some("Fen"));
        assert_eq!(decode_fourcc(0), None);
        assert_eq!(decode_fourcc(0x5700_0033), None);
    }

    #[test]
    fn parses_classic_games_and_cd_keys_without_caching_keys() {
        let d2_key = "2468BCDFGHJKMNPRTVWXZ24678";
        let lod_key = "8642BCDFGHJKMNPRTVWXZ24678";
        let payload = serde_json::json!({
            "classicGames": [
                {
                    "localizedGameName": "Diablo\u{ae}\u{a0}II: Lord of Destruction\u{ae}",
                    "cdKeys": [{"key": lod_key}]
                },
                {
                    "localizedGameName": "Diablo\u{ae}\u{a0}II",
                    "cdKeys": ["ignored", d2_key]
                },
                {
                    "localizedGameName": "Diablo\u{ae}\u{a0}II: Resurrected\u{2122}",
                    "cdKeys": [d2_key]
                },
                {
                    "localizedGameName": "디아블로 II",
                    "cdKey": d2_key
                }
            ]
        });

        let games = parse_classic_games(&payload);
        assert_eq!(games.len(), 4);
        assert_eq!(games[0].product_code.as_deref(), Some("d2lod"));
        assert_eq!(games[1].product_code.as_deref(), Some("d2"));
        assert_eq!(games[2].product_code, None);
        assert_eq!(games[3].product_code.as_deref(), Some("d2"));

        // Serialized ClassicGame / AccountLibrary never retains CD keys.
        let serialized = serde_json::to_string(&games).expect("serialize");
        assert!(!serialized.contains(d2_key));
        assert!(!serialized.contains(lod_key));

        let d2 = classic::find("d2").expect("d2");
        let d2lod = classic::find("d2lod").expect("d2lod");
        let found_d2 = parse_classic_cd_key(&payload, d2).expect("d2 key");
        let found_lod = parse_classic_cd_key(&payload, d2lod).expect("lod key");
        assert_eq!(found_d2.reveal(), d2_key);
        assert_eq!(found_lod.reveal(), lod_key);
        assert!(!format!("{found_d2:?}").contains("2468"));
        assert!(!format!("{found_lod:?}").contains("8642"));
    }

    #[tokio::test]
    async fn classic_cd_key_fetches_on_demand_from_http_endpoint() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio::net::TcpListener;

        let d2_key = "2468BCDFGHJKMNPRTVWXZ24678";
        let body = serde_json::json!({
            "classicGames": [
                {
                    "localizedGameName": "Diablo\u{ae}\u{a0}II",
                    "cdKeys": [d2_key]
                }
            ]
        })
        .to_string();

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    if stream.read(&mut buf).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("client");
        let account = AccountClient::with_base(client, format!("http://{addr}"));
        let d2 = classic::find("d2").expect("d2");
        let d2lod = classic::find("d2lod").expect("d2lod");

        let found = account
            .classic_cd_key(&[], d2)
            .await
            .expect("d2 key fetch")
            .expect("d2 key present");
        assert_eq!(found.reveal(), d2_key);
        assert_eq!(
            account
                .classic_cd_key(&[], d2lod)
                .await
                .expect("d2lod fetch"),
            None
        );
        handle.abort();
    }
}

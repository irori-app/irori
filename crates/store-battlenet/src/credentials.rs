// SPDX-License-Identifier: GPL-3.0-or-later
//! Battle.net web session cookie and opt-in `ST` auto-login token parsing,
//! error classification, and encrypted credential storage.
//!
//! Credentials are persisted exclusively through [`irori_secrets`] in the
//! store's `auth.json` file (encrypted with the OS keyring key on Windows,
//! macOS, and Linux). Cookie values and `ST` tokens are never formatted into
//! `Debug` output or tracing logs, and `reqwest` errors always have URLs
//! stripped via [`reqwest::Error::without_url`].

use std::fmt;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_battlenet_api::Error as ApiError;
use irori_battlenet_api::account::{SessionCookie, is_account_cookie_domain};
use irori_battlenet_api::game_token::{GameToken, extract_st_token};
use irori_core::{Runner, SessionExpired};
use serde::{Deserialize, Serialize};

/// Saved Battle.net account identity, web session cookies, and optional opt-in
/// `ST` auto-login token.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthRecord {
    pub account_id: String,
    pub display_name: String,
    pub region: String,
    pub cookies: Vec<SessionCookie>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub st_token: Option<String>,
}

impl AuthRecord {
    /// Return the validated `ST` token if present and well-formed.
    pub fn parsed_st_token(&self) -> Option<GameToken> {
        self.st_token.as_deref().and_then(GameToken::parse)
    }

    /// Whether a validated `ST` token is stored on this record.
    pub fn has_valid_st_token(&self) -> bool {
        self.parsed_st_token().is_some()
    }
}

impl fmt::Debug for AuthRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthRecord")
            .field("account_id", &self.account_id)
            .field("display_name", &self.display_name)
            .field("region", &self.region)
            .field("cookie_count", &self.cookies.len())
            .field("has_st_token", &self.st_token.is_some())
            .finish_non_exhaustive()
    }
}

/// Parsed credentials returned by `irori-sign-in --battlenet-account`,
/// `irori-sign-in --battlenet-services`, or manual browser paste.
#[derive(Clone, PartialEq, Eq)]
pub struct LoginPayload {
    pub cookies: Vec<SessionCookie>,
    pub st_token: Option<GameToken>,
}

impl fmt::Debug for LoginPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginPayload")
            .field("cookie_count", &self.cookies.len())
            .field("has_st_token", &self.st_token.is_some())
            .finish_non_exhaustive()
    }
}

/// Map an [`irori_battlenet_api::Error`] into an `anyhow::Error`, wrapping
/// ONLY explicit authentication rejection (`Error::SessionExpired`) in
/// [`SessionExpired`]. Timeouts, DNS failures, and HTTP 5xx errors never
/// produce `SessionExpired`.
pub fn map_api_error(err: ApiError) -> anyhow::Error {
    match err {
        ApiError::SessionExpired => anyhow::Error::new(SessionExpired::new(
            Runner::BattleNet,
            "Battle.net web session expired or was rejected. Sign in again.",
        )),
        other => anyhow::Error::new(other),
    }
}

/// Load saved Battle.net credentials exclusively through `irori-secrets`.
pub fn load_auth(path: &Path) -> Option<AuthRecord> {
    irori_secrets::load::<AuthRecord>(path)
        .filter(|a| !a.cookies.is_empty() || a.has_valid_st_token())
}

/// Persist Battle.net credentials exclusively through `irori-secrets`.
pub fn save_auth(path: &Path, auth: &AuthRecord) -> Result<()> {
    irori_secrets::write_json(path, auth).context("Could not save the Battle.net login")
}

/// Remove the encrypted credentials file on logout, ignoring missing files.
pub fn delete_auth(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("removing {}", path.display())),
    }
}

/// Parse Battle.net credentials from:
/// - `irori-sign-in --battlenet-services` JSON (`{"st_token":"...","cookies":[...]}`),
/// - `irori-sign-in --battlenet-account` JSON (`{"cookies":[...]}`),
/// - an outer `{"text":"..."}` envelope if pasted directly,
/// - a Battle.net redirect URL containing `?ST=<token>`,
/// - a bare validated `ST` token string,
/// - a JSON array of cookie objects (`[{"name":"...","value":"..."}]`),
/// - a flat JSON object (`{"SESSION":"..."}`), or
/// - a raw `Cookie` header (`SESSION=...; BA-tassadar=...`).
pub fn parse_login_input(input: &str) -> Result<LoginPayload> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("No Battle.net login credentials provided");
    }

    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return parse_json_payload(trimmed);
    }

    if let Some(st_token) = extract_st_token(trimmed) {
        return Ok(LoginPayload {
            cookies: Vec::new(),
            st_token: Some(st_token),
        });
    }

    if !trimmed.contains('=')
        && let Some(st_token) = GameToken::parse(trimmed)
    {
        return Ok(LoginPayload {
            cookies: Vec::new(),
            st_token: Some(st_token),
        });
    }

    let cookies = sanitize_cookies(parse_cookie_header(trimmed));
    if cookies.is_empty() {
        bail!(
            "No valid Battle.net session cookies found. Sign in through the sign-in window or paste a valid Battle.net cookie JSON."
        );
    }
    Ok(LoginPayload {
        cookies,
        st_token: None,
    })
}

/// Parse Battle.net session cookies from cookie-only inputs.
#[cfg(test)]
pub fn parse_cookie_input(input: &str) -> Result<Vec<SessionCookie>> {
    let payload = parse_login_input(input)?;
    if payload.cookies.is_empty() {
        bail!(
            "No valid Battle.net session cookies found. Sign in through the sign-in window or paste a valid Battle.net cookie JSON."
        );
    }
    Ok(payload.cookies)
}

/// Merge `incoming` Battle.net session cookies on top of `existing`, preserving
/// existing cookies that are not replaced by an incoming cookie with the same
/// `(name, domain, path)`.
pub fn merge_cookies(
    existing: &[SessionCookie],
    incoming: Vec<SessionCookie>,
) -> Vec<SessionCookie> {
    let mut combined = existing.to_vec();
    combined.extend(incoming);
    sanitize_cookies(combined)
}

fn parse_json_payload(trimmed: &str) -> Result<LoginPayload> {
    let val: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
        anyhow::anyhow!(
            "Invalid Battle.net sign-in JSON (line {}, column {})",
            e.line(),
            e.column()
        )
    })?;

    if let Some(inner) = val.get("text").and_then(serde_json::Value::as_str) {
        return parse_login_input(inner);
    }

    if let Some(obj) = val.as_object()
        && let Some(raw_st) = obj.get("st_token")
    {
        let raw_str = raw_st
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .context("Invalid Battle.net auto-login token in sign-in payload")?;
        let st_token = GameToken::parse(raw_str)
            .context("Invalid Battle.net auto-login token format in sign-in payload")?;
        let raw_cookies = match obj.get("cookies") {
            Some(cookies_val) => parse_optional_cookies_value(cookies_val)?,
            None => Vec::new(),
        };
        let cookies = sanitize_cookies(raw_cookies);
        return Ok(LoginPayload {
            cookies,
            st_token: Some(st_token),
        });
    }

    let raw = SessionCookie::parse_json_payload(trimmed)
        .map_err(|e| anyhow::anyhow!("Invalid Battle.net cookie JSON: {e}"))?;
    let cookies = sanitize_cookies(raw);
    if cookies.is_empty() {
        bail!(
            "No valid Battle.net session cookies found. Sign in through the sign-in window or paste a valid Battle.net cookie JSON."
        );
    }
    Ok(LoginPayload {
        cookies,
        st_token: None,
    })
}

fn parse_optional_cookies_value(val: &serde_json::Value) -> Result<Vec<SessionCookie>> {
    if val.is_null() {
        return Ok(Vec::new());
    }
    let serialized = serde_json::to_string(val).context("serializing Battle.net cookies")?;
    SessionCookie::parse_json_payload(&serialized)
        .map_err(|e| anyhow::anyhow!("Invalid Battle.net cookie JSON: {e}"))
}

fn parse_cookie_header(raw: &str) -> Vec<SessionCookie> {
    let stripped = raw
        .strip_prefix("Cookie:")
        .or_else(|| raw.strip_prefix("cookie:"))
        .unwrap_or(raw);
    let mut out = Vec::new();
    for part in stripped.split(';') {
        let Some((name, value)) = part.split_once('=') else {
            continue;
        };
        out.push(SessionCookie {
            name: name.trim().to_string(),
            value: value.trim().to_string(),
            domain: "account.battle.net".to_string(),
            path: "/".to_string(),
            secure: true,
            http_only: true,
            expires: None,
        });
    }
    out
}

fn sanitize_cookies(raw: Vec<SessionCookie>) -> Vec<SessionCookie> {
    let mut kept: Vec<SessionCookie> = Vec::new();
    for cookie in raw {
        let name = cookie.name.trim();
        let value = cookie.value.trim();
        let domain = if cookie.domain.trim().is_empty() {
            "account.battle.net"
        } else {
            cookie.domain.trim()
        };
        let path = if cookie.path.starts_with('/') {
            cookie.path.as_str()
        } else {
            "/"
        };
        if !is_valid_cookie_name(name)
            || !is_valid_cookie_value(value)
            || !is_account_cookie_domain(domain)
        {
            continue;
        }
        let domain_lower = domain.to_ascii_lowercase();
        kept.retain(|existing| {
            !(existing.name == name
                && existing.domain.eq_ignore_ascii_case(&domain_lower)
                && existing.path == path)
        });
        kept.push(SessionCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain_lower,
            path: path.to_string(),
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires: cookie.expires,
        });
    }
    kept
}

fn is_valid_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b';' | b'=' | b',' | b'"' | b'\\'))
}

fn is_valid_cookie_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 8192
        && value.bytes().all(|b| !b.is_ascii_control() && b != b';')
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456789";

    #[test]
    fn parses_signin_json_and_strips_untrusted_domains() {
        let input = r#"{
            "cookies": [
                {"name": "SESSION", "value": "tok1", "domain": "account.battle.net", "path": "/", "secure": true, "http_only": true},
                {"name": "SESSION", "value": "tok2", "domain": "ACCOUNT.BATTLE.NET", "path": "/", "secure": true, "http_only": true},
                {"name": "BA-tassadar", "value": "abc", "domain": ".battle.net", "path": "/", "secure": true, "http_only": true},
                {"name": "evil", "value": "nope", "domain": "evil.example", "path": "/", "secure": true, "http_only": true}
            ]
        }"#;
        let cookies = parse_cookie_input(input).expect("parse sign-in json");
        assert_eq!(cookies.len(), 2);
        assert_eq!(cookies[0].name, "SESSION");
        assert_eq!(cookies[0].value, "tok2");
        assert_eq!(cookies[1].name, "BA-tassadar");
    }

    #[test]
    fn parses_services_payloads_with_and_without_cookies_and_redirect_urls() {
        let with_cookies = serde_json::json!({
            "st_token": SAMPLE_ST,
            "cookies": [
                {"name": "SESSION", "value": "s1", "domain": "account.battle.net", "path": "/", "secure": true, "http_only": true}
            ]
        })
        .to_string();
        let parsed = parse_login_input(&with_cookies).expect("services with cookies");
        assert_eq!(
            parsed.st_token.as_ref().map(GameToken::secret),
            Some(SAMPLE_ST)
        );
        assert_eq!(parsed.cookies.len(), 1);
        assert!(!format!("{parsed:?}").contains(SAMPLE_ST));

        let wrapped = serde_json::json!({
            "text": serde_json::json!({
                "st_token": SAMPLE_ST,
                "cookies": []
            }).to_string()
        })
        .to_string();
        let parsed_wrapped = parse_login_input(&wrapped).expect("wrapped services payload");
        assert_eq!(
            parsed_wrapped.st_token.as_ref().map(GameToken::secret),
            Some(SAMPLE_ST)
        );
        assert!(parsed_wrapped.cookies.is_empty());

        let url = format!("https://us.account.battle.net/login/en/?app=app&ST={SAMPLE_ST}");
        let parsed_url = parse_login_input(&url).expect("redirect url");
        assert_eq!(
            parsed_url.st_token.as_ref().map(GameToken::secret),
            Some(SAMPLE_ST)
        );
        assert!(parsed_url.cookies.is_empty());

        let bad_st = r#"{"st_token":"bad_token!","cookies":[]}"#;
        let err = parse_login_input(bad_st).expect_err("invalid st_token rejected");
        assert!(!err.to_string().contains("bad_token!"));
    }

    #[test]
    fn merges_cookies_preserving_existing_and_overriding_matching() {
        let existing = vec![
            SessionCookie {
                name: "SESSION".into(),
                value: "old".into(),
                domain: "account.battle.net".into(),
                path: "/".into(),
                secure: true,
                http_only: true,
                expires: None,
            },
            SessionCookie {
                name: "BA-tassadar".into(),
                value: "keep-me".into(),
                domain: ".battle.net".into(),
                path: "/".into(),
                secure: true,
                http_only: true,
                expires: None,
            },
        ];
        let incoming = vec![SessionCookie {
            name: "SESSION".into(),
            value: "fresh".into(),
            domain: "account.battle.net".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            expires: None,
        }];
        let merged = merge_cookies(&existing, incoming);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].name, "BA-tassadar");
        assert_eq!(merged[0].value, "keep-me");
        assert_eq!(merged[1].name, "SESSION");
        assert_eq!(merged[1].value, "fresh");
    }

    #[test]
    fn parses_flat_json_nested_text_and_raw_header_and_rejects_injection() {
        let flat = parse_cookie_input(r#"{"SESSION":"abc123"}"#).expect("flat json");
        assert_eq!(flat.len(), 1);
        assert_eq!(flat[0].name, "SESSION");

        let nested = parse_cookie_input(
            r#"{"text":"{\"cookies\":[{\"name\":\"SESSION\",\"value\":\"s1\"}]}"}"#,
        )
        .expect("nested text json");
        assert_eq!(nested.len(), 1);
        assert_eq!(nested[0].value, "s1");

        let header =
            parse_cookie_input("Cookie: SESSION=xyz; BA-tassadar=999").expect("cookie header");
        assert_eq!(header.len(), 2);

        assert!(parse_cookie_input("SESSION=bad\r\nX-Inject: 1").is_err());
        assert!(parse_cookie_input("   ").is_err());
    }

    #[test]
    fn auth_record_debug_redacts_secrets_and_roundtrips_via_secrets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("auth.json");
        let auth = AuthRecord {
            account_id: "12345".into(),
            display_name: "Thrall#1234".into(),
            region: "us".into(),
            cookies: vec![SessionCookie {
                name: "SESSION".into(),
                value: "super-secret-cookie-value".into(),
                domain: "account.battle.net".into(),
                path: "/".into(),
                secure: true,
                http_only: true,
                expires: None,
            }],
            st_token: Some(SAMPLE_ST.to_string()),
        };
        let dbg = format!("{auth:?}");
        assert!(!dbg.contains("super-secret-cookie-value"));
        assert!(!dbg.contains(SAMPLE_ST));
        assert!(dbg.contains("Thrall#1234"));
        assert!(dbg.contains("has_st_token: true"));

        save_auth(&path, &auth).expect("save auth");
        let loaded = load_auth(&path).expect("load auth");
        assert_eq!(loaded, auth);

        // Services-only AuthRecord (empty cookies, valid st_token) also loads.
        let st_only = AuthRecord {
            account_id: "battlenet".into(),
            display_name: "Battle.net Auto-Login".into(),
            region: "us".into(),
            cookies: Vec::new(),
            st_token: Some(SAMPLE_ST.to_string()),
        };
        save_auth(&path, &st_only).expect("save st-only auth");
        let loaded_st = load_auth(&path).expect("load st-only auth");
        assert_eq!(loaded_st, st_only);

        delete_auth(&path).expect("delete auth");
        assert!(load_auth(&path).is_none());
        delete_auth(&path).expect("delete missing auth");
    }

    #[test]
    fn session_expired_maps_only_explicit_auth_rejection() {
        let expired = map_api_error(ApiError::SessionExpired);
        let se = SessionExpired::of(&expired).expect("SessionExpired in chain");
        assert_eq!(se.runner, Runner::BattleNet);

        let server_err = map_api_error(ApiError::Http {
            context: "account overview",
            status: Some(503),
            message: "HTTP status 503".into(),
        });
        assert!(SessionExpired::of(&server_err).is_none());

        let timeout_err = map_api_error(ApiError::Http {
            context: "session check",
            status: None,
            message: "request timed out".into(),
        });
        assert!(SessionExpired::of(&timeout_err).is_none());
    }
}

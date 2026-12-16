//! NPSSO cookie parsing, Sony OAuth constants, redirect code extraction, and
//! read-only JWT payload identity decoding.

use base64::Engine as _;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Deserialize;

use crate::api::PsnError;

/// Sony SSO cookie page returning `{"npsso":"<64-char>"}` once signed in.
pub const LOGIN_URL: &str = "https://ca.account.sony.com/api/v1/ssocookie";

/// Capture regex extracting the 64-character `npsso` token from Sony's JSON
/// response in `irori-sign-in` or clipboard text.
pub const LOGIN_CAPTURE: &str = r#""npsso"\s*:\s*"([A-Za-z0-9_-]{64})""#;

/// Expected character length of a PlayStation NPSSO cookie token.
pub const NPSSO_LEN: usize = 64;

/// Sony PlayStation mobile app OAuth client ID (verified against `psnawp`).
pub const CLIENT_ID: &str = "09515159-7237-4370-9b40-3806e67c0891";

/// Redirect URI used by the PlayStation mobile OAuth flow.
pub const REDIRECT_URI: &str = "com.scee.psxandroid.scecompcall://redirect";

/// OAuth scopes requested for reading PSN game lists.
pub const SCOPE: &str = "psn:mobile.v2.core psn:clientapp";

/// HTTP Basic authorization header for Sony's mobile OAuth token endpoint.
pub const BASIC_AUTH: &str =
    "Basic MDk1MTUxNTktNzIzNy00MzcwLTliNDAtMzgwNmU2N2MwODkxOnVjUGprYTV0bnRCMktxc1A=";

/// User-Agent header expected by Sony's mobile OAuth token endpoint.
pub const OAUTH_USER_AGENT: &str = "com.sony.snei.np.android.sso.share.oauth.versa.USER_AGENT";

/// `X-Requested-With` header sent on the OAuth authorize request.
pub const X_REQUESTED_WITH: &str = "com.scee.psxandroid";

static NPSSO_JSON_RE: Lazy<Option<Regex>> = Lazy::new(|| Regex::new(LOGIN_CAPTURE).ok());

/// Account identifiers decoded from a PSN JWT access token payload.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountIdentity {
    pub account_id: String,
    pub online_id: Option<String>,
}

/// Extract and validate a 64-character NPSSO token from either a raw token or
/// Sony's `{"npsso":"..."}` JSON response.
pub fn extract_npsso(input: &str) -> Result<String, PsnError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(PsnError::InvalidNpsso);
    }

    if trimmed.starts_with('{') {
        if let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(trimmed.as_bytes())
            && let Some(token) = parsed.get("npsso").and_then(serde_json::Value::as_str)
        {
            return validate_raw_npsso(token);
        }
        return Err(PsnError::InvalidNpsso);
    }

    if let Some(re) = NPSSO_JSON_RE.as_ref()
        && let Some(cap) = re.captures(trimmed).and_then(|c| c.get(1))
    {
        return validate_raw_npsso(cap.as_str());
    }

    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| {
            trimmed
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
        })
        .unwrap_or(trimmed);

    validate_raw_npsso(unquoted)
}

fn validate_raw_npsso(raw: &str) -> Result<String, PsnError> {
    let token = raw.trim();
    if token.len() != NPSSO_LEN {
        return Err(PsnError::InvalidNpsso);
    }
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(PsnError::InvalidNpsso);
    }
    Ok(token.to_string())
}

/// Extract the OAuth authorization `code` query parameter from the `Location`
/// redirect header returned by `ca.account.sony.com/api/authz/v3/oauth/authorize`.
pub(crate) fn extract_code_from_location(location: &str) -> Result<String, PsnError> {
    let url = url::Url::parse(location).map_err(|_| {
        PsnError::Unauthorized("PlayStation sign-in redirect was not a valid URL".into())
    })?;
    let mut code = None;
    let mut error_code = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "code" if !v.trim().is_empty() => code = Some(v.into_owned()),
            "error_code" if !v.trim().is_empty() => error_code = Some(v.into_owned()),
            _ => {}
        }
    }
    if let Some(code) = code {
        return Ok(code);
    }
    let reason = match error_code {
        Some(err) => format!(
            "PlayStation rejected the NPSSO cookie (error {err}); copy a fresh cookie after signing in"
        ),
        None => "PlayStation did not return an authorization code; the NPSSO cookie may be expired"
            .into(),
    };
    Err(PsnError::Unauthorized(reason))
}

#[derive(Deserialize, Default)]
struct JwtPayload {
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    sub: Option<String>,
    #[serde(default)]
    online_id: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
}

/// Read non-secret account metadata (`account_id` / `online_id`) from a PSN JWT
/// access token payload without failing on opaque tokens.
pub fn identity_from_jwt(access_token: &str) -> Option<AccountIdentity> {
    let mut parts = access_token.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?;
    let _sig = parts.next()?;

    let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64.trim_end_matches('='))
        .ok()?;
    let payload: JwtPayload = serde_json::from_slice(&payload_bytes).ok()?;

    let account_id = payload
        .account_id
        .or(payload.sub)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    let online_id = payload
        .online_id
        .or(payload.preferred_username)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Some(AccountIdentity {
        account_id,
        online_id,
    })
}

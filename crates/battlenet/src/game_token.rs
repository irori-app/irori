// SPDX-License-Identifier: GPL-3.0-or-later
//! Battle.net `ST` and one-time game login tokens.
//!
//! Tokens grant passwordless authentication to Battle.net login servers or
//! games, so [`GameToken`] enforces strict syntax validation (`16..=128` ASCII
//! alphanumeric or `-` characters) and redacts its contents in [`fmt::Debug`].

use std::fmt;

use crate::ribbit::Region;

/// Official Battle.net client sign-in page that redirects to a URL carrying
/// `?ST=<token>` after the user authenticates interactively.
pub const SERVICES_SIGN_IN_URL: &str =
    "https://us.account.battle.net/login/en/?externalChallenge=login&app=app";

/// Return the Battle.net regional cluster host prefix (`"us"`, `"eu"`, or `"kr"`)
/// for `region`.
pub const fn login_region_host(region: Region) -> &'static str {
    match region {
        Region::Us => "us",
        Region::Eu => "eu",
        Region::Kr | Region::Tw => "kr",
    }
}

/// Return the official Battle.net client sign-in URL for `region`.
pub fn services_sign_in_url(region: Region) -> String {
    let host = login_region_host(region);
    format!("https://{host}.account.battle.net/login/en/?externalChallenge=login&app=app")
}

/// Validated Battle.net `ST` or one-time game launch token.
///
/// [`fmt::Debug`] always prints `GameToken(..)` so secrets never appear in logs
/// or diagnostic dumps.
#[derive(Clone, PartialEq, Eq)]
pub struct GameToken(String);

impl GameToken {
    /// Validate and wrap a Battle.net token (`16..=128` ASCII alphanumeric or `-`).
    pub fn parse(token: &str) -> Option<Self> {
        let valid_chars = token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        (valid_chars && (16..=128).contains(&token.len())).then(|| Self(token.to_owned()))
    }

    /// Raw token secret. Only pass to the BGS handshake or a `0600` game-login handoff.
    pub fn secret(&self) -> &str {
        &self.0
    }

    /// Return the Battle.net regional cluster host (`"us"`, `"eu"`, or `"kr"`)
    /// encoded in the token prefix (`US-`, `EU-`, `KR-`), or `None` when no
    /// recognized regional prefix is present.
    pub fn region_host(&self) -> Option<&'static str> {
        let prefix = self.0.get(..3)?;
        if prefix.eq_ignore_ascii_case("US-") {
            Some("us")
        } else if prefix.eq_ignore_ascii_case("EU-") {
            Some("eu")
        } else if prefix.eq_ignore_ascii_case("KR-") {
            Some("kr")
        } else {
            None
        }
    }
}

impl fmt::Debug for GameToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GameToken(..)")
    }
}

/// Extract and validate the `ST` query parameter from a Battle.net redirect URL
/// without logging or mutating any secret values.
pub fn extract_st_token(url: &str) -> Option<GameToken> {
    let (_, query) = url.split('#').next()?.split_once('?')?;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("ST="))
        .and_then(GameToken::parse)
}

/// Format `url` with path and query parameter names only, omitting all query
/// values and fragments so secrets cannot leak into diagnostic logs.
pub fn redact_url_outline(url: &str) -> String {
    let (page, query) = url.split_once('?').unwrap_or((url, ""));
    let page = page.split('#').next().unwrap_or_default();
    let query = query.split('#').next().unwrap_or_default();
    let names: Vec<&str> = query
        .split('&')
        .filter_map(|pair| Some(pair.split_once('=')?.0))
        .collect();
    if names.is_empty() {
        page.to_owned()
    } else {
        format!("{page} ({})", names.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_TOKEN: &str = "US-0123456789abcdef0123456789abcdef-123456789";

    #[test]
    fn parses_valid_tokens_and_rejects_malformed_ones() {
        assert_eq!(
            GameToken::parse(SAMPLE_TOKEN).map(|t| t.secret().to_owned()),
            Some(SAMPLE_TOKEN.to_owned())
        );
        assert!(GameToken::parse(&"A".repeat(16)).is_some());
        assert!(GameToken::parse(&"A".repeat(128)).is_some());
        for bad in [
            "",
            "short-15-chars!",
            &"A".repeat(15),
            &"A".repeat(129),
            "US-0123456789abcdef!",
            "US-0123456789abcdef%20",
            "US-0123456789abcdef_1234",
            "US-0123456789abcdef 1234",
        ] {
            assert_eq!(GameToken::parse(bad), None, "{bad:?} must be rejected");
        }
    }

    #[test]
    fn extracts_st_token_from_redirect_urls() {
        let url = format!("https://account.battle.net/?ST={SAMPLE_TOKEN}&flowTrackingId=x#top");
        assert_eq!(extract_st_token(&url).unwrap().secret(), SAMPLE_TOKEN);

        let second_param =
            format!("https://us.account.battle.net/login/?app=app&ST={SAMPLE_TOKEN}");
        assert_eq!(
            extract_st_token(&second_param).unwrap().secret(),
            SAMPLE_TOKEN
        );

        for url in [
            "https://us.account.battle.net/login/en/password?app=app",
            "https://account.battle.net/",
            "https://account.battle.net/?ST=",
            "https://account.battle.net/?ST=US-01%220123456789abcdef",
            "https://account.battle.net/?LAST=US-0123456789abcdef0123",
            "https://account.battle.net/#ST=US-0123456789abcdef0123",
        ] {
            assert_eq!(extract_st_token(url), None, "{url}");
        }
    }

    #[test]
    fn debug_and_outline_redact_secrets() {
        let token = GameToken::parse(SAMPLE_TOKEN).unwrap();
        let dbg = format!("{token:?}");
        assert_eq!(dbg, "GameToken(..)");
        assert!(!dbg.contains("0123456789"));

        let url = format!("https://account.battle.net/login?ST={SAMPLE_TOKEN}&app=app#frag");
        let outline = redact_url_outline(&url);
        assert_eq!(outline, "https://account.battle.net/login (ST, app)");
        assert!(!outline.contains("0123456789"));
        assert!(!outline.contains("frag"));
        assert_eq!(
            redact_url_outline("https://account.battle.net/login#frag"),
            "https://account.battle.net/login"
        );
    }

    #[test]
    fn resolves_regional_sign_in_urls_and_token_region_hosts() {
        assert_eq!(services_sign_in_url(Region::Us), SERVICES_SIGN_IN_URL);
        assert_eq!(
            services_sign_in_url(Region::Eu),
            "https://eu.account.battle.net/login/en/?externalChallenge=login&app=app"
        );
        assert_eq!(
            services_sign_in_url(Region::Kr),
            "https://kr.account.battle.net/login/en/?externalChallenge=login&app=app"
        );
        assert_eq!(
            services_sign_in_url(Region::Tw),
            "https://kr.account.battle.net/login/en/?externalChallenge=login&app=app"
        );

        assert_eq!(
            GameToken::parse("US-0123456789abcdef-1")
                .unwrap()
                .region_host(),
            Some("us")
        );
        assert_eq!(
            GameToken::parse("EU-0123456789abcdef-1")
                .unwrap()
                .region_host(),
            Some("eu")
        );
        assert_eq!(
            GameToken::parse("kr-0123456789abcdef-1")
                .unwrap()
                .region_host(),
            Some("kr")
        );
        assert_eq!(
            GameToken::parse("CN-0123456789abcdef-1")
                .unwrap()
                .region_host(),
            None
        );
        assert_eq!(
            GameToken::parse("0123456789abcdef0123")
                .unwrap()
                .region_host(),
            None
        );
    }
}

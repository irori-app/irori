//! Game Jolt protocol client built on Game Jolt's site API
//! (`https://gamejolt.com/site-api`, the same endpoints used by the open-source
//! Game Jolt desktop client).
//!
//! Nothing here knows about Irori: no paths, settings or events.

#![forbid(unsafe_code)]

mod api;
mod model;
mod select;

use once_cell::sync::Lazy;
use regex::Regex;

pub use api::{API_BASE, ApiError, Client};
pub use model::{
    BuildFile, ClientSyncRequest, ClientSyncResponse, CollectionKind, Compatibility, Game,
    GameBuild, GameCollection, GameHeader, GameOverview, GamePackage, GameRelease, GameToken,
    GameTrophy, LaunchOption, LibraryCollections, MediaItem, Os, Sellable, TrophiesResponse,
    UpdateBuild, User, UserGameTrophy,
};
pub use select::{
    ExtraBuildCandidate, PackageCandidate, extra_candidates, is_package_accessible,
    playable_packages, prosemirror_to_text,
};

/// Game Jolt web sign-in page.
pub const LOGIN_URL: &str = "https://gamejolt.com/login";

/// Capture pattern used by manual browser fallback when `irori-sign-in` is
/// unavailable: accepts `frontend=<token>` or a bare session token.
pub const LOGIN_CAPTURE: &str = r"(?:frontend=)?([A-Za-z0-9_-]{16,128})";

#[expect(clippy::expect_used, reason = "valid regex")]
static COOKIE_PAIR: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|[;\s])frontend=([A-Za-z0-9_-]{16,128})(?:$|[;\s])").expect("valid regex")
});
#[expect(clippy::expect_used, reason = "valid regex")]
static BARE_TOKEN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z0-9_-]{16,128}$").expect("valid regex"));

/// Extract a Game Jolt `frontend` session cookie value from `irori-sign-in`
/// JSON (`{"frontend":"..."}`), a `frontend=...` cookie string, or a bare token.
pub fn extract_frontend_cookie(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{')
        && let Ok(val) = serde_json::from_slice::<serde_json::Value>(trimmed.as_bytes())
        && let Some(raw) = val.get("frontend").and_then(serde_json::Value::as_str)
    {
        let token = raw.trim();
        if BARE_TOKEN.is_match(token) {
            return Some(token.to_string());
        }
    }
    if let Some(cap) = COOKIE_PAIR.captures(trimmed) {
        return Some(cap[1].to_string());
    }
    if BARE_TOKEN.is_match(trimmed) && trimmed.chars().any(|c| c.is_ascii_digit()) {
        return Some(trimmed.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_frontend_cookie_from_json_header_or_bare_token() {
        let token = "0vsgnbk7opnjofqpf68kpl9n26";
        assert_eq!(
            extract_frontend_cookie(&format!(r#"{{"frontend":"{token}"}}"#)).as_deref(),
            Some(token)
        );
        assert_eq!(
            extract_frontend_cookie(&format!("frontend={token}; path=/")).as_deref(),
            Some(token)
        );
        assert_eq!(
            extract_frontend_cookie(&format!("  {token}\n")).as_deref(),
            Some(token)
        );
        // Plain English words without digits must not match bare token fallback.
        assert_eq!(
            extract_frontend_cookie("Supercalifragilisticexpialidocious"),
            None
        );
        // Header injection attempts must be rejected.
        assert_eq!(
            extract_frontend_cookie("0vsgnbk7opnjofqpf68kpl9n26\r\nX-Evil: 1"),
            None
        );
    }
}

//! itch.io protocol client, built on itch.io's public API (the one its own
//! app and butler use).
//!
//! * [`Client`]: the account behind an API key, the games it owns (download
//!   keys), their uploads, and download links.
//! * [`model`]: the API's answers and [`best_upload`], which picks the file
//!   to install for an operating system.
//! * Login is an API key the user creates on itch.io ([`LOGIN_URL`]);
//!   [`extract_api_key`] finds it in pasted text.
//!
//! Nothing here knows about Irori: no paths, settings or events.

#![forbid(unsafe_code)]

mod api;
pub mod model;

use once_cell::sync::Lazy;
use regex::Regex;

pub use api::{API_BASE, ApiError, Client};
pub use model::{
    Build, CreateGameSessionRequest, Game, GameSessionSummary, Os, OwnedKey, Platforms, Sale,
    Upload, User, best_upload, is_installable,
};

/// Where the user creates and views API keys.
pub const LOGIN_URL: &str = "https://itch.io/user/settings/api-keys";

/// Capture pattern for a key shown on [`LOGIN_URL`]: itch.io's keys are 40
/// letters and digits, bounded by whitespace or text/quote delimiters rather
/// than punctuation inside URLs or base64 tokens (`=`, `.`, `+`, `/`, `-`, `_`,
/// `&`).
pub const LOGIN_CAPTURE: &str = r#"(?:^|[\s"'<>])([A-Za-z0-9]{40})(?:$|[\s"'<>])"#;

static KEY: Lazy<Regex> = lazy_regex::lazy_regex!(r"^[A-Za-z0-9]{32,64}$");

/// The API key in pasted text: the key alone, or the text of the API keys
/// page around it.
///
/// Splits on whitespace and strips surrounding text/quote delimiters so signed
/// base64 CSRF tokens (`<payload>==.<sig>`), Turnstile responses, and URLs are
/// never sliced into fake keys. Prefers an exact 40-character key (itch.io's
/// standard length) over other 32-to-64-character tokens.
pub fn extract_api_key(input: &str) -> Option<String> {
    let mut fallback = None;
    for raw in input.split_whitespace() {
        let candidate = raw.trim_matches(|c: char| matches!(c, '"' | '\'' | '<' | '>' | ',' | ';'));
        // Words of letters only are page text, not keys.
        if !KEY.is_match(candidate) || !candidate.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        if candidate.len() == 40 {
            return Some(candidate.to_string());
        }
        if fallback.is_none() {
            fallback = Some(candidate.to_string());
        }
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_key_in_pasted_text() {
        let key = "Ab3dEf6hIj9kLm2nOp5qRs8tUv1wXy4zAb7cDe0f";
        assert_eq!(extract_api_key(key).as_deref(), Some(key));
        assert_eq!(extract_api_key(&format!("  {key}\n")).as_deref(), Some(key));
        assert_eq!(
            extract_api_key(&format!("API keys\nsource: desktop\nkey: {key} View")).as_deref(),
            Some(key)
        );
        assert_eq!(extract_api_key("no key here"), None);
        assert_eq!(
            extract_api_key("Supercalifragilisticexpialidociousword"),
            None
        );
        let page_capture = Regex::new(LOGIN_CAPTURE).unwrap();
        assert_eq!(&page_capture.captures(key).unwrap()[1], key);
    }

    #[test]
    fn ignores_lapis_csrf_tokens_and_embedded_tokens() {
        let key = "Ab3dEf6hIj9kLm2nOp5qRs8tUv1wXy4zAb7cDe0f";
        // Matches the live itch.io PAGE_TEXT layout from issue #833: Lapis
        // signed base64 CSRF tokens (50-char payload before `==.`) appear in
        // hidden inputs ahead of the real 40-char API key.
        let csrf =
            "WyJOdzduIiwxNzk3NzIxNjIyLCJ5bjhmVzhvZWxiclUzTEoiXQ==.c4lIimdbM+Q7r52xelTc89fE9PU=";
        let page = format!("API keys\nGenerate new API key\n{csrf}\n{csrf}\n{key}\n{csrf}");
        assert_eq!(extract_api_key(&page).as_deref(), Some(key));
        assert_eq!(extract_api_key(csrf), None);

        // Tokens embedded in URLs, query params, or dotted/dashed Turnstile
        // responses must not match LOGIN_CAPTURE or extract_api_key.
        let page_capture = Regex::new(LOGIN_CAPTURE).unwrap();
        let url_with_40 = format!("https://itch.io/login?return_to={key}&next=1");
        assert!(page_capture.captures(&url_with_40).is_none());
        assert_eq!(extract_api_key(&url_with_40), None);
        let dotted_40 = format!("0.{key}.sig");
        assert!(page_capture.captures(&dotted_40).is_none());
        assert_eq!(extract_api_key(&dotted_40), None);
        let dashed_40 = format!("cf-{key}-turnstile");
        assert!(page_capture.captures(&dashed_40).is_none());
        assert_eq!(extract_api_key(&dashed_40), None);
        let b64_40 = format!("{key}==.signature123");
        assert!(page_capture.captures(&b64_40).is_none());
        assert_eq!(extract_api_key(&b64_40), None);
        assert_eq!(&page_capture.captures(&page).unwrap()[1], key);
    }
}

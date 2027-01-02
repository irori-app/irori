//! Live Command Palette `search` provider protocol and strict item validation.
//!
//! Enforces every search contract rule:
//! - `<keyword> <query>` dispatch with 250ms debounce and 5s timeout.
//! - Query trimmed and capped at 200 characters (rejecting control/bidi chars).
//! - Response capped at 20 validated items; malformed items are dropped
//!   individually (`id <= 128`, `title <= 120`, `subtitle <= 240`,
//!   `args <= 2KiB`, `command` declared in the extension's own
//!   `contributes.commands`, deduplicated by `id`).

use std::collections::{HashMap, HashSet};

use irori_extensions::ui_slot::surface::sanitize_clean_text;
use serde_json::Value;

pub const SEARCH_DEBOUNCE_MS: u64 = 250;
pub const SEARCH_TIMEOUT_SECS: u64 = 5;
pub const MAX_SEARCH_QUERY_CHARS: usize = 200;
pub const MAX_SEARCH_ITEMS: usize = 20;
pub const MAX_SEARCH_ARGS_BYTES: usize = 2 * 1024;

/// Registered search keyword owned by an enabled extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtSearchProvider {
    pub ext_id: String,
    pub keyword: String,
    pub label: String,
    pub own_commands: HashSet<String>,
}

/// Validated search result item ready for Command Palette display.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedSearchItem {
    pub ext_id: String,
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub command: String,
    pub args: Option<Value>,
}

/// Match a raw Command Palette input string against registered `<keyword> <query>`
/// providers, returning `(provider, sanitized_query)` when a provider matches.
pub fn match_palette_search<'a>(
    raw_input: &str,
    providers: &'a [ExtSearchProvider],
) -> Option<(&'a ExtSearchProvider, String)> {
    let trimmed = raw_input.trim_start();
    let (kw, rest) = trimmed.split_once(char::is_whitespace)?;
    let kw_lower = kw.to_ascii_lowercase();
    let provider = providers.iter().find(|p| p.keyword == kw_lower)?;
    let q_trimmed = rest.trim();
    if q_trimmed.is_empty() {
        return None;
    }
    let truncated: String = q_trimmed.chars().take(MAX_SEARCH_QUERY_CHARS).collect();
    let clean =
        sanitize_clean_text("search.query", &truncated, MAX_SEARCH_QUERY_CHARS, false).ok()?;
    Some((provider, clean))
}

/// Validate a raw JSON array returned by an extension's `search` hook,
/// dropping invalid or duplicate items individually and capping at 20 items.
pub fn validate_search_items(
    ext_id: &str,
    raw: &Value,
    own_commands: &HashSet<String>,
) -> Vec<ValidatedSearchItem> {
    let Some(arr) = raw.as_array() else {
        return Vec::new();
    };
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if out.len() >= MAX_SEARCH_ITEMS {
            break;
        }
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(raw_id) = obj.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Ok(id) = sanitize_clean_text("search.id", raw_id.trim(), 128, false) else {
            continue;
        };
        if id.is_empty() || !seen_ids.insert(id.clone()) {
            continue;
        }
        let Some(raw_title) = obj.get("title").and_then(Value::as_str) else {
            continue;
        };
        let Ok(title) = sanitize_clean_text("search.title", raw_title.trim(), 120, false) else {
            continue;
        };
        if title.is_empty() {
            continue;
        }
        let subtitle = match obj.get("subtitle") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if !s.trim().is_empty() => {
                match sanitize_clean_text("search.subtitle", s.trim(), 240, false) {
                    Ok(clean) => Some(clean),
                    Err(_) => continue,
                }
            }
            Some(Value::String(_)) => None,
            Some(_) => continue,
        };
        let Some(cmd) = obj.get("command").and_then(Value::as_str) else {
            continue;
        };
        if !own_commands.contains(cmd) {
            continue;
        }
        let args = match obj.get("args") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let Ok(bytes) = serde_json::to_vec(v) else {
                    continue;
                };
                if bytes.len() > MAX_SEARCH_ARGS_BYTES {
                    continue;
                }
                Some(v.clone())
            }
        };
        out.push(ValidatedSearchItem {
            ext_id: ext_id.to_owned(),
            id,
            title,
            subtitle,
            command: cmd.to_owned(),
            args,
        });
    }
    out
}

/// Build an index of unique keywords from active providers (first registered wins).
pub fn index_providers(providers: Vec<ExtSearchProvider>) -> Vec<ExtSearchProvider> {
    let mut seen: HashMap<String, ()> = HashMap::new();
    providers
        .into_iter()
        .filter(|p| seen.insert(p.keyword.clone(), ()).is_none())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_keyword_trims_and_caps_query() {
        let providers = vec![ExtSearchProvider {
            ext_id: "community.vault".into(),
            keyword: "rom".into(),
            label: "ROM Vault".into(),
            own_commands: HashSet::from(["open".into()]),
        }];
        let (p, q) = match_palette_search("  ROM   chrono trigger  ", &providers).unwrap();
        assert_eq!(p.ext_id, "community.vault");
        assert_eq!(q, "chrono trigger");
        assert!(match_palette_search("rom   ", &providers).is_none());
    }

    #[test]
    fn drops_bad_items_individually_and_deduplicates() {
        let cmds = HashSet::from(["open".into()]);
        let raw = serde_json::json!([
            { "id": "1", "title": "Good", "command": "open" },
            { "id": "1", "title": "Duplicate", "command": "open" },
            { "id": "2", "title": "Foreign Cmd", "command": "other.cmd" },
            { "id": "3", "title": "Bidi\u{202E}bad", "command": "open" },
            { "id": "4", "title": "Oversized", "command": "open", "args": "x".repeat(3000) },
            { "id": "5", "title": "Also Good", "subtitle": "SNES", "command": "open", "args": { "k": 1 } }
        ]);
        let valid = validate_search_items("community.vault", &raw, &cmds);
        assert_eq!(valid.len(), 2);
        assert_eq!(valid[0].id, "1");
        assert_eq!(valid[1].id, "5");
        assert_eq!(valid[1].subtitle.as_deref(), Some("SNES"));
    }
}

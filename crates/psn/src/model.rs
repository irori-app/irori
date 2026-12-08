//! Data models for PlayStation Network OAuth tokens, game list titles, and
//! ISO-8601 `playDuration` parsing.

use std::fmt;

use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

/// OAuth tokens returned by Sony's token endpoint. `Debug` intentionally omits
/// token strings.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: u64,
    #[serde(default)]
    pub refresh_token_expires_in: u64,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("expires_in", &self.expires_in)
            .field("refresh_token_expires_in", &self.refresh_token_expires_in)
            .field("has_refresh_token", &self.refresh_token.is_some())
            .finish_non_exhaustive()
    }
}

/// One page returned by `GET /api/gamelist/v2/users/me/titles`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitlesPage {
    #[serde(default)]
    pub titles: Vec<Title>,
    #[serde(default)]
    pub next_offset: Option<u32>,
    #[serde(default)]
    pub previous_offset: Option<u32>,
    #[serde(default)]
    pub total_item_count: u32,
}

/// A played PlayStation title returned by Sony's gamelist v2 API.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Title {
    #[serde(default)]
    pub title_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub localized_name: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub localized_image_url: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub play_count: Option<u32>,
    #[serde(default)]
    pub first_played_date_time: Option<String>,
    #[serde(default)]
    pub last_played_date_time: Option<String>,
    #[serde(default)]
    pub play_duration: Option<String>,
}

impl Title {
    /// Preferred display title, preferring localized name when non-empty.
    pub fn display_name(&self) -> &str {
        self.localized_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let n = self.name.trim();
                (!n.is_empty()).then_some(n)
            })
            .unwrap_or(self.title_id.as_str())
    }

    /// Preferred artwork URL, preferring localized image when non-empty.
    pub fn best_image_url(&self) -> Option<&str> {
        self.localized_image_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.image_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    }

    /// Total seconds played parsed from `play_duration`.
    pub fn play_duration_seconds(&self) -> Option<u64> {
        self.play_duration.as_deref().and_then(parse_play_duration)
    }

    /// Whole minutes played parsed from `play_duration`.
    pub fn play_duration_minutes(&self) -> Option<u64> {
        self.play_duration_seconds().map(|s| s / 60)
    }

    /// Short console label derived from PSN's `category` field.
    pub fn platform_label(&self) -> Option<&'static str> {
        match self.category.as_deref()?.to_ascii_lowercase().as_str() {
            "ps5_native_game" => Some("PS5"),
            "ps4_game" => Some("PS4"),
            "ps3_game" => Some("PS3"),
            "psvita_game" => Some("PS Vita"),
            "pspc_game" => Some("PS PC"),
            _ => None,
        }
    }
}

static DURATION_RE: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"^PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?$").ok());

/// Parse an ISO-8601 duration string from PSN (`PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?`)
/// into total seconds. Returns `None` for empty `"PT"` or invalid formats.
pub fn parse_play_duration(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed == "PT" || trimmed.is_empty() {
        return None;
    }
    let caps = DURATION_RE.as_ref()?.captures(trimmed)?;
    let hours = caps
        .get(1)
        .and_then(|m| m.as_str().parse::<u64>().ok())
        .unwrap_or(0);
    let mins = caps
        .get(2)
        .and_then(|m| m.as_str().parse::<u64>().ok())
        .unwrap_or(0);
    let secs = caps
        .get(3)
        .and_then(|m| m.as_str().parse::<u64>().ok())
        .unwrap_or(0);
    Some(
        hours
            .saturating_mul(3600)
            .saturating_add(mins.saturating_mul(60))
            .saturating_add(secs),
    )
}

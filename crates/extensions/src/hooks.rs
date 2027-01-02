//! Typed non-store extension hook contracts (`launch.before`,
//! `metadata.resolve`, `artwork.search`, `feed.items`, and `collection.filter`)
//! dispatched through [`crate::ExtHostManager`].
//!
//! Declarative UI slots (`ui.slot` / `ui.action`) live in
//! [`crate::ui_slot_runner`].

pub mod artwork;
pub mod collection;
pub mod feed;
pub mod game_events;
pub mod launch;
pub mod metadata;
pub(crate) mod query;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Request payload sent to `launch.before` extension hooks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchBeforeRequest {
    pub runner: String,
    pub app_name: String,
    pub title: String,
    #[serde(default)]
    pub sandboxed: bool,
}

/// Sanitized, fail-open result from an extension's `launch.before` hook
/// (safe environment additions, optional notice, and opt-in authorized veto).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchBeforeDecision {
    pub ext_id: String,
    #[serde(default)]
    pub safe_env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_message: Option<String>,
    /// True only when the extension holds `permissions.launch.veto` and returned `{ cancel: true }`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancel: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_reason: Option<String>,
}

/// Request payload sent to `launch.after` post-session extension hooks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchAfterRequest {
    pub runner: String,
    pub app_name: String,
    pub title: String,
    pub duration_secs: u64,
    #[serde(default)]
    pub crashed: bool,
}

impl LaunchAfterRequest {
    pub fn from_game(id: &irori_core::GameId, title: &str) -> Self {
        Self {
            runner: id.runner.id().to_owned(),
            app_name: id.app_name.to_string(),
            title: title.to_owned(),
            duration_secs: 0,
            crashed: false,
        }
    }
}

/// Request payload sent to `metadata.resolve` extension hooks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataResolveRequest {
    pub runner: String,
    pub app_name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_year: Option<u32>,
}

/// Sanitized metadata candidate returned by an extension's `metadata.resolve` hook.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionMetadataResult {
    pub ext_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
}

/// Request payload sent to `artwork.search` extension hooks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtworkSearchRequest {
    pub runner: String,
    pub app_name: String,
    pub title: String,
    /// Optional slot filter (`"cover"`, `"wide"`, `"background"`, `"logo"`, `"icon"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

/// Validated artwork candidate returned by an extension's `artwork.search` hook.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionArtworkHit {
    pub ext_id: String,
    /// `"cover"` | `"wide"` | `"background"` | `"logo"` | `"icon"`.
    pub slot: String,
    /// Validated `https://` URL whose host belongs to the extension's allowlist.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// Validated news/feed item returned by an extension's `feed.items` hook.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedItemRecord {
    pub ext_id: String,
    pub id: String,
    pub title: String,
    /// Validated `https://` article URL.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Optional validated `https://` preview image URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
}

/// Compact game snapshot sent to `collection.filter` extension hooks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CollectionFilterInput {
    pub runner: String,
    pub app_name: String,
    pub title: String,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub playtime_mins: u64,
    #[serde(default)]
    pub is_installed: bool,
}

/// Validated collection membership returned by an extension's `collection.filter` hook.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionCollectionResult {
    pub ext_id: String,
    pub id: String,
    pub name: String,
    /// Matched game keys (`"<runner>:<app_name>"`).
    #[serde(default)]
    pub game_keys: Vec<String>,
    /// Opt in to stable ordering when this is the only selected collection.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ranked: bool,
    /// Preserve unrelated games and apply only an ordering to the current results.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sort_only: bool,
    /// Make summary data available to declarative desktop widgets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub public: bool,
    /// Short typed scalar for the collection plus one scalar per member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
    /// Optional desktop sparkline from this provider. Each point is an unsigned count.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_contract_types_round_trip_serde() {
        let launch = LaunchBeforeDecision {
            ext_id: "community.env".into(),
            safe_env: BTreeMap::from([("DXVK_HUD".into(), "fps".into())]),
            notice_message: Some("HUD enabled".into()),
            cancel: false,
            cancel_reason: None,
        };
        let encoded = serde_json::to_string(&launch).unwrap();
        let decoded: LaunchBeforeDecision = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, launch);

        let meta = ExtensionMetadataResult {
            ext_id: "community.hltb".into(),
            summary: Some("Short puzzle game".into()),
            genres: vec!["Puzzle".into()],
            tags: vec!["Singleplayer".into()],
            release_date: Some("2007-10-10".into()),
            rating: Some(95),
            developer: Some("Valve".into()),
            publisher: Some("Valve".into()),
        };
        let encoded = serde_json::to_string(&meta).unwrap();
        let decoded: ExtensionMetadataResult = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, meta);

        let art = ExtensionArtworkHit {
            ext_id: "community.art".into(),
            slot: "cover".into(),
            url: "https://cdn.example.org/cover.webp".into(),
            width: Some(600),
            height: Some(900),
        };
        let encoded = serde_json::to_string(&art).unwrap();
        let decoded: ExtensionArtworkHit = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, art);

        let feed = FeedItemRecord {
            ext_id: "community.news".into(),
            id: "post-1".into(),
            title: "Patch Notes".into(),
            url: "https://news.example.org/post-1".into(),
            source: Some("Example".into()),
            summary: Some("Fixes".into()),
            image_url: None,
            published_at: Some("2026-01-01T00:00:00Z".into()),
        };
        let encoded = serde_json::to_string(&feed).unwrap();
        let decoded: FeedItemRecord = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, feed);

        let col = ExtensionCollectionResult {
            ext_id: "community.collections".into(),
            id: "short".into(),
            name: "Short Games".into(),
            game_keys: vec!["steam:620".into()],
            ranked: true,
            sort_only: false,
            public: false,
            value: None,
            values: Default::default(),
            series: vec![1, 2],
            metric: Some(3),
            caption: Some("Played".into()),
        };
        let encoded = serde_json::to_string(&col).unwrap();
        let decoded: ExtensionCollectionResult = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, col);
    }
}

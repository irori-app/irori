//! Permission declarations. Absent flags preserve the legacy manifest fingerprint.
use serde::{Deserialize, Serialize};

/// Default-deny capability manifest matching `crates/ext-host/src/manifest.rs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionPermissions {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub library_read: bool,
    #[serde(default)]
    pub metadata_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub library_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collections_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collections_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub achievements_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub achievements_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sessions_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sessions_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub downloads_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub downloads_control: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_events: bool,
    #[serde(default)]
    pub pre_launch_hook: bool,
    #[serde(default)]
    pub store_adapter: bool,
    #[serde(default)]
    pub ui_slots: Vec<String>,
    #[serde(default)]
    pub kv: bool,
    #[serde(default)]
    pub secrets: bool,
    #[serde(default)]
    pub fs_read_roots: Vec<String>,
    #[serde(default)]
    pub launch_uri_schemes: Vec<String>,
    #[serde(default)]
    pub multi_account: bool,
    /// Optional, mutually approved peers. Each entry binds the other id and major version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<String>,
}

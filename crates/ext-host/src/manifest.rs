//! Extension manifest schema and default-deny capability model for
//! `irori-ext-host` (see `docs/EXTENSIONS.md` Section 3.2).

use anyhow::{Result, bail};
use irori_helper_ipc::extension_events::{GAME_EVENTS, LIVE_EVENTS};
use serde::{Deserialize, Serialize};

/// Supported extension manifest version.
pub const SUPPORTED_MANIFEST_VERSION: u32 = 1;
/// Supported extension API version.
pub const SUPPORTED_API_VERSION: &str = "1";

pub use irori_helper_ipc::extension_slot::UiSlotKind;

/// Default per-extension heap memory ceiling (32 MiB).
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;
/// Elevated heap memory ceiling for `store_adapter` extensions (64 MiB).
pub const STORE_ADAPTER_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPermissions {
    #[serde(default)]
    pub observe: bool,
    #[serde(default)]
    pub hook: bool,
    #[serde(default)]
    pub veto: bool,
    #[serde(default)]
    pub control: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundPermissions {
    #[serde(default)]
    pub every_secs: Option<u64>,
    #[serde(default)]
    pub while_playing: bool,
    #[serde(default)]
    pub playing_secs: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerExtensionsPermissions {
    #[serde(default)]
    pub read: Vec<String>,
    #[serde(default)]
    pub run: Vec<String>,
    #[serde(default)]
    pub topics: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPermissions {
    #[serde(default)]
    pub desktop: bool,
    #[serde(default)]
    pub layout: bool,
    #[serde(default)]
    pub notifications: bool,
}

/// Default-deny capability set declared in `extension.json`.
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
    pub ui_slots: Vec<UiSlotKind>,
    #[serde(default)]
    pub library_read_scopes: Vec<String>,
    #[serde(default)]
    pub library_write_scopes: Vec<String>,
    #[serde(default)]
    pub launch: LaunchPermissions,
    #[serde(default)]
    pub background: BackgroundPermissions,
    #[serde(default)]
    pub extensions: PeerExtensionsPermissions,
    #[serde(default)]
    pub ui: UiPermissions,
}

impl ExtensionPermissions {
    fn has_read_games(&self) -> bool {
        self.library_read || self.library_read_scopes.iter().any(|s| s == "games")
    }

    fn can_observe_launch(&self) -> bool {
        self.launch.observe || (self.game_events && self.library_read)
    }

    fn can_hook_launch(&self) -> bool {
        self.launch.hook || self.pre_launch_hook || self.launch.veto
    }
}

/// Parsed `extension.json` manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    /// Host-supplied resolved scalar values. Never read from addon files here.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, serde_json::Value>,
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: String,
    pub entry: String,
    #[serde(
        default,
        skip_serializing_if = "irori_helper_ipc::extension_events::ExtensionEvents::is_legacy"
    )]
    pub events: irori_helper_ipc::extension_events::ExtensionEvents,
    #[serde(default)]
    pub permissions: ExtensionPermissions,
    #[serde(default)]
    pub contributes_uri: bool,
}

impl ExtensionManifest {
    /// Validate manifest version, API version, identifier syntax, and host allowlist.
    pub fn validate(&self) -> Result<()> {
        if self.manifest_version != SUPPORTED_MANIFEST_VERSION {
            bail!(
                "unsupported extension manifest_version {} (expected {SUPPORTED_MANIFEST_VERSION})",
                self.manifest_version
            );
        }
        if self.api_version != SUPPORTED_API_VERSION {
            bail!(
                "unsupported extension api_version '{}' (expected '{SUPPORTED_API_VERSION}')",
                self.api_version
            );
        }
        if self.id.trim().is_empty()
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            bail!("invalid extension id '{}'", self.id);
        }
        if self.name.trim().is_empty() {
            bail!("extension manifest is missing a name");
        }
        let p = &self.permissions;
        if !p.has_read_games()
            && (p.library_write
                || p.collections_read
                || p.collections_write
                || p.achievements_read
                || p.achievements_write
                || p.sessions_read
                || p.sessions_write
                || p.downloads_read
                || p.downloads_control
                || p.game_events)
        {
            bail!("data and game event permissions require library_read");
        }
        let settings = &self.settings;
        if settings.len() > 48
            || settings.iter().any(|(key, v)| {
                key.is_empty()
                    || key.len() > 48
                    || matches!(key.as_str(), "constructor" | "prototype" | "__proto__")
                    || !key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    || !valid_setting_value(v)
            })
        {
            bail!("invalid extension settings");
        }
        for host in &self.permissions.hosts {
            if !host.starts_with("https://") {
                bail!("extension host permission '{host}' must use https://");
            }
        }
        Ok(())
    }

    /// QuickJS heap limit for this extension: 64 MiB for `store_adapter`,
    /// 32 MiB for general and UI-only extensions.
    pub const fn heap_limit_bytes(&self) -> usize {
        if self.permissions.store_adapter {
            STORE_ADAPTER_MEMORY_LIMIT_BYTES
        } else {
            DEFAULT_MEMORY_LIMIT_BYTES
        }
    }

    /// Enforce default-deny permissions before invoking `hook`.
    pub fn authorize_hook(&self, hook: &str, requested_slot: Option<&UiSlotKind>) -> Result<()> {
        if !self.events.accepts(hook) {
            bail!("extension '{}' does not subscribe to '{hook}'", self.id);
        }
        let p = &self.permissions;
        match hook {
            "metadata.resolve" | "metadata.find" | "metadata.fetch" | "metadata.test"
            | "collection.filter" => {
                if !p.has_read_games() {
                    bail!(
                        "extension '{}' lacks 'library_read' permission for '{hook}'",
                        self.id
                    );
                }
            }
            "artwork.search" | "feed.items" => {
                if p.hosts.is_empty() {
                    bail!(
                        "extension '{}' lacks 'hosts' permission for '{hook}'",
                        self.id
                    );
                }
            }
            "launch.before" | "launch.after" => {
                if !p.can_hook_launch() {
                    bail!("extension '{}' lacks 'pre_launch_hook' permission", self.id);
                }
            }
            "background.tick" => {
                if p.background.every_secs.is_none() {
                    bail!(
                        "extension '{}' lacks 'background.every_secs' permission",
                        self.id
                    );
                }
            }
            "background.playing" => {
                if p.background.playing_secs.is_none() {
                    bail!(
                        "extension '{}' lacks 'background.playing_secs' permission",
                        self.id
                    );
                }
            }
            "command.run" | "search.query" => {}
            "ui.slot" | "ui.action" => {
                let Some(slot) = requested_slot else {
                    bail!("'{hook}' requires a valid 'slot' parameter");
                };
                if !p.ui_slots.contains(slot) {
                    bail!(
                        "extension '{}' lacks ui_slots permission for '{slot:?}'",
                        self.id
                    );
                }
            }
            "ui.surface" => {
                if p.ui_slots.is_empty() && !p.ui.desktop && !p.ui.layout {
                    bail!("extension '{}' lacks UI surface permission", self.id);
                }
            }
            "game.started" | "game.stopped" | "session.recorded" => {
                if !p.can_observe_launch() {
                    bail!(
                        "extension '{}' lacks launch.observe or game_events for '{hook}'",
                        self.id
                    );
                }
            }
            name if GAME_EVENTS.contains(&name) => {
                if !p.game_events || !p.has_read_games() {
                    bail!(
                        "extension '{}' lacks game_events or library_read for '{hook}'",
                        self.id
                    );
                }
            }
            "library.loaded"
            | "games.changed"
            | "game.status_changed"
            | "game.uninstalled"
            | "achievement.unlocked"
            | "selection.changed" => {
                if !p.has_read_games() {
                    bail!(
                        "extension '{}' lacks library.read.games for '{hook}'",
                        self.id
                    );
                }
            }
            "downloads.changed" => {
                if !p.downloads_read {
                    bail!("extension '{}' lacks downloads_read for '{hook}'", self.id);
                }
            }
            "view.changed" => {
                if !p.ui.desktop {
                    bail!("extension '{}' lacks ui.desktop for '{hook}'", self.id);
                }
            }
            "uri" => {
                if !self.contributes_uri {
                    bail!("extension '{}' does not declare URI handling", self.id);
                }
            }
            "peer.data_changed" => {
                if p.extensions.read.is_empty() {
                    bail!("extension '{}' lacks extensions.read for '{hook}'", self.id);
                }
            }
            "ext.topic" => {
                if p.extensions.topics.is_empty() {
                    bail!(
                        "extension '{}' lacks extensions.topics for '{hook}'",
                        self.id
                    );
                }
            }
            name if LIVE_EVENTS.contains(&name) => {
                // `startup`, `shutdown`, `settings.changed`, `mode.changed`, `page.changed`.
            }
            other if other.starts_with("store.") => {
                if !p.store_adapter {
                    bail!(
                        "extension '{}' lacks 'store_adapter' permission for '{other}'",
                        self.id
                    );
                }
            }
            other => bail!("unknown extension hook '{other}'"),
        }
        Ok(())
    }
}

fn valid_setting_value(v: &serde_json::Value) -> bool {
    v.is_null()
        || v.is_boolean()
        || v.as_i64()
            .is_some_and(|n| (-100_000..=100_000).contains(&n))
        || v.as_str().is_some_and(|s| s.len() <= 2_048)
        || v.as_array().is_some_and(|arr| {
            arr.len() <= 48
                && arr
                    .iter()
                    .all(|item| item.as_str().is_some_and(|s| s.len() <= 64))
        })
}

#[cfg(test)]
#[test]
fn event_selection_does_not_replace_permission_checks() {
    let mut m: ExtensionManifest = serde_json::from_value(serde_json::json!({
        "manifest_version":1,"name":"Example","api_version":"1","version":"1.0.0",
        "id":"community.badge","entry":"index.js","events":["ui.slot","feed.items"],
        "permissions":{"library_read":true,"ui_slots":["game_card_badge"]}
    }))
    .unwrap();
    assert!(m.authorize_hook("metadata.resolve", None).is_err());
    assert!(m.authorize_hook("feed.items", None).is_err());
    assert!(
        m.authorize_hook("ui.slot", Some(&UiSlotKind::GameCardBadge))
            .is_ok()
    );
    assert!(
        m.authorize_hook("ui.slot", Some(&UiSlotKind::SidebarPage))
            .is_err()
    );
    assert!(
        m.authorize_hook("ui.action", Some(&UiSlotKind::GameCardBadge))
            .is_err()
    );
    m.events = Default::default();
    assert!(m.authorize_hook("metadata.resolve", None).is_ok());
}

#[cfg(test)]
#[test]
fn game_events_require_explicit_subscriptions_and_both_permissions() {
    let mut m: ExtensionManifest = serde_json::from_value(serde_json::json!({
        "manifest_version":1,"name":"Example","api_version":"1","version":"1.0.0",
        "id":"community.sessions","entry":"index.js",
        "permissions":{"library_read":true,"game_events":true}
    }))
    .unwrap();
    for hook in irori_helper_ipc::extension_events::GAME_EVENTS {
        assert!(m.authorize_hook(hook, None).is_err());
        m.events = serde_json::from_value(serde_json::json!([hook])).unwrap();
        assert!(m.authorize_hook(hook, None).is_ok());
        m.permissions.library_read = false;
        assert!(m.authorize_hook(hook, None).is_err());
        m.permissions.library_read = true;
        m.permissions.game_events = false;
        assert!(m.authorize_hook(hook, None).is_err());
        m.permissions.game_events = true;
        m.events = Default::default();
    }
}

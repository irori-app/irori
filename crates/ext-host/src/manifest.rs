//! Extension manifest schema and default-deny capability model for `irori-ext-host`.

use anyhow::{Result, bail};
use irori_helper_ipc::extension_events::{GAME_EVENTS, LIVE_EVENTS};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const SUPPORTED_MANIFEST_VERSION: u32 = 1;
pub const SUPPORTED_API_VERSION: &str = "1";
pub use irori_helper_ipc::extension_slot::UiSlotKind;
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;
pub const STORE_ADAPTER_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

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
    pub launch: Map<String, Value>,
    #[serde(default)]
    pub background: Map<String, Value>,
    #[serde(default)]
    pub extensions: Map<String, Value>,
    #[serde(default)]
    pub ui: Map<String, Value>,
}

fn flag(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn has_u64(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).and_then(Value::as_u64).is_some()
}
fn has_arr(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k)
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
}

impl ExtensionPermissions {
    fn has_read_games(&self) -> bool {
        self.library_read || self.library_read_scopes.iter().any(|s| s == "games")
    }
    fn can_observe_launch(&self) -> bool {
        flag(&self.launch, "observe") || (self.game_events && self.library_read)
    }
    fn can_hook_launch(&self) -> bool {
        flag(&self.launch, "hook") || self.pre_launch_hook || flag(&self.launch, "veto")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, Value>,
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
        if self.settings.len() > 48
            || self.settings.iter().any(|(k, v)| {
                k.is_empty()
                    || k.len() > 48
                    || matches!(k.as_str(), "constructor" | "prototype" | "__proto__")
                    || !k
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    || !valid_setting_value(v)
            })
        {
            bail!("invalid extension settings");
        }
        for host in &p.hosts {
            if !host.starts_with("https://") {
                bail!("extension host permission '{host}' must use https://");
            }
        }
        Ok(())
    }

    pub const fn heap_limit_bytes(&self) -> usize {
        if self.permissions.store_adapter {
            STORE_ADAPTER_MEMORY_LIMIT_BYTES
        } else {
            DEFAULT_MEMORY_LIMIT_BYTES
        }
    }

    pub fn authorize_hook(&self, hook: &str, requested_slot: Option<&UiSlotKind>) -> Result<()> {
        if !self.events.accepts(hook) {
            bail!("extension '{}' does not subscribe to '{hook}'", self.id);
        }
        let p = &self.permissions;
        let (ok, perm) = match hook {
            "metadata.resolve"
            | "metadata.find"
            | "metadata.fetch"
            | "metadata.test"
            | "collection.filter"
            | "library.loaded"
            | "games.changed"
            | "game.status_changed"
            | "game.uninstalled"
            | "achievement.unlocked"
            | "selection.changed" => (p.has_read_games(), "library_read"),
            "artwork.search" | "feed.items" => (!p.hosts.is_empty(), "hosts"),
            "launch.before" | "launch.after" => (p.can_hook_launch(), "pre_launch_hook"),
            "background.tick" => (
                has_u64(&p.background, "every_secs"),
                "background.every_secs",
            ),
            "background.playing" => (
                has_u64(&p.background, "playing_secs"),
                "background.playing_secs",
            ),
            "command.run" | "search.query" => (true, ""),
            "ui.slot" | "ui.action" => {
                let Some(slot) = requested_slot else {
                    bail!("'{hook}' requires a valid 'slot' parameter");
                };
                (p.ui_slots.contains(slot), "ui_slots")
            }
            "ui.surface" => (
                !p.ui_slots.is_empty() || flag(&p.ui, "desktop") || flag(&p.ui, "layout"),
                "ui",
            ),
            "game.started" | "game.stopped" | "session.recorded" => {
                (p.can_observe_launch(), "launch.observe")
            }
            name if GAME_EVENTS.contains(&name) => {
                (p.game_events && p.has_read_games(), "game_events")
            }
            "downloads.changed" => (p.downloads_read, "downloads_read"),
            "view.changed" => (flag(&p.ui, "desktop"), "ui.desktop"),
            "uri" => (self.contributes_uri, "contributes_uri"),
            "peer.data_changed" => (has_arr(&p.extensions, "read"), "extensions.read"),
            "ext.topic" => (has_arr(&p.extensions, "topics"), "extensions.topics"),
            name if LIVE_EVENTS.contains(&name) => (true, ""),
            other if other.starts_with("store.") => (p.store_adapter, "store_adapter"),
            other => bail!("unknown extension hook '{other}'"),
        };
        if !ok {
            bail!(
                "extension '{}' lacks '{perm}' permission for '{hook}'",
                self.id
            );
        }
        Ok(())
    }
}

fn valid_setting_value(v: &Value) -> bool {
    v.is_null()
        || v.is_boolean()
        || v.as_i64()
            .is_some_and(|n| (-100_000..=100_000).contains(&n))
        || v.as_str().is_some_and(|s| s.len() <= 2_048)
        || v.as_array().is_some_and(|a| {
            a.len() <= 48 && a.iter().all(|i| i.as_str().is_some_and(|s| s.len() <= 64))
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

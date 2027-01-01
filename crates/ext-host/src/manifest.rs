//! Extension manifest schema and default-deny capability model for
//! `irori-ext-host` (see `docs/EXTENSIONS.md` Section 3.2).

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// Supported extension manifest version.
pub const SUPPORTED_MANIFEST_VERSION: u32 = 1;
/// Supported extension API version.
pub const SUPPORTED_API_VERSION: &str = "1";

/// Declarative UI slot kinds an extension may request permission to render.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UiSlotKind {
    GameCardBadge,
    GamePageSection,
    SidebarPage,
    BigpictureShelf,
    Named { slot_id: String },
}

impl UiSlotKind {
    pub fn is_valid_named_id(id: &str) -> bool {
        (1..=48).contains(&id.len())
            && id.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
            })
    }
}

impl Serialize for UiSlotKind {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        match self {
            Self::GameCardBadge => serializer.serialize_str("game_card_badge"),
            Self::GamePageSection => serializer.serialize_str("game_page_section"),
            Self::SidebarPage => serializer.serialize_str("sidebar_page"),
            Self::BigpictureShelf => serializer.serialize_str("bigpicture_shelf"),
            Self::Named { slot_id } => serializer.serialize_str(&format!("slot:{slot_id}")),
        }
    }
}

impl<'de> Deserialize<'de> for UiSlotKind {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        match raw.as_str() {
            "game_card_badge" => Ok(Self::GameCardBadge),
            "game_page_section" => Ok(Self::GamePageSection),
            "sidebar_page" => Ok(Self::SidebarPage),
            "bigpicture_shelf" => Ok(Self::BigpictureShelf),
            other => {
                if let Some(slot_id) = other.strip_prefix("slot:")
                    && Self::is_valid_named_id(slot_id)
                {
                    return Ok(Self::Named {
                        slot_id: slot_id.to_owned(),
                    });
                }
                Err(serde::de::Error::custom(format!(
                    "unknown ui_slot `{other}`"
                )))
            }
        }
    }
}

/// Default per-extension heap memory ceiling (32 MiB).
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;
/// Elevated heap memory ceiling for `store_adapter` extensions (64 MiB).
pub const STORE_ADAPTER_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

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
        if !p.library_read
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
        if settings.len() > 24
            || settings.iter().any(|(key, v)| {
                key.is_empty()
                    || key.len() > 48
                    || matches!(key.as_str(), "constructor" | "prototype" | "__proto__")
                    || !key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    || !(v.is_boolean()
                        || v.as_i64().is_some_and(|n| (-10000..=10000).contains(&n))
                        || v.as_str().is_some_and(|s| s.len() <= 48))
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
        match hook {
            "metadata.resolve" | "collection.filter" => {
                if !self.permissions.library_read {
                    bail!(
                        "extension '{}' lacks 'library_read' permission for '{hook}'",
                        self.id
                    );
                }
            }
            "artwork.search" | "feed.items" => {
                if self.permissions.hosts.is_empty() {
                    bail!(
                        "extension '{}' lacks 'hosts' permission for '{hook}'",
                        self.id
                    );
                }
            }
            name if irori_helper_ipc::extension_events::GAME_EVENTS.contains(&name) => {
                if !self.permissions.game_events || !self.permissions.library_read {
                    bail!(
                        "extension '{}' lacks game_events or library_read for '{hook}'",
                        self.id
                    );
                }
            }
            "launch.before" => {
                if !self.permissions.pre_launch_hook {
                    bail!("extension '{}' lacks 'pre_launch_hook' permission", self.id);
                }
            }
            "ui.slot" | "ui.action" => {
                let Some(slot) = requested_slot else {
                    bail!("'{hook}' requires a valid 'slot' parameter");
                };
                if !self.permissions.ui_slots.contains(slot) {
                    bail!(
                        "extension '{}' lacks ui_slots permission for '{slot:?}'",
                        self.id
                    );
                }
            }
            other if other.starts_with("store.") => {
                if !self.permissions.store_adapter {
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

//! Optional hook subscriptions shared by the launcher and the extension
//! worker. This wire type narrows dispatch. It never conveys authority.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

/// Legacy v1 game notifications. Require explicit subscriptions and never wake
/// a version-one wildcard reader.
pub const GAME_EVENTS: [&str; 4] = [
    "game.started",
    "game.exited",
    "game.installed",
    "game.updated",
];

/// Full event catalog (18 lifecycle/UI events + legacy v1 + peer/inter-ext events).
/// Every live event requires an explicit subscription in `manifest.events`.
pub const LIVE_EVENTS: [&str; 22] = [
    "startup",
    "shutdown",
    "library.loaded",
    "games.changed",
    "game.status_changed",
    "game.installed",
    "game.uninstalled",
    "game.started",
    "game.stopped",
    "game.exited",
    "game.updated",
    "session.recorded",
    "achievement.unlocked",
    "selection.changed",
    "settings.changed",
    "uri",
    "mode.changed",
    "page.changed",
    "view.changed",
    "downloads.changed",
    "peer.data_changed",
    "ext.topic",
];

/// Scheduled and extended lifecycle hooks (require explicit opt-in or permissions).
pub const EXTENDED_HOOKS: [&str; 9] = [
    "launch.after",
    "background.tick",
    "background.playing",
    "command.run",
    "metadata.find",
    "metadata.fetch",
    "metadata.test",
    "ui.surface",
    "search.query",
];

/// True when `name` is a live event or opt-in extended hook that must never wake
/// a legacy v1 manifest without an explicit `events` declaration.
pub(crate) fn is_opt_in_event(name: &str) -> bool {
    LIVE_EVENTS.contains(&name) || EXTENDED_HOOKS.contains(&name)
}

/// Wire revision 1. Bit positions are stable across helper upgrades.
/// Store requests route to their explicit account and never use this index.
const OBSERVED: [&str; 7] = [
    "metadata.resolve",
    "collection.filter",
    "artwork.search",
    "feed.items",
    "launch.before",
    "ui.slot",
    "ui.action",
];

pub fn observed_hook_bit(name: &str) -> u8 {
    OBSERVED
        .iter()
        .position(|n| *n == name)
        .map_or(0, |i| 1 << i)
}

/// Absent on legacy manifests. An explicit empty array opts out of every hook.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ExtensionEvents(Option<BTreeSet<String>>);

impl ExtensionEvents {
    pub fn is_legacy(&self) -> bool {
        self.0.is_none()
    }

    pub fn accepts(&self, name: &str) -> bool {
        if self.is_legacy() && is_opt_in_event(name) {
            return false;
        }
        self.0.as_ref().is_none_or(|events| {
            events.contains(name) || (name.starts_with("store.") && events.contains("store.*"))
        })
    }

    pub fn declared(&self) -> impl Iterator<Item = &str> {
        self.0.iter().flatten().map(String::as_str)
    }
}

impl<'de> Deserialize<'de> for ExtensionEvents {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let names = Vec::<String>::deserialize(d)?;
        if names.len() > 64 {
            return Err(D::Error::custom(
                "events must contain at most 64 hook names",
            ));
        }
        let mut events = BTreeSet::new();
        for name in names {
            if !is_opt_in_event(name.as_str())
                && !matches!(
                    name.as_str(),
                    "metadata.resolve"
                        | "artwork.search"
                        | "feed.items"
                        | "collection.filter"
                        | "launch.before"
                        | "ui.slot"
                        | "ui.action"
                        | "store.*"
                )
                && !name.strip_prefix("store.").is_some_and(|suffix| {
                    !suffix.is_empty()
                        && suffix.len() <= 64
                        && suffix.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
                })
            {
                return Err(D::Error::custom("unsupported extension event name"));
            }
            if !events.insert(name) {
                return Err(D::Error::custom("duplicate extension event"));
            }
        }
        Ok(Self(Some(events)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_events_require_an_implicit_legacy_manifest_to_opt_in() {
        for name in GAME_EVENTS {
            assert_eq!(observed_hook_bit(name), 0);
            assert!(!ExtensionEvents::default().accepts(name));
            let sub: ExtensionEvents = serde_json::from_value(serde_json::json!([name])).unwrap();
            assert!(sub.accepts(name));
            assert!(!sub.accepts("launch.before"));
        }
        assert!(serde_json::from_str::<ExtensionEvents>(r#"["game.*"]"#).is_err());
    }

    #[test]
    fn absence_is_compatible_and_explicit_subscriptions_only_narrow() {
        assert!(ExtensionEvents::default().accepts("feed.items"));
        let empty: ExtensionEvents = serde_json::from_str("[]").unwrap();
        assert!(!empty.accepts("feed.items"));
        let store: ExtensionEvents = serde_json::from_str(r#"["store.*","ui.slot"]"#).unwrap();
        assert!(store.accepts("store.games"));
        assert!(store.accepts("ui.slot"));
        assert!(!store.accepts("ui.action"));
        for bad in [
            "null",
            r#"["ui.slot","ui.slot"]"#,
            r#"["metadata.reslove"]"#,
            r#"["*"]"#,
        ] {
            assert!(serde_json::from_str::<ExtensionEvents>(bad).is_err());
        }
    }
}

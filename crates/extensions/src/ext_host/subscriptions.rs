use super::{ExtHostManager, ExtensionManifest};

impl ExtensionManifest {
    /// True when the extension declares UI slots without store-adapter,
    /// metadata-write, or pre-launch capabilities (30 s hibernation TTL).
    pub fn is_ui_only(&self) -> bool {
        !self.permissions.ui_slots.is_empty()
            && !self.permissions.store_adapter
            && !self.permissions.metadata_write
            && !self.permissions.pre_launch_hook
    }
}

impl ExtensionManifest {
    /// Permissions and subscriptions are independent. Legacy extensions
    /// continue using their permission set when no events are declared.
    pub fn permits_event(&self, event: &str) -> bool {
        let p = &self.permissions;
        match event {
            "metadata.resolve" | "collection.filter" => p.library_read,
            "artwork.search" | "feed.items" => !p.hosts.is_empty(),
            "launch.before" => p.pre_launch_hook,
            "ui.slot" | "ui.action" => !p.ui_slots.is_empty(),
            other => other.starts_with("store.") && p.store_adapter,
        }
    }

    pub(super) fn dispatch_keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        for event in [
            "metadata.resolve",
            "collection.filter",
            "artwork.search",
            "feed.items",
            "launch.before",
        ] {
            if self.events.accepts(event) && self.permits_event(event) {
                keys.push(event.to_owned());
            }
        }
        for event in ["ui.slot", "ui.action"] {
            if self.events.accepts(event) {
                keys.extend(
                    self.permissions
                        .ui_slots
                        .iter()
                        .map(|slot| format!("{event}/{slot}")),
                );
            }
        }
        keys
    }
}

impl ExtHostManager {
    /// None means an enabled extension still needs lazy grant verification.
    pub fn registered_ui_slot(&self, key: &super::WorkerKey, slot: &str) -> Option<bool> {
        self.pool.ui_event(key, "ui.slot", slot)
    }

    pub(crate) fn can_handle_action(&self, key: &super::WorkerKey, slot: &str) -> bool {
        !self.is_suppressed()
            && self.enabled.lock().contains(&key.ext_id)
            && !self.auto_disabled.lock().contains(&key.ext_id)
            && self.pool.ui_event(key, "ui.action", slot) == Some(true)
    }

    pub(crate) fn subscribers(&self, event: &str) -> Vec<ExtensionManifest> {
        if self.is_suppressed() {
            return Vec::new();
        }
        let mut candidates = self.pool.subscribers(event);
        if !candidates.is_empty() {
            let enabled = self.enabled.lock();
            let disabled = self.auto_disabled.lock();
            candidates.retain(|m| enabled.contains(&m.id) && !disabled.contains(&m.id));
        }
        candidates
    }
}

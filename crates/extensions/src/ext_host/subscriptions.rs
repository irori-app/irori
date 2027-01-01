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
            name if irori_helper_ipc::extension_events::GAME_EVENTS.contains(&name) => {
                p.game_events && p.library_read
            }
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
        if self.permissions.game_events && self.permissions.library_read {
            keys.extend(
                irori_helper_ipc::extension_events::GAME_EVENTS
                    .into_iter()
                    .filter(|name| self.events.accepts(name))
                    .map(str::to_owned),
            );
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

    pub fn can_handle_action(&self, key: &super::WorkerKey, slot: &str) -> bool {
        !self.is_suppressed()
            && self.enabled.lock().contains(&key.ext_id)
            && !self.auto_disabled.lock().contains(&key.ext_id)
            && self.pool.ui_event(key, "ui.action", slot) == Some(true)
    }

    /// IDs with both an explicit game notification subscription and a live
    /// permission grant. Nothing is loaded to answer this query.
    pub fn game_event_subscribers(&self, name: &str) -> Vec<(String, String)> {
        if !irori_helper_ipc::extension_events::GAME_EVENTS.contains(&name) {
            return Vec::new();
        }
        self.subscribers(name)
            .into_iter()
            .map(|m| (m.id, m.version))
            .collect()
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

impl ExtHostManager {
    /// Index a verified, enabled extension without retaining its JavaScript or
    /// starting a process. Only explicit non-UI subscriptions need this early
    /// registration. Legacy and UI-only bundles keep their normal lazy paths.
    pub fn index_installed_subscriptions(&self, manifest: ExtensionManifest) {
        if manifest.events.is_legacy()
            || self.is_auto_disabled(&manifest.id)
            || self.dev_session_grant(&manifest.id).is_some()
            || !manifest.events.declared().any(|event| {
                !event.starts_with("ui.")
                    && !event.starts_with("store.")
                    && manifest.permits_event(event)
            })
        {
            return;
        }
        let id = manifest.id.clone();
        self.pool
            .register(super::WorkerKey::default_slot(&id), manifest, None);
        self.enabled.lock().insert(id);
        self.queries.invalidate();
    }
}

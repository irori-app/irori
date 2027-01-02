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
            "metadata.resolve" | "metadata.find" | "metadata.fetch" | "metadata.test"
            | "collection.filter" => {
                p.has_library_read(irori_addon_options::LibraryReadScope::Games)
            }
            "artwork.search" | "feed.items" => !p.hosts.is_empty(),
            "launch.before" | "launch.after" => p.can_hook_launch(),
            "background.tick" => p.background.every_secs.is_some(),
            "background.playing" => p.background.playing_secs.is_some(),
            "command.run" | "search.query" => true,
            "game.started" | "game.stopped" | "session.recorded" => p.can_observe_launch(),
            name if irori_helper_ipc::extension_events::GAME_EVENTS.contains(&name) => {
                p.game_events && p.has_library_read(irori_addon_options::LibraryReadScope::Games)
            }
            "library.loaded"
            | "games.changed"
            | "game.status_changed"
            | "game.uninstalled"
            | "achievement.unlocked"
            | "selection.changed" => {
                p.has_library_read(irori_addon_options::LibraryReadScope::Games)
            }
            "downloads.changed" => p.downloads_read,
            "view.changed" => p.ui.desktop,
            "uri" => p.contributes_uri,
            "peer.data_changed" => !p.extensions.read.is_empty(),
            "ext.topic" => !p.extensions.topics.is_empty(),
            "startup" | "shutdown" | "settings.changed" | "mode.changed" | "page.changed" => true,
            "ui.slot" | "ui.action" => !p.ui_slots.is_empty(),
            "ui.surface" => !p.ui_slots.is_empty() || p.ui.desktop || p.ui.layout,
            other => other.starts_with("store.") && p.store_adapter,
        }
    }

    pub(super) fn dispatch_keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        for event in [
            "metadata.resolve",
            "metadata.find",
            "metadata.fetch",
            "metadata.test",
            "collection.filter",
            "artwork.search",
            "feed.items",
            "launch.before",
            "launch.after",
            "background.tick",
            "background.playing",
            "command.run",
            "search.query",
        ] {
            if self.events.accepts(event) && self.permits_event(event) {
                keys.push(event.to_owned());
            }
        }
        for name in irori_helper_ipc::extension_events::LIVE_EVENTS {
            if self.events.accepts(name) && self.permits_event(name) {
                keys.push(name.to_owned());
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

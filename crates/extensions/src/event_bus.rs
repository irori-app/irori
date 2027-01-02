//! Coalescing 18-event extension bus with echo-loop suppression and a
//! zero-idle-CPU `Notify`-based background/playing scheduler.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::{StreamExt as _, stream};
use irori_addon_options::LibraryReadScope;
use irori_core::cmd_spec::CancellationToken;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ext_host::{ExtHostManager, ExtensionManifest, WorkerKey};

/// Placeholder route reported when the user visits another extension's page.
pub const OTHER_EXTENSION_ROUTE: &str = "extension";
const MAX_QUEUE_LEN: usize = 128;
const MAX_COALESCED_KEYS: usize = 2_000;
const EVENT_DELIVERY_TIMEOUT: Duration = Duration::from_secs(4);
const EVENT_CALL_TIMEOUT_MS: u64 = 1_500;
const DOWNLOADS_PROGRESS_MIN_GAP: Duration = Duration::from_secs(1);

/// Mask routes belonging to other extensions so an extension never discovers
/// what other extensions the user has installed.
pub(crate) fn route_seen_by(route: &str, ext_id: &str) -> String {
    match route.strip_prefix("ext:") {
        Some(rest) if rest.split_once('/').is_some_and(|(id, _)| id == ext_id) => route.to_owned(),
        Some(_) => OTHER_EXTENSION_ROUTE.to_owned(),
        None => route.to_owned(),
    }
}

/// Origin of a library mutation, used to suppress extension echo loops.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventCause {
    User,
    Sync,
    Import,
    Store,
    Metadata,
    Ext(String),
}

impl EventCause {
    pub fn wire_string(&self) -> String {
        match self {
            Self::User => "user".into(),
            Self::Sync => "sync".into(),
            Self::Import => "import".into(),
            Self::Store => "store".into(),
            Self::Metadata => "metadata".into(),
            Self::Ext(id) => format!("ext:{id}"),
        }
    }

    pub fn ext_id(&self) -> Option<&str> {
        match self {
            Self::Ext(id) => Some(id.as_str()),
            _ => None,
        }
    }
}

/// Sanitized download queue change delivered on `downloads.changed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DownloadsEventPayload {
    pub state: String,
    pub paused: bool,
    pub queued: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_bps: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_secs: Option<u64>,
    /// True for progress ticks (subject to <= 1 Hz coalescing); false for state transitions.
    #[serde(skip)]
    pub progress_only: bool,
}

impl DownloadsEventPayload {
    pub fn to_wire(&self, include_title: bool, current_visible: bool) -> Value {
        let current = if current_visible {
            self.current_key.as_ref().map(|key| {
                let mut obj = json!({
                    "key": key,
                    "percent": self.percent,
                    "speed_bps": self.speed_bps,
                    "eta_secs": self.eta_secs,
                });
                if include_title && let Some(title) = &self.current_title {
                    obj["title"] = Value::String(title.clone());
                }
                obj
            })
        } else {
            None
        };
        json!({
            "state": self.state,
            "paused": self.paused,
            "queued": self.queued,
            "current": current,
        })
    }
}

/// All 18 lifecycle/UI events plus legacy v1 aliases and peer/inter-ext events.
#[derive(Debug, Clone, PartialEq)]
pub enum ExtEvent {
    Startup,
    Shutdown,
    LibraryLoaded,
    GamesChanged {
        keys: Vec<String>,
        changed: Vec<String>,
        cause: EventCause,
    },
    GameStatusChanged {
        key: String,
        from: Option<String>,
        to: Option<String>,
        cause: EventCause,
    },
    GameInstalled {
        key: String,
    },
    GameUninstalled {
        key: String,
    },
    GameStarted {
        key: String,
    },
    GameStopped {
        key: String,
        duration_secs: u64,
        crashed: bool,
    },
    GameExited {
        key: String,
        seconds: u64,
        crashed: bool,
    },
    GameUpdated {
        key: String,
    },
    SessionRecorded {
        key: String,
        duration_secs: u64,
    },
    AchievementUnlocked {
        key: String,
        achievement_id: String,
        name: String,
        by: Option<String>,
    },
    SelectionChanged {
        keys: Vec<String>,
    },
    SettingsChanged {
        ext_id: String,
        keys: Vec<String>,
    },
    Uri {
        ext_id: String,
        path: String,
        query: BTreeMap<String, String>,
    },
    ModeChanged {
        mode: String,
    },
    PageChanged {
        route: String,
    },
    ViewChanged(Value),
    DownloadsChanged(DownloadsEventPayload),
    PeerDataChanged {
        ext_id: String,
        keys: Vec<String>,
        game_keys: Vec<String>,
    },
    ExtTopic {
        from: String,
        topic: String,
        payload: Value,
    },
}

mod scheduler;
pub use scheduler::ExtensionScheduler;

impl ExtEvent {
    pub fn from_batch(
        ext_id: &str,
        keys: Vec<String>,
        changed: Vec<String>,
        statuses: Vec<(String, Option<String>, Option<String>)>,
    ) -> Vec<Self> {
        let cause = EventCause::Ext(ext_id.to_owned());
        let mut out = Vec::with_capacity(1 + statuses.len());
        out.push(Self::GamesChanged {
            keys,
            changed,
            cause: cause.clone(),
        });
        for (key, from, to) in statuses {
            out.push(Self::GameStatusChanged {
                key,
                from,
                to,
                cause: cause.clone(),
            });
        }
        out
    }

    pub fn for_game_change(key: String, change: crate::hooks::game_events::Change) -> Vec<Self> {
        use crate::hooks::game_events::Change;
        match change {
            Change::Started => vec![Self::GameStarted { key }],
            Change::Exited { seconds, crashed } => {
                let mut out = vec![Self::GameStopped {
                    key: key.clone(),
                    duration_secs: seconds,
                    crashed,
                }];
                if !crashed && seconds > 0 {
                    out.push(Self::SessionRecorded {
                        key,
                        duration_secs: seconds,
                    });
                }
                out
            }
            Change::Installed => vec![Self::GameInstalled { key }],
            Change::Updated => vec![Self::GameUpdated { key }],
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::Shutdown => "shutdown",
            Self::LibraryLoaded => "library.loaded",
            Self::GamesChanged { .. } => "games.changed",
            Self::GameStatusChanged { .. } => "game.status_changed",
            Self::GameInstalled { .. } => "game.installed",
            Self::GameUninstalled { .. } => "game.uninstalled",
            Self::GameStarted { .. } => "game.started",
            Self::GameStopped { .. } => "game.stopped",
            Self::GameExited { .. } => "game.exited",
            Self::GameUpdated { .. } => "game.updated",
            Self::SessionRecorded { .. } => "session.recorded",
            Self::AchievementUnlocked { .. } => "achievement.unlocked",
            Self::SelectionChanged { .. } => "selection.changed",
            Self::SettingsChanged { .. } => "settings.changed",
            Self::Uri { .. } => "uri",
            Self::ModeChanged { .. } => "mode.changed",
            Self::PageChanged { .. } => "page.changed",
            Self::ViewChanged(_) => "view.changed",
            Self::DownloadsChanged(_) => "downloads.changed",
            Self::PeerDataChanged { .. } => "peer.data_changed",
            Self::ExtTopic { .. } => "ext.topic",
        }
    }

    pub fn payload_for(
        &self,
        manifest: &ExtensionManifest,
        current_download_visible: bool,
    ) -> Value {
        match self {
            Self::Startup | Self::Shutdown | Self::LibraryLoaded => json!({}),
            Self::GamesChanged {
                keys,
                changed,
                cause,
            } => json!({
                "keys": keys,
                "changed": changed,
                "cause": cause.wire_string(),
            }),
            Self::GameStatusChanged {
                key,
                from,
                to,
                cause,
            } => json!({
                "key": key,
                "from": from,
                "to": to,
                "cause": cause.wire_string(),
            }),
            Self::GameInstalled { key }
            | Self::GameUninstalled { key }
            | Self::GameStarted { key }
            | Self::GameUpdated { key } => json!({ "key": key }),
            Self::GameStopped {
                key,
                duration_secs,
                crashed,
            } => json!({
                "key": key,
                "duration_secs": duration_secs,
                "durationSecs": duration_secs,
                "crashed": crashed,
            }),
            Self::GameExited {
                key,
                seconds,
                crashed,
            } => {
                let (runner, app) = key.split_once(':').unwrap_or(("", key.as_str()));
                json!({
                    "key": key,
                    "runner": runner,
                    "app_name": app,
                    "seconds": seconds,
                    "crashed": crashed,
                })
            }
            Self::SessionRecorded { key, duration_secs } => json!({
                "key": key,
                "duration_secs": duration_secs,
                "durationSecs": duration_secs,
            }),
            Self::AchievementUnlocked {
                key,
                achievement_id,
                name,
                ..
            } => json!({
                "key": key,
                "achievement_id": achievement_id,
                "achievementId": achievement_id,
                "name": name,
            }),
            Self::SelectionChanged { keys } => json!({ "keys": keys }),
            Self::SettingsChanged { keys, .. } => json!({ "keys": keys }),
            Self::Uri { path, query, .. } => json!({ "path": path, "query": query }),
            Self::ModeChanged { mode } => json!({ "mode": mode }),
            Self::PageChanged { route } => json!({ "route": route_seen_by(route, &manifest.id) }),
            Self::ViewChanged(view) => view.clone(),
            Self::DownloadsChanged(dl) => dl.to_wire(
                manifest
                    .permissions
                    .has_library_read(LibraryReadScope::Games),
                current_download_visible,
            ),
            Self::PeerDataChanged {
                ext_id,
                keys,
                game_keys,
            } => json!({
                "extension": ext_id,
                "keys": keys,
                "game_keys": game_keys,
            }),
            Self::ExtTopic {
                from,
                topic,
                payload,
            } => json!({
                "from": from,
                "topic": topic,
                "payload": payload,
            }),
        }
    }

    /// True if this event is eligible for `manifest` (subscription, targeting,
    /// echo-loop suppression, and granular permission gates).
    pub fn should_deliver_to(&self, manifest: &ExtensionManifest) -> bool {
        if !manifest.events.accepts(self.name()) {
            return false;
        }
        // Targeted events only reach their target.
        match self {
            Self::SettingsChanged { ext_id, .. } if ext_id != &manifest.id => return false,
            Self::Uri { ext_id, .. } => {
                return ext_id == &manifest.id && manifest.permissions.contributes_uri;
            }
            Self::PeerDataChanged { ext_id, .. } => {
                return ext_id != &manifest.id
                    && crate::data_bus::permits_peer_spec(
                        &manifest.permissions.extensions.read,
                        ext_id,
                        None,
                    );
            }
            Self::ExtTopic { from, .. } => {
                return from != &manifest.id
                    && crate::data_bus::permits_peer_spec(
                        &manifest.permissions.extensions.topics,
                        from,
                        None,
                    );
            }
            _ => {}
        }

        // Echo-loop suppression: never echo an extension's own library/unlock mutations.
        match self {
            Self::GamesChanged { cause, .. } | Self::GameStatusChanged { cause, .. }
                if cause.ext_id() == Some(manifest.id.as_str()) =>
            {
                return false;
            }
            Self::AchievementUnlocked { by: Some(by), .. } if by == &manifest.id => {
                return false;
            }
            _ => {}
        }

        let p = &manifest.permissions;
        match self {
            Self::Startup
            | Self::Shutdown
            | Self::SettingsChanged { .. }
            | Self::ModeChanged { .. }
            | Self::PageChanged { .. } => true,
            Self::ViewChanged(_) => p.ui.desktop,
            Self::DownloadsChanged(_) => p.downloads_read,
            Self::GameStarted { .. } | Self::GameStopped { .. } | Self::SessionRecorded { .. } => {
                p.can_observe_launch()
            }
            Self::GameExited { .. } | Self::GameUpdated { .. } => {
                p.game_events && p.has_library_read(LibraryReadScope::Games)
            }
            Self::LibraryLoaded
            | Self::GamesChanged { .. }
            | Self::GameStatusChanged { .. }
            | Self::GameInstalled { .. }
            | Self::GameUninstalled { .. }
            | Self::AchievementUnlocked { .. }
            | Self::SelectionChanged { .. } => p.has_library_read(LibraryReadScope::Games),
            Self::Uri { .. } | Self::PeerDataChanged { .. } | Self::ExtTopic { .. } => true,
        }
    }

    /// Filter out hidden/non-visible games from game-bearing events.
    /// Returns `None` if all referenced games are invisible (event dropped).
    pub fn visible_to(&self, visible: &dyn Fn(&str) -> bool) -> Option<Self> {
        match self {
            Self::GamesChanged {
                keys,
                changed,
                cause,
            } => {
                if keys.is_empty() {
                    return Some(self.clone());
                }
                let filtered: Vec<String> = keys.iter().filter(|k| visible(k)).cloned().collect();
                (!filtered.is_empty()).then(|| Self::GamesChanged {
                    keys: filtered,
                    changed: changed.clone(),
                    cause: cause.clone(),
                })
            }
            Self::SelectionChanged { keys } => {
                if keys.is_empty() {
                    return Some(self.clone());
                }
                let filtered: Vec<String> = keys.iter().filter(|k| visible(k)).cloned().collect();
                (!filtered.is_empty()).then_some(Self::SelectionChanged { keys: filtered })
            }
            Self::PeerDataChanged {
                ext_id,
                keys,
                game_keys,
            } => {
                if game_keys.is_empty() {
                    return Some(self.clone());
                }
                let filtered: Vec<String> =
                    game_keys.iter().filter(|k| visible(k)).cloned().collect();
                (!filtered.is_empty()).then(|| Self::PeerDataChanged {
                    ext_id: ext_id.clone(),
                    keys: keys.clone(),
                    game_keys: filtered,
                })
            }
            Self::GameStatusChanged { key, .. }
            | Self::GameInstalled { key }
            | Self::GameUninstalled { key }
            | Self::GameStarted { key }
            | Self::GameStopped { key, .. }
            | Self::GameExited { key, .. }
            | Self::GameUpdated { key }
            | Self::SessionRecorded { key, .. }
            | Self::AchievementUnlocked { key, .. } => visible(key).then(|| self.clone()),
            _ => Some(self.clone()),
        }
    }

    fn coalesce_into(&mut self, incoming: &Self) -> bool {
        match (self, incoming) {
            (
                Self::GamesChanged {
                    keys,
                    changed,
                    cause,
                },
                Self::GamesChanged {
                    keys: in_keys,
                    changed: in_changed,
                    cause: in_cause,
                },
            ) if cause == in_cause => {
                merge_unique(keys, in_keys, MAX_COALESCED_KEYS);
                merge_unique(changed, in_changed, 64);
                true
            }
            (
                Self::SettingsChanged { ext_id, keys },
                Self::SettingsChanged {
                    ext_id: in_id,
                    keys: in_keys,
                },
            ) if ext_id == in_id => {
                merge_unique(keys, in_keys, 64);
                true
            }
            (Self::SelectionChanged { keys }, Self::SelectionChanged { keys: in_keys }) => {
                *keys = in_keys.clone();
                true
            }
            (Self::PageChanged { route }, Self::PageChanged { route: in_route }) => {
                *route = in_route.clone();
                true
            }
            (Self::ModeChanged { mode }, Self::ModeChanged { mode: in_mode }) => {
                *mode = in_mode.clone();
                true
            }
            (Self::ViewChanged(view), Self::ViewChanged(in_view)) => {
                *view = in_view.clone();
                true
            }
            (Self::DownloadsChanged(dl), Self::DownloadsChanged(in_dl)) => {
                let keep_immediate = !dl.progress_only || !in_dl.progress_only;
                *dl = in_dl.clone();
                dl.progress_only = !keep_immediate;
                true
            }
            (
                Self::PeerDataChanged {
                    ext_id,
                    keys,
                    game_keys,
                },
                Self::PeerDataChanged {
                    ext_id: in_id,
                    keys: in_keys,
                    game_keys: in_games,
                },
            ) if ext_id == in_id => {
                merge_unique(keys, in_keys, 64);
                merge_unique(game_keys, in_games, MAX_COALESCED_KEYS);
                true
            }
            _ => false,
        }
    }
}

fn merge_unique(dst: &mut Vec<String>, src: &[String], cap: usize) {
    let mut seen: HashSet<String> = dst.iter().cloned().collect();
    for item in src {
        if dst.len() >= cap {
            break;
        }
        if seen.insert(item.clone()) {
            dst.push(item.clone());
        }
    }
}

/// Visibility predicate `(game_key, ext_has_hidden_scope) -> bool`.
pub type VisibilityCheck = Arc<dyn Fn(&str, bool) -> bool + Send + Sync>;

#[derive(Default)]
struct QueueState {
    pending: VecDeque<ExtEvent>,
    draining: bool,
    last_download_progress_at: Option<Instant>,
}

/// Bounded coalescing extension event bus with zero idle background tasks.
#[derive(Default)]
pub struct ExtensionEventBus {
    state: Mutex<QueueState>,
}

impl ExtensionEventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Push `event` into the coalescing queue. Returns a drain future only when
    /// the bus transitions from idle to draining (and at least one enabled
    /// extension can receive `event`), preserving 0% idle CPU when unused.
    pub fn enqueue(
        self: &Arc<Self>,
        host: &Arc<ExtHostManager>,
        event: ExtEvent,
        visibility: VisibilityCheck,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        if host.is_suppressed() {
            return None;
        }
        let has_target = host
            .enabled_manifests()
            .iter()
            .any(|m| event.should_deliver_to(m));
        if !has_target {
            return None;
        }

        let start_drain = {
            let mut st = self.state.lock();
            if let ExtEvent::DownloadsChanged(ref dl) = event
                && dl.progress_only
                && st
                    .last_download_progress_at
                    .is_some_and(|t| t.elapsed() < DOWNLOADS_PROGRESS_MIN_GAP)
            {
                // Coalesce into existing queued DownloadsChanged if present; otherwise rate-limit.
                if let Some(existing) = st
                    .pending
                    .iter_mut()
                    .rev()
                    .find(|e| matches!(e, ExtEvent::DownloadsChanged(_)))
                {
                    existing.coalesce_into(&event);
                }
                return None;
            }
            let coalesced = st
                .pending
                .iter_mut()
                .rev()
                .any(|existing| existing.coalesce_into(&event));
            if !coalesced {
                if st.pending.len() >= MAX_QUEUE_LEN {
                    tracing::warn!(
                        event = event.name(),
                        "extension event bus queue full, dropping event"
                    );
                    return None;
                }
                st.pending.push_back(event);
            }
            !std::mem::replace(&mut st.draining, true)
        };

        if !start_drain {
            return None;
        }
        let bus = Arc::clone(self);
        let host = Arc::clone(host);
        Some(async move {
            bus.drain_loop(host, visibility).await;
        })
    }

    /// Pending event count (for diagnostics and tests).
    pub fn pending_len(&self) -> usize {
        self.state.lock().pending.len()
    }

    async fn drain_loop(self: Arc<Self>, host: Arc<ExtHostManager>, visibility: VisibilityCheck) {
        loop {
            let next = {
                let mut st = self.state.lock();
                let ev = st.pending.pop_front();
                if ev.is_none() {
                    st.draining = false;
                } else if let Some(ExtEvent::DownloadsChanged(ref dl)) = ev
                    && dl.progress_only
                {
                    st.last_download_progress_at = Some(Instant::now());
                }
                ev
            };
            let Some(event) = next else { return };
            if host.is_suppressed() {
                continue;
            }
            let hook = event.name();
            let recipients: Vec<ExtensionManifest> = host
                .enabled_manifests()
                .into_iter()
                .filter(|m| event.should_deliver_to(m))
                .collect();
            if recipients.is_empty() {
                continue;
            }
            let cancel = CancellationToken::new();
            let deliver = stream::iter(recipients).for_each_concurrent(4, |manifest| {
                let host = Arc::clone(&host);
                let token = cancel.child_token();
                let event = event.clone();
                let visibility = Arc::clone(&visibility);
                async move {
                    let can_hidden = manifest
                        .permissions
                        .has_library_read(LibraryReadScope::Hidden);
                    let Some(filtered) =
                        event.visible_to(&|game_key| visibility(game_key, can_hidden))
                    else {
                        return;
                    };
                    let dl_visible = match &filtered {
                        ExtEvent::DownloadsChanged(dl) => dl
                            .current_key
                            .as_deref()
                            .is_none_or(|k| visibility(k, can_hidden)),
                        _ => true,
                    };
                    let payload = filtered.payload_for(&manifest, dl_visible);
                    let key = WorkerKey::default_slot(&manifest.id);
                    if let Err(err) = host
                        .invoke_hook_for_slot(
                            &key,
                            hook,
                            payload,
                            None,
                            Some(EVENT_CALL_TIMEOUT_MS),
                            token,
                        )
                        .await
                    {
                        tracing::debug!(ext_id = %manifest.id, hook, "event delivery failed: {err:#}");
                    }
                }
            });
            if tokio::time::timeout(EVENT_DELIVERY_TIMEOUT, deliver)
                .await
                .is_err()
            {
                cancel.cancel();
                tracing::warn!(hook, "extension event delivery timed out");
            }
        }
    }
}

#[cfg(test)]
#[path = "event_bus_tests.rs"]
mod tests;

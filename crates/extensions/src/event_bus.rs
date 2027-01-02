//! Coalescing 18-event extension bus with echo-loop suppression, strict
//! `semver::VersionReq` peer checks, and zero idle CPU.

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

mod scheduler;
pub use scheduler::ExtensionScheduler;

pub const OTHER_EXTENSION_ROUTE: &str = "extension";
const MAX_QUEUE_LEN: usize = 128;
const MAX_COALESCED_KEYS: usize = 2_000;
const EVENT_DELIVERY_TIMEOUT: Duration = Duration::from_secs(4);
const EVENT_CALL_TIMEOUT_MS: u64 = 1_500;
const DOWNLOADS_PROGRESS_MIN_GAP: Duration = Duration::from_secs(1);

pub(crate) fn route_seen_by(route: &str, ext_id: &str) -> String {
    match route.strip_prefix("ext:") {
        Some(rest) if rest.split('/').next() == Some(ext_id) => route.to_owned(),
        Some(_) => OTHER_EXTENSION_ROUTE.to_owned(),
        None => route.to_owned(),
    }
}

/// Origin of a state mutation used for echo-loop suppression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventCause {
    User,
    Sync,
    Ext(String),
}

impl EventCause {
    pub fn wire_value(&self) -> String {
        match self {
            Self::User => "user".into(),
            Self::Sync => "sync".into(),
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
    #[serde(skip)]
    pub progress_only: bool,
}

impl DownloadsEventPayload {
    pub fn to_wire(&self, include_title: bool, current_visible: bool) -> Value {
        let current = current_visible
            .then(|| {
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
            })
            .flatten();
        json!({ "state": self.state, "paused": self.paused, "queued": self.queued, "current": current })
    }
}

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
        duration_secs: u64,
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
        version: Option<String>,
        keys: Vec<String>,
        game_keys: Vec<String>,
    },
    ExtTopic {
        from: String,
        topic: String,
        payload: Value,
    },
}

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

    /// True if `manifest` is permitted to receive this event (including echo-loop
    /// suppression and `semver::VersionReq` peer checks).
    pub fn allowed_for(&self, manifest: &ExtensionManifest) -> bool {
        let p = &manifest.permissions;
        let id = manifest.id.as_str();
        match self {
            Self::Startup
            | Self::Shutdown
            | Self::ModeChanged { .. }
            | Self::PageChanged { .. } => true,
            Self::SettingsChanged { ext_id, .. } => ext_id == id,
            Self::Uri { ext_id, .. } => ext_id == id && p.contributes_uri,
            Self::LibraryLoaded
            | Self::GameInstalled { .. }
            | Self::GameUninstalled { .. }
            | Self::GameUpdated { .. }
            | Self::SelectionChanged { .. } => p.has_library_read(LibraryReadScope::Games),
            Self::GamesChanged { cause, .. } | Self::GameStatusChanged { cause, .. } => {
                p.has_library_read(LibraryReadScope::Games) && cause.ext_id() != Some(id)
            }
            Self::GameStarted { .. } | Self::GameStopped { .. } | Self::GameExited { .. } => {
                p.can_observe_launch()
            }
            Self::SessionRecorded { .. } => {
                p.has_library_read(LibraryReadScope::Activity) || p.can_observe_launch()
            }
            Self::AchievementUnlocked { by, .. } => {
                p.can_read_achievements() && by.as_deref() != Some(id)
            }
            Self::ViewChanged(_) => p.ui.desktop,
            Self::DownloadsChanged(_) => p.can_read_downloads(),
            Self::PeerDataChanged {
                ext_id, version, ..
            } => {
                ext_id != id
                    && crate::data_bus::permits_peer_spec(
                        &p.extensions.read,
                        ext_id,
                        version.as_deref(),
                    )
            }
            Self::ExtTopic { from, .. } => {
                from != id && crate::data_bus::permits_peer_spec(&p.extensions.topics, from, None)
            }
        }
    }

    /// Filter out hidden games the target extension cannot see (`None` drops event).
    pub fn filter_for_visibility(
        &self,
        can_hidden: bool,
        is_visible: &dyn Fn(&str, bool) -> bool,
    ) -> Option<Self> {
        match self {
            Self::GameStatusChanged { key, .. }
            | Self::GameInstalled { key }
            | Self::GameUninstalled { key }
            | Self::GameStarted { key }
            | Self::GameStopped { key, .. }
            | Self::GameExited { key, .. }
            | Self::GameUpdated { key }
            | Self::SessionRecorded { key, .. }
            | Self::AchievementUnlocked { key, .. } => {
                is_visible(key, can_hidden).then(|| self.clone())
            }
            Self::GamesChanged {
                keys,
                changed,
                cause,
            } => {
                let kept: Vec<String> = keys
                    .iter()
                    .filter(|k| is_visible(k, can_hidden))
                    .cloned()
                    .collect();
                (!kept.is_empty()).then(|| Self::GamesChanged {
                    keys: kept,
                    changed: changed.clone(),
                    cause: cause.clone(),
                })
            }
            Self::SelectionChanged { keys } => {
                let kept: Vec<String> = keys
                    .iter()
                    .filter(|k| is_visible(k, can_hidden))
                    .cloned()
                    .collect();
                Some(Self::SelectionChanged { keys: kept })
            }
            Self::PeerDataChanged {
                ext_id,
                version,
                keys,
                game_keys,
            } => {
                let kept: Vec<String> = game_keys
                    .iter()
                    .filter(|k| is_visible(k, can_hidden))
                    .cloned()
                    .collect();
                Some(Self::PeerDataChanged {
                    ext_id: ext_id.clone(),
                    version: version.clone(),
                    keys: keys.clone(),
                    game_keys: kept,
                })
            }
            _ => Some(self.clone()),
        }
    }

    pub fn payload_for(&self, manifest: &ExtensionManifest, dl_visible: bool) -> Value {
        match self {
            Self::Startup | Self::Shutdown | Self::LibraryLoaded => json!({}),
            Self::GamesChanged {
                keys,
                changed,
                cause,
            } => {
                json!({ "keys": keys, "changed": changed, "cause": cause.wire_value() })
            }
            Self::GameStatusChanged {
                key,
                from,
                to,
                cause,
            } => {
                json!({ "key": key, "from": from, "to": to, "cause": cause.wire_value() })
            }
            Self::GameInstalled { key }
            | Self::GameUninstalled { key }
            | Self::GameStarted { key }
            | Self::GameUpdated { key } => json!({ "key": key }),
            Self::GameStopped {
                key,
                duration_secs,
                crashed,
            }
            | Self::GameExited {
                key,
                duration_secs,
                crashed,
            } => {
                json!({ "key": key, "duration_secs": duration_secs, "crashed": crashed })
            }
            Self::SessionRecorded { key, duration_secs } => {
                json!({ "key": key, "duration_secs": duration_secs })
            }
            Self::AchievementUnlocked {
                key,
                achievement_id,
                name,
                ..
            } => {
                json!({ "key": key, "id": achievement_id, "name": name })
            }
            Self::SelectionChanged { keys } => json!({ "keys": keys }),
            Self::SettingsChanged { keys, .. } => json!({ "keys": keys }),
            Self::Uri { path, query, .. } => json!({ "path": path, "query": query }),
            Self::ModeChanged { mode } => json!({ "mode": mode }),
            Self::PageChanged { route } => json!({ "route": route_seen_by(route, &manifest.id) }),
            Self::ViewChanged(v) => v.clone(),
            Self::DownloadsChanged(dl) => dl.to_wire(
                manifest
                    .permissions
                    .has_library_read(LibraryReadScope::Games),
                dl_visible,
            ),
            Self::PeerDataChanged {
                ext_id,
                keys,
                game_keys,
                ..
            } => {
                json!({ "extension": ext_id, "keys": keys, "game_keys": game_keys })
            }
            Self::ExtTopic {
                from,
                topic,
                payload,
            } => {
                json!({ "from": from, "topic": topic, "payload": payload })
            }
        }
    }

    fn try_coalesce(&mut self, incoming: &Self) -> bool {
        match (self, incoming) {
            (
                Self::GamesChanged {
                    keys,
                    changed,
                    cause,
                },
                Self::GamesChanged {
                    keys: nk,
                    changed: nc,
                    cause: ncause,
                },
            ) if cause == ncause => {
                merge_unique(keys, nk, MAX_COALESCED_KEYS);
                merge_unique(changed, nc, 64);
                true
            }
            (Self::SelectionChanged { keys }, Self::SelectionChanged { keys: nk }) => {
                *keys = nk.clone();
                true
            }
            (Self::PageChanged { route }, Self::PageChanged { route: nr }) => {
                *route = nr.clone();
                true
            }
            (Self::ViewChanged(v), Self::ViewChanged(nv)) => {
                *v = nv.clone();
                true
            }
            (Self::DownloadsChanged(d), Self::DownloadsChanged(nd)) => {
                let keep_state = !d.progress_only;
                *d = nd.clone();
                if keep_state {
                    d.progress_only = false;
                }
                true
            }
            (
                Self::SettingsChanged { ext_id, keys },
                Self::SettingsChanged {
                    ext_id: ne,
                    keys: nk,
                },
            ) if ext_id == ne => {
                merge_unique(keys, nk, 128);
                true
            }
            (
                Self::PeerDataChanged {
                    ext_id,
                    version,
                    keys,
                    game_keys,
                },
                Self::PeerDataChanged {
                    ext_id: ne,
                    version: nv,
                    keys: nk,
                    game_keys: ngk,
                },
            ) if ext_id == ne => {
                *version = nv.clone();
                merge_unique(keys, nk, 128);
                merge_unique(game_keys, ngk, MAX_COALESCED_KEYS);
                true
            }
            _ => false,
        }
    }
}

fn merge_unique(target: &mut Vec<String>, incoming: &[String], cap: usize) {
    let mut seen: HashSet<String> = target.iter().cloned().collect();
    for item in incoming {
        if target.len() >= cap {
            break;
        }
        if seen.insert(item.clone()) {
            target.push(item.clone());
        }
    }
}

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

    pub fn enqueue(
        self: &Arc<Self>,
        host: &Arc<ExtHostManager>,
        event: ExtEvent,
        visibility: VisibilityCheck,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        if host.is_suppressed() {
            return None;
        }
        let hook = event.name();
        if host
            .subscribers(hook)
            .into_iter()
            .all(|m| !event.allowed_for(&m))
        {
            return None;
        }

        let mut st = self.state.lock();
        if let ExtEvent::DownloadsChanged(ref dl) = event
            && dl.progress_only
            && st
                .last_download_progress_at
                .is_some_and(|t| t.elapsed() < DOWNLOADS_PROGRESS_MIN_GAP)
        {
            return None;
        }
        if let Some(last) = st.pending.back_mut()
            && last.try_coalesce(&event)
        {
            return None;
        }
        if st.pending.len() >= MAX_QUEUE_LEN {
            st.pending.pop_front();
        }
        if matches!(event, ExtEvent::DownloadsChanged(_)) {
            st.last_download_progress_at = Some(Instant::now());
        }
        st.pending.push_back(event);
        if st.draining {
            return None;
        }
        st.draining = true;
        drop(st);

        let bus = Arc::clone(self);
        let host = Arc::clone(host);
        Some(async move {
            bus.drain_loop(host, visibility).await;
        })
    }

    async fn drain_loop(self: Arc<Self>, host: Arc<ExtHostManager>, visibility: VisibilityCheck) {
        loop {
            let next = {
                let mut st = self.state.lock();
                match st.pending.pop_front() {
                    Some(ev) => ev,
                    None => {
                        st.draining = false;
                        return;
                    }
                }
            };
            if host.is_suppressed() {
                continue;
            }
            let hook = next.name();
            let targets: Vec<ExtensionManifest> = host
                .subscribers(hook)
                .into_iter()
                .filter(|m| next.allowed_for(m))
                .collect();
            if targets.is_empty() {
                continue;
            }
            let cancel = CancellationToken::new();
            let deliver = stream::iter(targets).for_each_concurrent(4, |manifest| {
                let host = Arc::clone(&host);
                let event = next.clone();
                let vis = Arc::clone(&visibility);
                let token = cancel.clone();
                async move {
                    let can_hidden = manifest.permissions.has_library_read(LibraryReadScope::Hidden);
                    let Some(filtered) = event.filter_for_visibility(can_hidden, vis.as_ref()) else {
                        return;
                    };
                    let dl_vis = match &filtered {
                        ExtEvent::DownloadsChanged(dl) => {
                            dl.current_key.as_deref().is_none_or(|k| vis(k, can_hidden))
                        }
                        _ => true,
                    };
                    let payload = filtered.payload_for(&manifest, dl_vis);
                    let key = WorkerKey::default_slot(&manifest.id);
                    if let Err(err) = host
                        .invoke_hook_for_slot(&key, hook, payload, None, Some(EVENT_CALL_TIMEOUT_MS), token)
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

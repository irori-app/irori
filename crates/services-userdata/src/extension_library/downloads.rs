//! Safe download queue view (`percent`, `speed_bps`, `eta_secs`, finished items,
//! `own_pause`, hidden-game privacy) and 6/min control tracker.

use crate::{LibrarySnapshot, userdata::UserData};
use irori_core::GameId;
use irori_service_types::downloads::{DownloadItem, DownloadKind, DownloadState};
use serde_json::{Value, json};

use super::safe_text;

const MAX_ITEMS: usize = 100;
const MAX_FINISHED_ITEMS: usize = 20;

pub fn shareable(id: &GameId, lib: &LibrarySnapshot, user: &UserData) -> bool {
    lib.get(id).is_some_and(|g| super::visible(g, user))
}

fn is_library_game(id: &GameId, lib: &LibrarySnapshot, user: &UserData) -> bool {
    lib.get(id).is_some_and(|g| {
        !g.is_dlc
            && super::safe_key(&g.app_name)
            && !user.removed.contains_key(g.key_str().as_str())
    })
}

pub(crate) fn shareable_with_hidden(
    id: &GameId,
    lib: &LibrarySnapshot,
    user: &UserData,
    can_hidden: bool,
) -> bool {
    is_library_game(id, lib, user)
        && (!user.hidden.contains(id.key().as_str()) || (can_hidden && !lib.hidden_locked))
}

pub(crate) fn scrub_error(raw: &str) -> String {
    let cleaned = safe_text(raw.lines().next().unwrap_or("").trim(), 200);
    if cleaned.is_empty() {
        "download failed".to_owned()
    } else {
        cleaned
    }
}

fn describe(item: &DownloadItem, include_title: bool) -> Option<Value> {
    let state = match item.state {
        DownloadState::Queued => "queued",
        DownloadState::Paused => "paused",
        DownloadState::Running => "running",
        _ => return None,
    };
    let kind = match item.kind {
        DownloadKind::Install(_) => "install",
        DownloadKind::Update(_) => "update",
    };
    let mut obj = json!({
        "key": item.id.key(), "kind": kind, "state": state,
        "download_size": (item.download_size > 0).then_some(item.download_size),
    });
    if include_title {
        obj["title"] = json!(safe_text(&item.title, 240));
    }
    if let Some(p) = &item.progress {
        obj["percent"] = json!(p.percent);
        obj["downloaded_bytes"] = json!(p.bytes_done);
        obj["total_bytes"] = json!(p.bytes_total);
        obj["speed_bps"] = json!(p.download_speed);
        obj["eta_secs"] = json!(p.eta_secs);
    }
    Some(obj)
}

fn describe_finished(item: &DownloadItem, include_title: bool) -> Value {
    let state = match item.state {
        DownloadState::Done => "done",
        DownloadState::Failed => "failed",
        DownloadState::Canceled => "cancelled",
        _ => "finished",
    };
    let kind = match item.kind {
        DownloadKind::Install(_) => "install",
        DownloadKind::Update(_) => "update",
    };
    let mut obj = json!({ "key": item.id.key(), "kind": kind, "state": state, "finished_at": item.finished_at });
    if include_title {
        obj["title"] = json!(safe_text(&item.title, 240));
    }
    if let Some(err) = &item.error {
        obj["error"] = json!(scrub_error(err));
    }
    obj
}

#[derive(Clone, Copy, Default)]
pub(crate) struct QueueViewOpts {
    pub paused: bool,
    pub own_pause: bool,
    pub can_read_games: bool,
    pub can_read_hidden: bool,
}

pub(crate) fn visible_queue_detailed(
    active: &[DownloadItem],
    finished: &[DownloadItem],
    lib: &LibrarySnapshot,
    user: &UserData,
    opts: QueueViewOpts,
) -> Value {
    let is_vis = |id: &GameId| shareable_with_hidden(id, lib, user, opts.can_read_hidden);
    let mut vis = active
        .iter()
        .filter(|i| is_vis(&i.id))
        .filter_map(|i| describe(i, opts.can_read_games));
    let items: Vec<_> = vis.by_ref().take(MAX_ITEMS).collect();
    let truncated = vis.next().is_some();
    let first = active.first();
    let state = match first.map(|i| i.state) {
        Some(DownloadState::Running) => "running",
        Some(DownloadState::Paused) => "paused",
        Some(DownloadState::Queued) if opts.paused => "paused",
        Some(DownloadState::Queued) => "queued",
        _ => "idle",
    };
    let current = first
        .filter(|i| is_vis(&i.id))
        .and_then(|i| describe(i, opts.can_read_games));
    let recent: Vec<Value> = finished
        .iter()
        .filter(|i| is_vis(&i.id))
        .take(MAX_FINISHED_ITEMS)
        .map(|i| describe_finished(i, opts.can_read_games))
        .collect();
    json!({
        "state": state,
        "paused": !items.is_empty() && opts.paused,
        "own_pause": opts.own_pause,
        "truncated": truncated,
        "current": current,
        "items": items,
        "finished": recent,
    })
}

/// Queue pause/resume is allowed for library games including hidden ones so
/// refusal cannot leak whether a hidden game is currently queued.
pub(crate) fn controllable(
    active: &[DownloadItem],
    lib: &LibrarySnapshot,
    user: &UserData,
) -> bool {
    !active.is_empty()
        && active.len() <= MAX_ITEMS
        && active.iter().all(|i| {
            matches!(
                i.state,
                DownloadState::Queued | DownloadState::Running | DownloadState::Paused
            ) && is_library_game(&i.id, lib, user)
        })
}

#[derive(Default)]
pub struct ExtensionDownloadTracker {
    paused_by: std::collections::BTreeSet<String>,
    rate_windows:
        std::collections::BTreeMap<String, std::collections::VecDeque<std::time::Instant>>,
}

impl ExtensionDownloadTracker {
    pub fn check_rate(&mut self, ext_id: &str) -> anyhow::Result<()> {
        let now = std::time::Instant::now();
        let w = self.rate_windows.entry(ext_id.to_owned()).or_default();
        while w.front().is_some_and(|t| {
            now.saturating_duration_since(*t) >= std::time::Duration::from_secs(60)
        }) {
            w.pop_front();
        }
        anyhow::ensure!(w.len() < 6, "download control rate limit (6/min) exceeded");
        w.push_back(now);
        Ok(())
    }
    pub fn owns_pause(&self, ext_id: &str) -> bool {
        self.paused_by.contains(ext_id)
    }
    pub fn mark_paused(&mut self, ext_id: &str) {
        self.paused_by.insert(ext_id.to_owned());
    }
    pub fn release_pause(&mut self, ext_id: &str) -> bool {
        self.paused_by.remove(ext_id) && self.paused_by.is_empty()
    }
    pub fn has_holders(&self) -> bool {
        !self.paused_by.is_empty()
    }
}

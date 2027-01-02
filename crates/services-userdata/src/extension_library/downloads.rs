//! Project a safe queue view for approved callers with real-time progress
//! metrics (`percent`, `downloaded_bytes`, `speed_bps`, `eta_secs`), last 20
//! sanitized finished items, `own_pause`, and hidden-game privacy.

use crate::{LibrarySnapshot, userdata::UserData};
use irori_core::GameId;
use irori_service_types::downloads::{DownloadItem, DownloadKind, DownloadState};
use serde_json::{Value, json};

use super::safe_text;

const MAX_ITEMS: usize = 100;
const MAX_FINISHED_ITEMS: usize = 20;
const MAX_ERROR_CHARS: usize = 200;

pub fn shareable(id: &GameId, library: &LibrarySnapshot, user: &UserData) -> bool {
    library
        .get(id)
        .is_some_and(|game| super::visible(game, user))
}

pub(crate) fn shareable_with_hidden(
    id: &GameId,
    library: &LibrarySnapshot,
    user: &UserData,
    can_read_hidden: bool,
) -> bool {
    library.get(id).is_some_and(|game| {
        let key = game.key_str();
        if game.is_dlc
            || !super::safe_key(&game.app_name)
            || user.removed.contains_key(key.as_str())
        {
            return false;
        }
        if user.hidden.contains(key.as_str()) {
            return can_read_hidden && !library.hidden_locked;
        }
        true
    })
}

/// Scrub error messages to 1 line, <= 200 chars, stripping control chars, URLs, and paths.
pub(crate) fn scrub_error(raw: &str) -> String {
    let first_line = raw.lines().next().unwrap_or("").trim();
    let cleaned = safe_text(first_line, MAX_ERROR_CHARS);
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
        "key": item.id.key(),
        "kind": kind,
        "state": state,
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
    let mut obj = json!({
        "key": item.id.key(),
        "kind": kind,
        "state": state,
        "finished_at": item.finished_at,
    });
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

/// Full queue snapshot with metrics, last 20 finished items, `own_pause`, and
/// hidden-game privacy (`current: null` when current download is hidden while
/// `state` stays `"running"`).
pub(crate) fn visible_queue_detailed(
    active: &[DownloadItem],
    finished: &[DownloadItem],
    library: &LibrarySnapshot,
    user: &UserData,
    opts: QueueViewOpts,
) -> Value {
    let QueueViewOpts {
        paused,
        own_pause,
        can_read_games,
        can_read_hidden,
    } = opts;
    let is_vis = |id: &GameId| shareable_with_hidden(id, library, user, can_read_hidden);
    let mut visible = active
        .iter()
        .filter(|item| is_vis(&item.id))
        .filter_map(|item| describe(item, can_read_games));
    let items: Vec<_> = visible.by_ref().take(MAX_ITEMS).collect();
    let truncated = visible.next().is_some();

    let first_active = active.first();
    let state = match first_active.map(|i| i.state) {
        Some(DownloadState::Running) => "running",
        Some(DownloadState::Paused) => "paused",
        Some(DownloadState::Queued) if paused => "paused",
        Some(DownloadState::Queued) => "queued",
        _ => "idle",
    };
    let current = first_active
        .filter(|i| is_vis(&i.id))
        .and_then(|i| describe(i, can_read_games));

    let recent_finished: Vec<Value> = finished
        .iter()
        .filter(|item| is_vis(&item.id))
        .take(MAX_FINISHED_ITEMS)
        .map(|item| describe_finished(item, can_read_games))
        .collect();

    let effective_paused = !items.is_empty() && paused;
    json!({
        "state": state,
        "paused": effective_paused,
        "own_pause": own_pause,
        "truncated": truncated,
        "current": current,
        "items": items,
        "finished": recent_finished,
    })
}

pub(crate) fn controllable(
    active: &[DownloadItem],
    library: &LibrarySnapshot,
    user: &UserData,
) -> bool {
    !active.is_empty()
        && active.len() <= MAX_ITEMS
        && active.iter().all(|item| {
            matches!(
                item.state,
                DownloadState::Queued | DownloadState::Running | DownloadState::Paused
            ) && shareable(&item.id, library, user)
        })
}

/// Tracks per-extension download pauses (`own_pause`) and the 6/min control rate cap.
#[derive(Default)]
pub struct ExtensionDownloadTracker {
    paused_by: std::collections::BTreeSet<String>,
    rate_windows:
        std::collections::BTreeMap<String, std::collections::VecDeque<std::time::Instant>>,
}

impl ExtensionDownloadTracker {
    pub fn check_rate(&mut self, ext_id: &str) -> anyhow::Result<()> {
        let now = std::time::Instant::now();
        let window = self.rate_windows.entry(ext_id.to_owned()).or_default();
        let cap = std::time::Duration::from_secs(60);
        while window
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= cap)
        {
            window.pop_front();
        }
        anyhow::ensure!(
            window.len() < 6,
            "download control rate limit (6/min) exceeded"
        );
        window.push_back(now);
        Ok(())
    }

    pub fn owns_pause(&self, ext_id: &str) -> bool {
        self.paused_by.contains(ext_id)
    }

    pub fn mark_paused(&mut self, ext_id: &str) {
        self.paused_by.insert(ext_id.to_owned());
    }

    /// Release `ext_id`'s pause; returns `true` when it was the last holder.
    pub fn release_pause(&mut self, ext_id: &str) -> bool {
        self.paused_by.remove(ext_id) && self.paused_by.is_empty()
    }

    pub fn has_holders(&self) -> bool {
        !self.paused_by.is_empty()
    }
}

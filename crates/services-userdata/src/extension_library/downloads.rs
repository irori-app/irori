//! Project a safe queue view for approved callers. Avoid copying full queue
//! records, progress, credentials, URLs or error messages.
use crate::{LibrarySnapshot, userdata::UserData};
use irori_core::GameId;
use irori_service_types::downloads::{DownloadItem, DownloadKind, DownloadState};
use serde_json::{Value, json};

const MAX_ITEMS: usize = 100;

pub fn shareable(id: &GameId, library: &LibrarySnapshot, user: &UserData) -> bool {
    library
        .get(id)
        .is_some_and(|game| super::visible(game, user))
}

fn describe(item: &DownloadItem) -> Option<Value> {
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
    Some(json!({"key":item.id.key(),"kind":kind,"state":state,
        "download_size":(item.download_size>0).then_some(item.download_size)}))
}

pub fn visible_queue(
    active: &[DownloadItem],
    paused: bool,
    library: &LibrarySnapshot,
    user: &UserData,
) -> Value {
    let mut visible = active
        .iter()
        .filter(|item| shareable(&item.id, library, user))
        .filter_map(describe);
    let items: Vec<_> = visible.by_ref().take(MAX_ITEMS).collect();
    let truncated = visible.next().is_some();
    let paused = !items.is_empty() && paused;
    json!({"paused":paused,"truncated":truncated,"items":items})
}

pub fn controllable(active: &[DownloadItem], library: &LibrarySnapshot, user: &UserData) -> bool {
    !active.is_empty()
        && active.len() <= MAX_ITEMS
        && active.iter().all(|item| {
            matches!(
                item.state,
                DownloadState::Queued | DownloadState::Running | DownloadState::Paused
            ) && shareable(&item.id, library, user)
        })
}

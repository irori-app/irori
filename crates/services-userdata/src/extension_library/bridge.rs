//! Extension bridge helpers shared by `irori-services` so Layer 4b stays thin.

use std::sync::Arc;

use anyhow::{Result, ensure};
use irori_core::GameId;
use irori_extensions::event_bus::{DownloadsEventPayload, ExtEvent, VisibilityCheck};
use irori_extensions::host_api::library::permission_scope_bits;
use irori_extensions::{ExtHostManager, ExtensionPermissions, LibraryReadScope, ReverseRpcContext};
use irori_service_types::downloads::{DownloadItem, DownloadState};
use serde_json::{Value, json};

use crate::{LibrarySnapshot, UserData};

use super::downloads::{QueueViewOpts, visible_queue_detailed};
use super::{ExtensionScopes, extract_batch_events};

#[derive(Clone)]
pub struct LaunchConfirmHook(pub Arc<dyn Fn(GameId, &'static str, String) -> bool + Send + Sync>);

#[derive(Default)]
pub struct SelectedGamesState(pub parking_lot::RwLock<Vec<String>>);

pub fn run_scoped_call(
    ext_host: &ExtHostManager,
    userdata: &crate::UserDataService,
    lib: &LibrarySnapshot,
    ctx: &ReverseRpcContext,
    call: (&str, Value),
    selected: &[String],
    running: &dyn Fn(&GameId) -> bool,
) -> Result<super::Operation> {
    let (method, params) = call;
    ensure!(
        ext_host.accepts_data_call(ctx, method),
        "data access revoked"
    );
    let (rb, wb) = permission_scope_bits(&ctx.manifest.permissions);
    let scopes = ExtensionScopes::from_bits(rb, wb);
    super::execute_scoped(
        userdata,
        lib,
        super::ScopedRequest {
            source: &ctx.key.ext_id,
            scopes: &scopes,
            method,
            params,
            hash: irori_extensions::sha256_hex,
            running,
            selected_keys: selected,
        },
    )
}

pub enum LaunchAction {
    Reply(Value),
    Start { id: GameId, key: String },
    Stop { id: GameId, key: String },
}

pub fn prepare_launch_action<'a>(
    ctx: &ReverseRpcContext,
    method: &str,
    params: &Value,
    sessions: impl Iterator<Item = (&'a GameId, u64)>,
    lib: &LibrarySnapshot,
    user: &UserData,
    confirm: Option<Arc<LaunchConfirmHook>>,
) -> Result<LaunchAction> {
    let p = &ctx.manifest.permissions;
    if method == "host.launch.running" {
        return Ok(LaunchAction::Reply(running_sessions_reply(
            p, sessions, lib, user,
        )?));
    }
    ensure!(p.can_control_launch(), "missing launch.control");
    match super::parse_launch_command(
        method,
        params,
        lib,
        user,
        p.has_library_read(LibraryReadScope::Hidden),
    )? {
        super::LaunchCommand::Start { id, key } => Ok(LaunchAction::Start { id, key }),
        super::LaunchCommand::Stop { id, key } => Ok(LaunchAction::Stop { id, key }),
        super::LaunchCommand::Confirm { id, key, action } => Ok(LaunchAction::Reply(
            confirm_launch_reply(confirm, id, key, action, ctx.key.ext_id.clone())?,
        )),
    }
}

fn confirm_launch_reply(
    confirm: Option<Arc<LaunchConfirmHook>>,
    id: GameId,
    key: String,
    action: &'static str,
    ext_id: String,
) -> Result<Value> {
    let hook = confirm.ok_or_else(|| anyhow::anyhow!("native confirmation dialog required"))?;
    Ok(json!({ "confirmed": (hook.0)(id, action, ext_id), "action": action, "key": key }))
}

pub enum DownloadRoute {
    List,
    Control { pause: bool },
}

pub fn route_downloads_request(
    ctx: &ReverseRpcContext,
    method: &str,
    params: &Value,
) -> Result<DownloadRoute> {
    ensure!(
        params.as_object().is_some_and(serde_json::Map::is_empty),
        "expected an empty request"
    );
    ensure!(ctx.key.ext_id == ctx.manifest.id, "extension id mismatch");
    let p = &ctx.manifest.permissions;
    match method {
        "host.downloads.list" if p.downloads_read => Ok(DownloadRoute::List),
        "host.downloads.pause" if p.downloads_control => Ok(DownloadRoute::Control { pause: true }),
        "host.downloads.resume" if p.downloads_control => {
            Ok(DownloadRoute::Control { pause: false })
        }
        _ => anyhow::bail!("not an approved queue operation"),
    }
}

pub fn downloads_list_reply(
    ctx: &ReverseRpcContext,
    active: &[DownloadItem],
    finished: &[DownloadItem],
    (paused, own_pause): (bool, bool),
    lib: &LibrarySnapshot,
    user: &UserData,
    live_progress: &dyn Fn(&GameId) -> Option<irori_core::InstallProgress>,
) -> Value {
    let p = &ctx.manifest.permissions;
    let items: Vec<DownloadItem> = active
        .iter()
        .cloned()
        .map(|mut i| {
            if i.progress.is_none() {
                i.progress = live_progress(&i.id);
            }
            i
        })
        .collect();
    visible_queue_detailed(
        &items,
        finished,
        lib,
        user,
        QueueViewOpts {
            paused,
            own_pause,
            can_read_games: p.has_library_read(LibraryReadScope::Games),
            can_read_hidden: p.has_library_read(LibraryReadScope::Hidden),
        },
    )
}

pub fn downloads_event(
    active: &[DownloadItem],
    paused: bool,
    progress_only: bool,
    live_progress: &dyn Fn(&GameId) -> Option<irori_core::InstallProgress>,
) -> ExtEvent {
    let first = active.first();
    let state = match first.map(|i| i.state) {
        Some(DownloadState::Running) => "running",
        Some(DownloadState::Paused) => "paused",
        Some(DownloadState::Queued) if paused => "paused",
        Some(DownloadState::Queued) => "queued",
        _ => "idle",
    };
    let live = first.and_then(|i| i.progress.or_else(|| live_progress(&i.id)));
    let (percent, speed_bps, eta_secs) = live
        .map(|p| (p.percent, p.download_speed, p.eta_secs))
        .unwrap_or((None, None, None));
    ExtEvent::DownloadsChanged(DownloadsEventPayload {
        state: state.to_owned(),
        paused,
        queued: active.len(),
        current_key: first.map(|i| i.id.key()),
        current_title: first.map(|i| i.title.clone()),
        percent,
        speed_bps,
        eta_secs,
        progress_only,
    })
}

pub fn batch_reply_events(ext_id: &str, method: &str, result: &Value) -> Vec<ExtEvent> {
    if method != "host.library.apply_batch" {
        return Vec::new();
    }
    extract_batch_events(result)
        .map(|(keys, changed, statuses)| ExtEvent::from_batch(ext_id, keys, changed, statuses))
        .unwrap_or_default()
}

pub fn live_unlock_events_and_reply(
    ext_id: &str,
    id: &GameId,
    updated: usize,
    fresh: &[irori_core::Achievement],
    announced: usize,
    rate_limited: bool,
) -> (Vec<ExtEvent>, Value) {
    let events = fresh
        .iter()
        .map(|a| ExtEvent::AchievementUnlocked {
            key: id.key(),
            achievement_id: a.id.clone(),
            name: a.name.clone(),
            by: Some(ext_id.to_owned()),
        })
        .collect();
    (
        events,
        json!({ "updated": updated, "unlocked": fresh.len(), "announced": announced, "rate_limited": rate_limited }),
    )
}

pub fn enqueue_ext_event(
    ext_host: &Arc<ExtHostManager>,
    event: ExtEvent,
    vis: VisibilityCheck,
) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
    ext_host.event_bus().enqueue(ext_host, event, vis)
}

pub async fn emit_shutdown_event(ext_host: &Arc<ExtHostManager>, vis: VisibilityCheck) {
    if let Some(task) = ext_host
        .event_bus()
        .enqueue(ext_host, ExtEvent::Shutdown, vis)
        && tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .is_err()
    {
        tracing::debug!("extension shutdown event timed out");
    }
}

fn running_sessions_reply<'a>(
    p: &ExtensionPermissions,
    sessions: impl Iterator<Item = (&'a GameId, u64)>,
    lib: &LibrarySnapshot,
    user: &UserData,
) -> Result<Value> {
    ensure!(p.can_observe_launch(), "missing launch.observe");
    Ok(super::running_sessions_json(
        sessions,
        lib,
        user,
        p.has_library_read(LibraryReadScope::Hidden),
    ))
}

pub fn evaluate_download_control(
    tracker: &mut super::downloads::ExtensionDownloadTracker,
    flags: (&str, bool, bool, bool, bool),
    active: &[DownloadItem],
    lib: &LibrarySnapshot,
    user: &UserData,
) -> Result<(Value, Option<bool>)> {
    let (ext_id, pause, is_online, queue_paused, extra_ok) = flags;
    tracker.check_rate(ext_id)?;
    ensure!(pause || is_online, "cannot resume while offline");
    ensure!(
        extra_ok && super::downloads::controllable(active, lib, user),
        "queue unavailable"
    );
    if pause {
        tracker.mark_paused(ext_id);
        return Ok((
            json!({"paused": true, "changed": !queue_paused}),
            (!queue_paused).then_some(true),
        ));
    }
    let _released = tracker.release_pause(ext_id);
    if !queue_paused || tracker.has_holders() {
        return Ok((json!({"paused": queue_paused, "changed": false}), None));
    }
    Ok((json!({"paused": false, "changed": true}), Some(false)))
}

pub enum HostSignal {
    Event(ExtEvent),
    Deactivated(String),
    Spawn(std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>),
}

pub fn bind_host_callbacks(
    ext_host: &Arc<ExtHostManager>,
    on_signal: Arc<dyn Fn(HostSignal) + Send + Sync>,
    handler: irori_extensions::host_api::library::LibraryHandler,
) {
    let Some(caps) = ext_host.host_capabilities() else {
        return;
    };
    let (s1, s2, s3) = (Arc::clone(&on_signal), Arc::clone(&on_signal), on_signal);
    caps.data_store().set_on_change(Arc::new(move |c| {
        s1(HostSignal::Event(ExtEvent::PeerDataChanged {
            ext_id: c.ext_id,
            version: c.version,
            keys: c.keys,
            game_keys: c.game_keys,
        }));
    }));
    ext_host.set_on_ext_deactivated(Arc::new(move |ext| {
        s2(HostSignal::Deactivated(ext.to_owned()));
    }));
    let weak_host = Arc::downgrade(ext_host);
    ext_host.set_on_lifecycle_change(Arc::new(move || {
        if let Some(h) = weak_host.upgrade()
            && let Some(fut) = h.scheduler().sync_manifests(&h, &h.enabled_manifests())
        {
            s3(HostSignal::Spawn(Box::pin(fut)));
        }
    }));
    caps.bind_library(handler);
}

pub fn dispatch_game_change_scheduler(
    ext_host: &Arc<ExtHostManager>,
    id: &GameId,
    change: irori_extensions::hooks::game_events::Change,
    is_shareable: bool,
) -> (
    Option<impl std::future::Future<Output = ()> + Send + 'static>,
    Vec<ExtEvent>,
) {
    use irori_extensions::hooks::game_events::Change;
    let key = id.key();
    let sched_fut = match change {
        Change::Started if is_shareable => ext_host
            .scheduler()
            .notify_game_started(ext_host, key.clone()),
        Change::Exited { .. } => {
            ext_host.scheduler().notify_game_stopped(&key);
            None
        }
        _ => None,
    };
    (sched_fut, ExtEvent::for_game_change(key, change))
}

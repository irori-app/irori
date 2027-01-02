//! Extension bridge helpers shared by `irori-services` so Layer 4b stays thin.

use std::sync::Arc;

use anyhow::{Result, ensure};
use irori_core::GameId;
use irori_extensions::event_bus::{DownloadsEventPayload, ExtEvent, VisibilityCheck};
use irori_extensions::host_api::library::permission_scope_bits;
use irori_extensions::{ExtHostManager, ExtensionPermissions, LibraryReadScope, ReverseRpcContext};
use irori_service_types::downloads::DownloadItem;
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
    let scopes = scopes_from_permissions(&ctx.manifest.permissions);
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

pub(crate) fn scopes_from_permissions(p: &ExtensionPermissions) -> ExtensionScopes {
    let (rb, wb) = permission_scope_bits(p);
    ExtensionScopes::from_bits(rb, wb)
}

pub fn confirm_launch_reply(
    confirm: Option<Arc<LaunchConfirmHook>>,
    id: GameId,
    key: String,
    action: &'static str,
    ext_id: String,
) -> Result<Value> {
    let hook = confirm.ok_or_else(|| anyhow::anyhow!("native confirmation dialog required"))?;
    Ok(json!({
        "confirmed": (hook.0)(id, action, ext_id),
        "action": action,
        "key": key,
    }))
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
    check_downloads_request(ctx, params)?;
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

pub(crate) fn check_downloads_request(ctx: &ReverseRpcContext, params: &Value) -> Result<()> {
    ensure!(
        params.as_object().is_some_and(|m| m.is_empty()),
        "expected an empty request"
    );
    ensure!(
        ctx.key.ext_id == ctx.manifest.id
            && ctx
                .manifest
                .permissions
                .has_library_read(LibraryReadScope::Games),
        "missing library permission"
    );
    Ok(())
}

pub fn downloads_list_reply(
    ctx: &ReverseRpcContext,
    active: &[DownloadItem],
    finished: &[DownloadItem],
    paused: bool,
    own_pause: bool,
    lib: &LibrarySnapshot,
    user: &UserData,
) -> Value {
    let p = &ctx.manifest.permissions;
    visible_queue_detailed(
        active,
        finished,
        lib,
        user,
        QueueViewOpts {
            paused,
            own_pause,
            can_read_games: p.library_read_scopes.contains(&LibraryReadScope::Games),
            can_read_hidden: p.has_library_read(LibraryReadScope::Hidden),
        },
    )
}

pub fn downloads_event(active: &[DownloadItem], paused: bool, progress_only: bool) -> ExtEvent {
    use irori_service_types::downloads::DownloadState;
    let first = active.first();
    let state = match first.map(|i| i.state) {
        Some(DownloadState::Running) => "running",
        Some(DownloadState::Paused) => "paused",
        Some(DownloadState::Queued) if paused => "paused",
        Some(DownloadState::Queued) => "queued",
        _ => "idle",
    };
    let (percent, speed_bps, eta_secs) = first
        .and_then(|i| i.progress.as_ref())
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
    updated_count: usize,
    freshly_unlocked: &[irori_core::Achievement],
    announced_len: usize,
    rate_limited: bool,
) -> (Vec<ExtEvent>, Value) {
    let events: Vec<ExtEvent> = freshly_unlocked
        .iter()
        .map(|ach| ExtEvent::AchievementUnlocked {
            key: id.key(),
            achievement_id: ach.id.clone(),
            name: ach.name.clone(),
            by: Some(ext_id.to_owned()),
        })
        .collect();
    let reply = json!({
        "updated": updated_count,
        "unlocked": freshly_unlocked.len(),
        "announced": announced_len,
        "rate_limited": rate_limited,
    });
    (events, reply)
}

pub fn enqueue_ext_event(
    ext_host: &Arc<ExtHostManager>,
    event: ExtEvent,
    vis: VisibilityCheck,
) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
    ext_host.event_bus().enqueue(ext_host, event, vis)
}

pub fn running_sessions_reply<'a>(
    p: &ExtensionPermissions,
    sessions: impl Iterator<Item = (&'a GameId, u64)>,
    lib: &LibrarySnapshot,
    user: &UserData,
) -> Result<Value> {
    ensure!(p.can_observe_launch(), "missing launch.observe");
    let can_hidden = p.has_library_read(LibraryReadScope::Hidden);
    Ok(super::running_sessions_json(
        sessions, lib, user, can_hidden,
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

pub fn bind_host_callbacks(
    ext_host: &Arc<ExtHostManager>,
    on_peer_change: Arc<dyn Fn(ExtEvent) + Send + Sync>,
    on_deactivated: Arc<dyn Fn(&str) + Send + Sync>,
    handler: irori_extensions::host_api::library::LibraryHandler,
) {
    let Some(caps) = ext_host.host_capabilities() else {
        return;
    };
    caps.data_store().set_on_change(Arc::new(move |c| {
        on_peer_change(ExtEvent::PeerDataChanged {
            ext_id: c.ext_id,
            keys: c.keys,
            game_keys: c.game_keys,
        });
    }));
    ext_host.set_on_ext_deactivated(on_deactivated);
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

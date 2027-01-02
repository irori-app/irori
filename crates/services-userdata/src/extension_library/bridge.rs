//! Extension bridge helpers shared by `irori-services` so Layer 4b stays thin.

use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use irori_core::GameId;
use irori_extensions::event_bus::{DownloadsEventPayload, ExtEvent, VisibilityCheck};
use irori_extensions::host_api::library::permission_scope_bits;
use irori_extensions::{ExtHostManager, LibraryReadScope, ReverseRpcContext};
use irori_service_types::downloads::{DownloadItem, DownloadState};
use serde_json::{Value, json};

use crate::{LibrarySnapshot, UserData};

use super::downloads::{QueueViewOpts, shareable_with_hidden, visible_queue_detailed};
use super::{ExtensionScopes, extract_batch_events, parse_visible_key};

pub fn run_scoped_call(
    ext_host: &ExtHostManager,
    userdata: &crate::UserDataService,
    lib: &LibrarySnapshot,
    ctx: &ReverseRpcContext,
    (method, params): (&str, Value),
    selected: &[String],
    running: &dyn Fn(&GameId) -> bool,
) -> Result<super::Operation> {
    ensure!(
        ext_host.accepts_data_call(ctx, method),
        "data access revoked"
    );
    let (rb, wb) = permission_scope_bits(&ctx.manifest.permissions);
    let caps = ext_host.host_capabilities();
    super::execute_scoped(
        userdata,
        lib,
        super::ScopedRequest {
            source: &ctx.key.ext_id,
            scopes: ExtensionScopes::from_bits(rb, wb),
            method,
            params,
            hash: irori_extensions::sha256_hex,
            running,
            selected_keys: selected,
            files: caps.as_ref().map(|c| c.files().as_ref()),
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
    confirm: Option<irori_extensions::LaunchConfirmHook>,
) -> Result<LaunchAction> {
    let p = &ctx.manifest.permissions;
    let can_hidden = p.has_library_read(LibraryReadScope::Hidden);
    if method == "host.launch.running" {
        ensure!(p.can_observe_launch(), "missing launch.observe");
        let running: Vec<Value> = sessions
            .filter(|(id, _)| shareable_with_hidden(id, lib, user, can_hidden))
            .map(|(id, elapsed)| json!({ "key": id.key(), "elapsed_secs": elapsed }))
            .collect();
        return Ok(LaunchAction::Reply(json!({ "running": running })));
    }
    ensure!(p.can_control_launch(), "missing launch.control");
    let key = params["key"]
        .as_str()
        .context("game key required")?
        .to_owned();
    let id = parse_visible_key(&key, lib, user, can_hidden)?;
    match method {
        "host.launch.start" => Ok(LaunchAction::Start { id, key }),
        "host.launch.stop" => Ok(LaunchAction::Stop { id, key }),
        "host.launch.install" | "host.launch.uninstall" => {
            let action = if method == "host.launch.install" {
                "install"
            } else {
                "uninstall"
            };
            let hook = confirm.context("native confirmation dialog required")?;
            Ok(LaunchAction::Reply(
                json!({ "confirmed": hook(id, action, ctx.key.ext_id.clone()), "action": action, "key": key }),
            ))
        }
        _ => anyhow::bail!("unsupported launch operation"),
    }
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
        "expected empty request"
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
    let (percent, speed_bps, eta_secs) = first
        .and_then(|i| i.progress.or_else(|| live_progress(&i.id)))
        .map_or((None, None, None), |p| {
            (p.percent, p.download_speed, p.eta_secs)
        });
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
        .map(|(k, c, s)| ExtEvent::from_batch(ext_id, k, c, s))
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

pub fn evaluate_download_control(
    tracker: &mut super::downloads::ExtensionDownloadTracker,
    (ext_id, pause, is_online, queue_paused, extra_ok): (&str, bool, bool, bool, bool),
    active: &[DownloadItem],
    lib: &LibrarySnapshot,
    user: &UserData,
) -> Result<(Value, Option<bool>)> {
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
        s2(HostSignal::Deactivated(ext.to_owned()))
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

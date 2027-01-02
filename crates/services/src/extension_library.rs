//! Connect worker requests to the backend without adding `pub fn` items to `irori-services`.

use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use irori_core::Event;
use irori_extensions::{LibraryReadScope, ReverseRpcContext};
use irori_services_userdata::extension_library::{
    self as data, LaunchCommand, Operation,
    bridge::{self, LaunchConfirmHook, SelectedGamesState},
};
use serde_json::{Value, json};

use crate::Backend;
use crate::games::extension_events::emit_ext_event;

pub(super) fn bind(b: &Backend) {
    let w = Arc::downgrade(&b.0);
    let (w1, w2) = (w.clone(), w.clone());
    bridge::bind_host_callbacks(
        &b.ext_host,
        Arc::new(move |ev| {
            if let Some(i) = w1.upgrade() {
                emit_ext_event(&Backend(i), ev);
            }
        }),
        Arc::new(move |ext| {
            if let Some(i) = w2.upgrade() {
                crate::extension_downloads::release_extension_pause(&Backend(i), ext);
            }
        }),
        Arc::new(move |ctx, m, p| {
            let b = w.upgrade().map(Backend);
            Box::pin(async move { dispatch(b.context("library closed")?, ctx, m, p).await })
        }),
    );
}

async fn dispatch(
    b: Backend,
    ctx: ReverseRpcContext,
    method: String,
    params: Value,
) -> Result<Value> {
    ensure!(
        b.ext_host.accepts_data_call(&ctx, &method),
        "data access revoked"
    );
    if method.starts_with("host.downloads.") {
        return crate::extension_downloads::dispatch(b, ctx, &method, params).await;
    }
    if method.starts_with("host.launch.") {
        return dispatch_launch(b, ctx, &method, params).await;
    }
    let (b2, ext_id, op_method) = (b.clone(), ctx.key.ext_id.clone(), method.clone());
    let op = b
        .spawn_blocking(move || {
            let _g = matches!(
                method.as_str(),
                "host.sessions.add" | "host.sessions.add_batch"
            )
            .then(|| b2.lock_playtime_guards());
            let sel = b2
                .extension::<SelectedGamesState>()
                .map(|s| s.0.read().clone())
                .unwrap_or_default();
            bridge::run_scoped_call(
                &b2.ext_host,
                &b2.userdata,
                &b2.library(),
                &ctx,
                (&method, params),
                &sel,
                &|id| b2.is_running(id),
            )
        })
        .await??;
    match op {
        Operation::Reply(res) => {
            bridge::batch_reply_events(&ext_id, &op_method, &res)
                .into_iter()
                .for_each(|ev| emit_ext_event(&b, ev));
            Ok(res)
        }
        Operation::History { key, start, count } => {
            let idx = b.achievement_index().await;
            Ok(data::history_page(idx.as_ref(), &key, start, count))
        }
        Operation::AchievementSet { key, source } => {
            let idx = b.achievement_index().await;
            Ok(data::achievement_set_view(
                idx.as_ref(),
                &ext_id,
                &key,
                source.as_deref(),
            ))
        }
        Operation::Import(id, rows) => {
            let added = b.achievement_store.import_history(id.key(), rows).await?;
            if added > 0 {
                b.bus.emit(Event::AchievementProgressChanged(id));
            }
            Ok(json!({ "added": added }))
        }
        Operation::LiveUnlock(id, updated, fresh, ann, rl) => {
            if !ann.is_empty() {
                b.achievement_store
                    .push_live_unlocks(&id.key(), ann.clone());
                b.bus.emit(Event::AchievementsUnlocked(id.clone()));
            }
            if updated > 0 {
                b.bus.emit(Event::AchievementProgressChanged(id.clone()));
            }
            let (events, reply) =
                bridge::live_unlock_events_and_reply(&ext_id, &id, updated, &fresh, ann.len(), rl);
            events.into_iter().for_each(|ev| emit_ext_event(&b, ev));
            Ok(reply)
        }
    }
}

async fn dispatch_launch(
    b: Backend,
    ctx: ReverseRpcContext,
    method: &str,
    params: Value,
) -> Result<Value> {
    let p = &ctx.manifest.permissions;
    let (lib, user) = (b.library(), b.userdata.snapshot());
    if method == "host.launch.running" {
        let running = b.running.lock();
        return bridge::running_sessions_reply(
            p,
            running
                .iter()
                .map(|(id, r)| (id, r.started.elapsed().as_secs())),
            &lib,
            &user,
        );
    }
    ensure!(p.can_control_launch(), "missing launch.control");
    match data::parse_launch_command(
        method,
        &params,
        &lib,
        &user,
        p.has_library_read(LibraryReadScope::Hidden),
    )? {
        LaunchCommand::Start { id, key } => {
            ensure!(!b.is_running(&id), "game is already running");
            let _game = b.installed_game(&id)?;
            let b2 = b.clone();
            b.spawn(async move {
                if let Err(e) = b2.launch(&id, None, Vec::new()).await {
                    tracing::warn!("extension launch.start failed for {id}: {e:#}");
                }
            });
            Ok(json!({ "started": true, "key": key }))
        }
        LaunchCommand::Stop { id, key } => {
            ensure!(b.is_running(&id), "game is not running");
            b.stop(&id).await?;
            Ok(json!({ "stopped": true, "key": key }))
        }
        LaunchCommand::Confirm { id, key, action } => bridge::confirm_launch_reply(
            b.extension::<LaunchConfirmHook>(),
            id,
            key,
            action,
            ctx.key.ext_id,
        ),
    }
}

#[cfg(test)]
mod tests;

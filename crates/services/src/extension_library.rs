//! Connect worker requests to the backend without adding `pub fn` items to `irori-services`.

use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use irori_core::Event;
use irori_extensions::ReverseRpcContext;
use irori_services_userdata::extension_library::{
    self as data, Operation,
    bridge::{self, HostSignal, LaunchAction},
};
use serde_json::{Value, json};

use crate::Backend;
use crate::games::extension_events::emit_ext_event;

pub(super) fn bind(b: &Backend) {
    let (w, w1) = (Arc::downgrade(&b.0), Arc::downgrade(&b.0));
    let on_sig = Arc::new(move |sig| {
        let Some(b) = w1.upgrade().map(Backend) else {
            return;
        };
        match sig {
            HostSignal::Event(ev) => emit_ext_event(&b, ev),
            HostSignal::Deactivated(e) => {
                crate::extension_downloads::release_extension_pause(&b, &e)
            }
            HostSignal::Spawn(f) => {
                b.spawn(f);
            }
        }
    });
    bridge::bind_host_callbacks(
        &b.ext_host,
        on_sig,
        Arc::new(move |ctx, m, p| {
            let b = w.upgrade().map(Backend);
            Box::pin(async move { dispatch(b.context("library closed")?, ctx, m, p).await })
        }),
    );
}

async fn dispatch(b: Backend, ctx: ReverseRpcContext, m: String, p: Value) -> Result<Value> {
    ensure!(
        b.ext_host.accepts_data_call(&ctx, &m),
        "data access revoked"
    );
    if m.starts_with("host.downloads.") {
        return crate::extension_downloads::dispatch(b, ctx, &m, p).await;
    }
    if m.starts_with("host.launch.") {
        return dispatch_launch(b, ctx, &m, p).await;
    }
    let (b2, ext_id, op_m) = (b.clone(), ctx.key.ext_id.clone(), m.clone());
    let op = b
        .spawn_blocking(move || {
            let _g = matches!(m.as_str(), "host.sessions.add" | "host.sessions.add_batch")
                .then(|| b2.lock_playtime_guards());
            let sel = b2
                .ext_host
                .host_capabilities()
                .map(|c| c.selected_games())
                .unwrap_or_default();
            bridge::run_scoped_call(
                &b2.ext_host,
                &b2.userdata,
                &b2.library(),
                &ctx,
                (&m, p),
                &sel,
                &|id| b2.is_running(id),
            )
        })
        .await??;
    finish_op(&b, &ext_id, &op_m, op).await
}

async fn finish_op(b: &Backend, ext_id: &str, op_m: &str, op: Operation) -> Result<Value> {
    match op {
        Operation::Reply(res) => {
            for ev in bridge::batch_reply_events(ext_id, op_m, &res) {
                emit_ext_event(b, ev);
            }
            Ok(res)
        }
        Operation::History { key, start, count } => Ok(data::history_page(
            b.achievement_index().await.as_ref(),
            &key,
            start,
            count,
        )),
        Operation::AchievementSet { key, source } => Ok(data::achievement_set_view(
            b.achievement_index().await.as_ref(),
            ext_id,
            &key,
            source.as_deref(),
        )),
        Operation::Import(id, rows) => {
            let added = b.achievement_store.import_history(id.key(), rows).await?;
            if added > 0 {
                b.bus.emit(Event::AchievementProgressChanged(id));
            }
            Ok(json!({ "added": added }))
        }
        Operation::LiveUnlock(id, upd, fresh, ann, rl) => {
            if !ann.is_empty() {
                b.achievement_store
                    .push_live_unlocks(&id.key(), ann.clone());
                b.bus.emit(Event::AchievementsUnlocked(id.clone()));
            }
            if upd > 0 {
                b.bus.emit(Event::AchievementProgressChanged(id.clone()));
            }
            let (evs, reply) =
                bridge::live_unlock_events_and_reply(ext_id, &id, upd, &fresh, ann.len(), rl);
            for ev in evs {
                emit_ext_event(b, ev);
            }
            Ok(reply)
        }
    }
}

async fn dispatch_launch(b: Backend, ctx: ReverseRpcContext, m: &str, p: Value) -> Result<Value> {
    let action = {
        let r = b.running.lock();
        let sess = r.iter().map(|(id, s)| (id, s.started.elapsed().as_secs()));
        let confirm = b
            .ext_host
            .host_capabilities()
            .and_then(|c| c.launch_confirm_hook());
        bridge::prepare_launch_action(
            &ctx,
            m,
            &p,
            sess,
            &b.library(),
            &b.userdata.snapshot(),
            confirm,
        )?
    };
    match action {
        LaunchAction::Reply(v) => Ok(v),
        LaunchAction::Start { id, key } => {
            ensure!(!b.is_running(&id), "game is already running");
            let _game = b.installed_game(&id)?;
            let b2 = b.clone();
            b.spawn(async move {
                if let Err(e) = b2.launch(&id, None, Vec::new()).await {
                    tracing::warn!("launch.start {id}: {e:#}");
                }
            });
            Ok(json!({ "started": true, "key": key }))
        }
        LaunchAction::Stop { id, key } => {
            ensure!(b.is_running(&id), "game is not running");
            b.stop(&id).await?;
            Ok(json!({ "stopped": true, "key": key }))
        }
    }
}

#[cfg(test)]
mod tests;

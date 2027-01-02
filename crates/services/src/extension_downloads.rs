//! Approved queue access for extensions (`own_pause` auto-resume + 6/min cap).

use crate::Backend;
use anyhow::Result;
use irori_core::Event;
use irori_extensions::ext_host::ReverseRpcContext;
use irori_services_userdata::extension_library::bridge::{self, DownloadRoute};
use irori_services_userdata::extension_library::downloads::ExtensionDownloadTracker;
use parking_lot::Mutex;
use serde_json::Value;

fn tracker(b: &Backend) -> std::sync::Arc<Mutex<ExtensionDownloadTracker>> {
    b.get_or_init_extension(Mutex::<ExtensionDownloadTracker>::default)
}

fn finish_mutation(b: &Backend, wake: bool) {
    b.bus.emit(Event::DownloadQueueChanged);
    if wake {
        b.downloads_wake.notify_one();
    }
    crate::games::extension_events::emit_downloads_changed(b, false);
}

pub(crate) fn release_extension_pause(b: &Backend, ext_id: &str) {
    if !tracker(b).lock().release_pause(ext_id) || !b.is_online() {
        return;
    }
    let mut q = b.downloads.lock();
    if q.paused && !q.active.is_empty() {
        q.paused = false;
        q.save();
        drop(q);
        finish_mutation(b, true);
    }
}

pub(super) async fn dispatch(
    b: Backend,
    ctx: ReverseRpcContext,
    method: &str,
    params: Value,
) -> Result<Value> {
    match bridge::route_downloads_request(&ctx, method, &params)? {
        DownloadRoute::List => {
            let (u, l) = (b.userdata.snapshot(), b.library());
            let own = tracker(&b).lock().owns_pause(&ctx.key.ext_id);
            let q = b.downloads.lock();
            Ok(bridge::downloads_list_reply(
                &ctx,
                &q.active,
                &q.finished,
                q.paused,
                own,
                &l,
                &u,
            ))
        }
        DownloadRoute::Control { pause } => {
            let (ext_id, owner) = (ctx.key.ext_id, b.clone());
            b.spawn_blocking(move || {
                let (lib, user) = (owner.library(), owner.userdata.snapshot());
                let mut q = owner.downloads.lock();
                let ok = q
                    .active
                    .iter()
                    .all(|i| !owner.is_extension_download_held(&i.id.runner))
                    && q.running.as_ref().is_none_or(|r| {
                        !matches!(r.stop, Some(crate::downloads::StopReason::Cancel { .. }))
                    });
                let st = tracker(&owner);
                let mut tr = st.lock();
                let flags = (ext_id.as_str(), pause, owner.is_online(), q.paused, ok);
                let (reply, set_paused) =
                    bridge::evaluate_download_control(&mut tr, flags, &q.active, &lib, &user)?;
                if let Some(next_paused) = set_paused {
                    if next_paused {
                        q.pause_running();
                    } else {
                        q.paused = false;
                    }
                    q.save();
                    drop(tr);
                    drop(q);
                    finish_mutation(&owner, !next_paused);
                }
                Ok(reply)
            })
            .await?
        }
    }
}

#[cfg(test)]
#[path = "extension_downloads_tests.rs"]
mod tests;

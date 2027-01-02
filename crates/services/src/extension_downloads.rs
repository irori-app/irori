//! Approved queue access for extensions (`own_pause` auto-resume + 6/min cap).

use crate::Backend;
use crate::downloads::StopReason;
use anyhow::Result;
use irori_extensions::ext_host::ReverseRpcContext;
use irori_services_userdata::extension_library::bridge::{self, DownloadRoute};
use irori_services_userdata::extension_library::downloads::ExtensionDownloadTracker;
use parking_lot::Mutex;
use serde_json::Value;

fn tracker(b: &Backend) -> std::sync::Arc<Mutex<ExtensionDownloadTracker>> {
    b.get_or_init_extension(Mutex::<ExtensionDownloadTracker>::default)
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
        b.emit_queue_changed();
        b.downloads_wake.notify_one();
    }
}

pub(super) async fn dispatch(
    b: Backend,
    ctx: ReverseRpcContext,
    m: &str,
    p: Value,
) -> Result<Value> {
    match bridge::route_downloads_request(&ctx, m, &p)? {
        DownloadRoute::List => {
            let own = tracker(&b).lock().owns_pause(&ctx.key.ext_id);
            let q = b.downloads.lock();
            let lp = |id: &irori_core::GameId| b.statuses.get(id).and_then(|s| s.progress);
            Ok(bridge::downloads_list_reply(
                &ctx,
                &q.active,
                &q.finished,
                (q.paused, own),
                &b.library(),
                &b.userdata.snapshot(),
                &lp,
            ))
        }
        DownloadRoute::Control { pause } => {
            let (ext, b2) = (ctx.key.ext_id, b.clone());
            b.spawn_blocking(move || {
                let mut q = b2.downloads.lock();
                let ok = q
                    .active
                    .iter()
                    .all(|i| !b2.is_extension_download_held(&i.id.runner))
                    && q.running
                        .as_ref()
                        .is_none_or(|r| !matches!(r.stop, Some(StopReason::Cancel { .. })));
                let st = tracker(&b2);
                let mut tr = st.lock();
                let flags = (ext.as_str(), pause, b2.is_online(), q.paused, ok);
                let (reply, next) = bridge::evaluate_download_control(
                    &mut tr,
                    flags,
                    &q.active,
                    &b2.library(),
                    &b2.userdata.snapshot(),
                )?;
                if let Some(p) = next {
                    if p {
                        q.pause_running();
                    } else {
                        q.paused = false;
                    }
                    q.save();
                    drop((tr, q));
                    b2.emit_queue_changed();
                    if !p {
                        b2.downloads_wake.notify_one();
                    }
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

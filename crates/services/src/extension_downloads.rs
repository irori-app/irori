//! Approved queue access for the extension host. A queue operation can only
//! pause or resume work already queued by the user. No paths, URLs, titles,
//! file downloads, history, account data or free-form errors cross the wire.

use crate::Backend;
use anyhow::{Result, bail, ensure};
use irori_core::Event;
use irori_extensions::ext_host::ReverseRpcContext;
use irori_services_userdata::extension_library::downloads::{controllable, visible_queue};
use serde_json::{Value, json};

pub(super) async fn dispatch(
    backend: Backend,
    ctx: ReverseRpcContext,
    method: &str,
    params: Value,
) -> Result<Value> {
    ensure!(
        params.as_object().is_some_and(|m| m.is_empty()),
        "expected an empty request"
    );
    let p = &ctx.manifest.permissions;
    ensure!(
        ctx.key.ext_id == ctx.manifest.id && p.library_read,
        "missing library permission"
    );
    match method {
        "host.downloads.list" if p.downloads_read => {
            let user = backend.userdata.snapshot();
            let lib = backend.library();
            let q = backend.downloads.lock();
            Ok(visible_queue(&q.active, q.paused, &lib, &user))
        }
        "host.downloads.pause" | "host.downloads.resume" if p.downloads_control => {
            let pause = method == "host.downloads.pause";
            let owner = backend.clone();
            backend
                .spawn_blocking(move || control(&owner, pause))
                .await?
        }
        _ => bail!("not an approved queue operation"),
    }
}

fn control(backend: &Backend, pause: bool) -> Result<Value> {
    ensure!(pause || backend.is_online(), "cannot resume while offline");
    let library = backend.library();
    let user = backend.userdata.snapshot();
    let mut queue = backend.downloads.lock();
    // Queue-wide controls must never affect unlisted games, partial/cancelled
    // installs, web downloads, remote files, or items awaiting new approval.
    ensure!(
        controllable(&queue.active, &library, &user)
            && queue
                .active
                .iter()
                .all(|item| !backend.is_extension_download_held(&item.id.runner))
            && queue.running.as_ref().is_none_or(|r| !matches!(
                r.stop,
                Some(crate::downloads::StopReason::Cancel { .. })
            )),
        "queue unavailable"
    );
    if queue.paused == pause {
        return Ok(json!({"paused":pause,"changed":false}));
    }
    if pause {
        queue.pause_running();
    } else {
        queue.paused = false;
    }
    queue.save();
    drop(queue);
    backend.bus.emit(Event::DownloadQueueChanged);
    if !pause {
        backend.downloads_wake.notify_one();
    }
    Ok(json!({"paused":pause,"changed":true}))
}

#[cfg(test)]
#[path = "extension_downloads_tests.rs"]
mod tests;

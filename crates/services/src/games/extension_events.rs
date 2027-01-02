//! Dispatch visible game & download events to extension hooks and scheduler.

use std::sync::Arc;

use irori_core::GameId;
use irori_extensions::event_bus::{ExtEvent, VisibilityCheck};
pub(crate) use irori_extensions::hooks::game_events::Change;
use irori_extensions::hooks::game_events::{Inbox, enqueue};
use irori_services_userdata::extension_library::{bridge, downloads::shareable, parse_visible_key};
use parking_lot::Mutex;

use crate::Backend;

fn vis_check(b: &Backend) -> VisibilityCheck {
    let w = Arc::downgrade(&b.0);
    Arc::new(move |k: &str, h: bool| {
        w.upgrade().is_some_and(|i| {
            let b = Backend(i);
            parse_visible_key(k, &b.library(), &b.userdata.snapshot(), h).is_ok()
        })
    })
}

pub(crate) fn emit_ext_event(b: &Backend, ev: ExtEvent) {
    if let Some(t) = b
        .ext_host
        .event_bus()
        .enqueue(&b.ext_host, ev, vis_check(b))
    {
        b.spawn(t);
    }
}

pub(crate) async fn emit_shutdown(b: &Backend) {
    bridge::emit_shutdown_event(&b.ext_host, vis_check(b)).await;
}

pub(crate) fn emit_downloads_changed(b: &Backend, progress_only: bool) {
    let ev = {
        let q = b.downloads.lock();
        bridge::downloads_event(&q.active, q.paused, progress_only, &|id| {
            b.statuses.get(id).and_then(|s| s.progress)
        })
    };
    emit_ext_event(b, ev);
}

pub(crate) fn emit(b: &Backend, id: &GameId, change: Change) {
    let w = Arc::downgrade(&b.0);
    let vis = move |gid: &GameId| {
        w.upgrade().is_some_and(|i| {
            let b = Backend(i);
            shareable(gid, &b.library(), &b.userdata.snapshot())
        })
    };
    if let Some(t) = enqueue(
        &b.ext_host,
        id,
        change,
        || b.get_or_init_extension(Mutex::<Inbox>::default),
        vis,
    ) {
        b.spawn(t);
    }
    let ok = shareable(id, &b.library(), &b.userdata.snapshot());
    let (sf, evs) = bridge::dispatch_game_change_scheduler(&b.ext_host, id, change, ok);
    if let Some(f) = sf {
        b.spawn(f);
    }
    for ev in evs {
        emit_ext_event(b, ev);
    }
}

#[cfg(test)]
#[path = "extension_events_tests.rs"]
mod tests;

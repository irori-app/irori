//! Dispatch visible game & download events to extension hooks and scheduler.

use std::sync::Arc;

use irori_core::GameId;
use irori_extensions::event_bus::ExtEvent;
pub(crate) use irori_extensions::hooks::game_events::Change;
use irori_extensions::hooks::game_events::{Inbox, enqueue};
use irori_services_userdata::extension_library::{bridge, downloads::shareable, parse_visible_key};
use parking_lot::Mutex;

use crate::Backend;

pub(crate) fn emit_ext_event(b: &Backend, event: ExtEvent) {
    let w = Arc::downgrade(&b.0);
    let vis = Arc::new(move |k: &str, h: bool| {
        w.upgrade().is_some_and(|i| {
            parse_visible_key(
                k,
                &Backend(i.clone()).library(),
                &Backend(i).userdata.snapshot(),
                h,
            )
            .is_ok()
        })
    });
    if let Some(task) = bridge::enqueue_ext_event(&b.ext_host, event, vis) {
        b.spawn(task);
    }
}

pub(crate) fn emit_downloads_changed(b: &Backend, progress_only: bool) {
    let ev = {
        let q = b.downloads.lock();
        bridge::downloads_event(&q.active, q.paused, progress_only)
    };
    emit_ext_event(b, ev);
}

pub(crate) fn emit(b: &Backend, id: &GameId, change: Change) {
    let w = Arc::downgrade(&b.0);
    let vis = move |gid: &GameId| {
        w.upgrade().is_some_and(|i| {
            shareable(
                gid,
                &Backend(i.clone()).library(),
                &Backend(i).userdata.snapshot(),
            )
        })
    };
    if let Some(task) = enqueue(
        &b.ext_host,
        id,
        change,
        || b.get_or_init_extension(Mutex::<Inbox>::default),
        vis,
    ) {
        b.spawn(task);
    }
    let ok = shareable(id, &b.library(), &b.userdata.snapshot());
    let (sched_fut, events) = bridge::dispatch_game_change_scheduler(&b.ext_host, id, change, ok);
    if let Some(fut) = sched_fut {
        b.spawn(fut);
    }
    events.into_iter().for_each(|ev| emit_ext_event(b, ev));
}

#[cfg(test)]
#[path = "extension_events_tests.rs"]
mod tests;

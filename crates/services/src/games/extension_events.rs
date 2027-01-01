//! Send notifications only for games the extension library may reveal.
use std::sync::Arc;

use irori_core::GameId;
pub(crate) use irori_extensions::hooks::game_events::Change;
use irori_extensions::hooks::game_events::{Inbox, enqueue};
use parking_lot::Mutex;

use crate::Backend;
use irori_services_userdata::extension_library::downloads::shareable;

pub(crate) fn emit(backend: &Backend, id: &GameId, change: Change) {
    let owner = Arc::downgrade(&backend.0);
    if let Some(task) = enqueue(
        &backend.ext_host,
        id,
        change,
        || backend.get_or_init_extension(Mutex::<Inbox>::default),
        move |id| {
            owner.upgrade().is_some_and(|b| {
                let b = Backend(b);
                shareable(id, &b.library(), &b.userdata.snapshot())
            })
        },
    ) {
        backend.spawn(task);
    }
}

#[cfg(test)]
#[path = "extension_events_tests.rs"]
mod tests;

//! Only existence changes are hints. Never copy window titles, or use
//! a compositor-supplied app_id as a PID or proof of game identity.
use super::{Arc, Notify};
use tokio::sync::oneshot;
use wayland_client::{
    Connection, Dispatch, QueueHandle, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self as item, ExtForeignToplevelHandleV1 as Item},
    ext_foreign_toplevel_list_v1::{self as list, ExtForeignToplevelListV1 as List},
};

#[derive(Default)]
struct Events {
    changed: bool,
    finished: bool,
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<List, ()> for Events {
    fn event(
        s: &mut Self,
        _: &List,
        event: list::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            list::Event::Toplevel { .. } => s.changed = true,
            list::Event::Finished => s.finished = true,
            _ => {}
        }
    }
    event_created_child!(Events,List,[list::EVT_TOPLEVEL_OPCODE=>(Item,())]);
}
impl Dispatch<Item, ()> for Events {
    fn event(
        s: &mut Self,
        proxy: &Item,
        event: item::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, item::Event::Closed) {
            proxy.destroy();
            s.changed = true;
        }
    }
}

pub(super) fn listen(wake: Arc<Notify>) -> anyhow::Result<oneshot::Sender<()>> {
    use std::os::fd::AsFd as _;
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Events>(&conn)?;
    let list: List = globals.bind(&queue.handle(), 1..=1, ())?;
    let mut state = Events::default();
    queue.roundtrip(&mut state)?;
    anyhow::ensure!(!state.finished, "toplevel feed unavailable");
    // A snapshot follows installation, so ignore the initial list.
    state.changed = false;
    let fd = async_io::Async::new_nonblocking(conn.as_fd().try_clone_to_owned()?)?;
    let (tx, mut stop) = oneshot::channel();
    irori_core::task::spawn(async move {
        let _list = list;
        loop {
            if queue.dispatch_pending(&mut state).is_err()
                || state.finished
                || conn.flush().is_err()
            {
                break;
            }
            if std::mem::take(&mut state.changed) {
                wake.notify_one();
            }
            let Some(read) = queue.prepare_read() else {
                continue;
            };
            tokio::select! {
                _=&mut stop=>return,
                ready=fd.readable()=>if ready.is_err(){break},
            }
            if let Err(err) = read.read() {
                if matches!(err,wayland_client::backend::WaylandError::Io(ref e) if e.kind()==std::io::ErrorKind::WouldBlock)
                {
                    continue;
                }
                break;
            }
        }
        stop.close();
        wake.notify_one();
    });
    Ok(tx)
}

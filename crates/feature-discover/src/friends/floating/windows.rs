//! List and conversation surfaces use a regular GPUI component Root so
//! inputs, IME, shortcuts, popovers, notifications and art work as in Irori.
use super::{
    Desktop, Detached, FriendsDialog, Handoff, Identity, Panel, Surface, available, chat_seen,
    display_dock, is_free, placement, refresh, remove,
};
use crate::friends::{self, FriendsSource};
use gpui_kit::base::Root;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Styled as _, Window, WindowKind, px,
    transparent_black,
};
use irori_ui::i18n::t;

fn open(
    which: Surface,
    parent: Option<AnyWindowHandle>,
    transfer: &mut Option<Handoff>,
    cx: &mut App,
) -> anyhow::Result<Panel> {
    let dock = display_dock(cx).ok_or_else(|| anyhow::anyhow!("no desktop display"))?;
    let parent = parent.and_then(|w| w.update(cx, |_, w, _| w.bounds()).ok());
    // Only a compositor offering client decorations reserves the Linux
    // shadow. Adding that margin on bare X11 would put controls offscreen.
    let pad = cx
        .global::<Desktop>()
        .main
        .and_then(|m| {
            m.update(cx, |_, w, _| {
                if matches!(w.window_decorations(), gpui_kit::Decorations::Client { .. }) {
                    w.client_inset().unwrap_or_default()
                } else {
                    px(0.)
                }
            })
            .ok()
        })
        .unwrap_or_default();
    let bounds = dock.panel(which, parent).dilate(pad);
    let mut options = placement::options(WindowKind::Normal, bounds, false);
    options.window_min_size = Some(gpui_kit::size(
        (px(300.) * dock.scale + pad * 2.).min(bounds.size.width),
        (px(360.) * dock.scale + pad * 2.).min(bounds.size.height),
    ));
    let detached = which == Surface::Chat;
    let mut created = None;
    let handle = cx.open_window(options, |w, cx| {
        w.set_window_title(&t("manage.friends.title"));
        let view = if detached {
            let store = friends::steam_store(cx);
            cx.new(|cx| FriendsDialog::new(store, None, None, FriendsSource::Steam, w, cx))
        } else {
            friends::make_view(FriendsSource::All, w, cx)
        };
        view.update(cx, |v, cx| {
            v.mini = !detached;
            v.detached = detached;
            if detached {
                v.refresh = None;
            } else {
                v.reset_groups(cx);
            }
            v.focus.focus(w, cx);
            v._subscriptions
                .push(cx.observe_window_activation(w, |this, w, cx| {
                    if w.is_window_active()
                        && let Some(c) = &this.chat
                        && c.connected()
                    {
                        chat_seen(c.friend, cx);
                    }
                }));
            if let Some(handoff) = transfer.take() {
                v.receive_chat(handoff, w, cx);
            }
        });
        let weak = view.downgrade();
        if detached {
            let closer = weak.clone();
            w.on_window_should_close(cx, move |_, cx| {
                closer
                    .update(cx, |v, cx| {
                        if let Some(h) = v.take_chat(cx) {
                            return_draft(h, cx);
                        }
                    })
                    .ok();
                true
            });
        }
        created = Some(weak);
        cx.new(|cx| Root::new(view, w, cx).bg(transparent_black()))
    })?;
    Ok(Panel {
        handle: handle.into(),
        view: created.ok_or_else(|| anyhow::anyhow!("no Friends view"))?,
    })
}

fn activate(panel: &Panel, cx: &mut App) {
    let view = panel.view.clone();
    panel
        .handle
        .update(cx, move |_, w, cx| {
            w.activate_window();
            view.update(cx, |v, cx| {
                if let Some(chat) = &v.chat {
                    if chat.connected() {
                        chat_seen(chat.friend, cx);
                    }
                    chat.focus.focus(w, cx);
                } else {
                    v.focus.focus(w, cx);
                }
            })
            .ok();
        })
        .ok();
}

pub(super) fn open_list(cx: &mut App) {
    let state = cx.global::<Desktop>();
    if let Some(list) = state.list.clone() {
        activate(&list, cx);
        return;
    }
    if state.dock.is_none() {
        return;
    }
    let kind = if is_free(cx) {
        Surface::Free
    } else {
        Surface::List
    };
    match open(kind, None, &mut None, cx) {
        Ok(panel) => {
            let state = cx.global_mut::<Desktop>();
            let prev = state.parked.take();
            state.list = Some(panel.clone());
            if let Some(stored) = prev {
                let view = panel.view.clone();
                panel
                    .handle
                    .update(cx, move |_, w, cx| resume(stored, view, w, cx))
                    .ok();
            }
            activate(&panel, cx);
            refresh(cx);
        }
        Err(e) => tracing::warn!("opening mini Friends window: {e:#}"),
    }
}

fn resume(
    old: Entity<FriendsDialog>,
    new: gpui_kit::WeakEntity<FriendsDialog>,
    w: &mut Window,
    cx: &mut App,
) {
    old.update(cx, |prev, cx| {
        if prev.sync_accounts(cx) {
            return;
        }
        let session = prev.take_chat(cx);
        new.update(cx, |next, cx| {
            if prev.owners != next.owners {
                return;
            }
            next.chat_drafts = std::mem::take(&mut prev.chat_drafts);
            next.collapsed = std::mem::take(&mut prev.collapsed);
            next.offline_open = std::mem::take(&mut prev.offline_open);
            next.filter = prev.filter;
            let text = prev.search.read(cx).value();
            if !text.is_empty() {
                next.search.update(cx, |s, cx| s.set_value(text, w, cx));
            }
            next.rebuild(cx);
            if let Some(session) = session {
                next.receive_chat(session, w, cx);
            }
            cx.notify();
        })
        .ok();
    })
}

pub(super) fn park(cx: &mut App) {
    let Some(panel) = cx.global_mut::<Desktop>().list.take() else {
        return;
    };
    if let Some(view) = panel.view.upgrade() {
        // Retain only the small conversation state, filter and drafts. The
        // editor will be rebound to the new window when the user returns.
        view.update(cx, |v, cx| {
            v.refresh = None;
            v.requests.clear();
            v.refreshing.clear();
            v.artwork = Default::default();
            v.activity = Default::default();
            v.keyboard = None;
            v.images = irori_ui::art::LruImageCache::new(1, cx);
            v.remember_profile();
            v.steam_friends = friends::Load::Idle;
            v.xbox_friends = friends::Load::Idle;
            v.battlenet_friends = friends::Load::Idle;
        });
        cx.global_mut::<Desktop>().parked = Some(view);
    }
    remove(panel.handle, cx);
    refresh(cx);
}

pub(in crate::friends) fn page_opened(view: &Entity<FriendsDialog>, w: &mut Window, cx: &mut App) {
    if !available(cx) {
        return;
    }
    let page = Panel {
        handle: w.window_handle(),
        view: view.downgrade(),
    };
    let state = cx.global_mut::<Desktop>();
    state.page = Some(page.clone());
    if let Some(h) = state.returning.take() {
        cx.defer(move |cx| deliver(h, page, cx));
    }
}

pub(in crate::friends) fn focus_chat(
    identity: Identity,
    friend: u64,
    cx: &mut Context<FriendsDialog>,
) -> bool {
    let Some(state) = cx.try_global::<Desktop>() else {
        return false;
    };
    if let Some(d) = &state.detached
        && d.identity == identity
        && d.friend == friend
    {
        let panel = d.panel.clone();
        cx.defer(move |cx| activate(&panel, cx));
        return true;
    }
    // A conversation may already be open in the full page or compact
    // list. Focus its editor instead of requesting a second Aurelia stream.
    for panel in state.page.iter().chain(&state.list) {
        if panel.view != cx.weak_entity()
            && let Some(view) = panel.view.upgrade()
            && view.read(cx).owners.steam == Some(identity)
            && view
                .read(cx)
                .chat
                .as_ref()
                .is_some_and(|c| c.friend == friend)
        {
            let existing = panel.clone();
            cx.defer(move |cx| activate(&existing, cx));
            return true;
        }
    }
    if let Some(parked) = &state.parked {
        let v = parked.read(cx);
        if v.owners.steam == Some(identity)
            && v.chat.as_ref().is_some_and(|c| c.friend == friend)
            && state.dock.is_some()
        {
            cx.defer(open_list);
            return true;
        }
    }
    false
}

pub(in crate::friends) fn detach(
    handoff: Handoff,
    w: &mut Window,
    cx: &mut Context<FriendsDialog>,
) {
    let origin = Panel {
        handle: w.window_handle(),
        view: cx.weak_entity(),
    };
    let identity = handoff.identity();
    let friend = handoff.friend();
    cx.defer(move |cx| {
        let mut transfer = Some(handoff);
        if available(cx) && cx.global::<Desktop>().detached.is_none() {
            match open(Surface::Chat, Some(origin.handle), &mut transfer, cx) {
                Ok(panel) => {
                    cx.global_mut::<Desktop>().detached = Some(Detached {
                        panel: panel.clone(),
                        origin,
                        identity,
                        friend,
                    });
                    refresh(cx);
                    activate(&panel, cx);
                    return;
                }
                Err(e) => tracing::warn!("detaching Steam conversation: {e:#}"),
            }
        }
        if let Some(h) = transfer {
            deliver(h, origin, cx);
        }
    })
}

fn deliver(h: Handoff, panel: Panel, cx: &mut App) {
    let view = panel.view;
    panel
        .handle
        .update(cx, move |_, w, cx| {
            view.update(cx, |v, cx| {
                if v.receive_chat(h, w, cx) {
                    w.activate_window();
                }
            })
            .ok();
        })
        .ok();
}

pub(in crate::friends) fn attach(h: Handoff, w: &mut Window, cx: &mut Context<FriendsDialog>) {
    let current = w.window_handle();
    cx.defer(move |cx| {
        let Some(d) = cx.global_mut::<Desktop>().detached.take() else {
            return;
        };
        if d.panel.handle != current {
            cx.global_mut::<Desktop>().detached = Some(d);
            return;
        }
        let desktop = cx.global::<Desktop>();
        let source_is_main = Some(d.origin.handle) == desktop.main;
        let origin = if d.origin.view.upgrade().is_some() && cx.windows().contains(&d.origin.handle)
        {
            Some(d.origin.clone())
        } else if source_is_main || desktop.dock.is_none() {
            desktop.page.clone().filter(|p| p.view.upgrade().is_some())
        } else {
            open_list(cx);
            cx.global::<Desktop>().list.clone()
        };
        if let Some(panel) = origin {
            deliver(h, panel, cx);
            remove(current, cx);
        } else if let Some(show) = cx.global::<Desktop>().show.clone() {
            // Navigation can evict the original Friends page. Its next
            // instance consumes the handoff after the new root has rendered.
            cx.global_mut::<Desktop>().returning = Some(h);
            show(irori_ui::Route::Friends, cx);
            remove(current, cx);
        } else {
            // The originating page may have been evicted while the bubble
            // was disabled. Never discard a live conversation on that path.
            let panel = d.panel.clone();
            cx.global_mut::<Desktop>().detached = Some(d);
            deliver(h, panel, cx);
        }
    })
}

fn return_draft(h: Handoff, cx: &mut App) {
    let Some(s) = cx.try_global::<Desktop>() else {
        return;
    };
    let peer = s
        .detached
        .as_ref()
        .and_then(|d| d.origin.view.upgrade())
        .or_else(|| s.list.as_ref()?.view.upgrade())
        .or_else(|| s.parked.clone())
        .or_else(|| s.page.as_ref()?.view.upgrade());
    if let Some(peer) = peer {
        peer.update(cx, |v, cx| v.receive_draft(h, cx));
    }
}

pub(in crate::friends) fn close_detached(w: &mut Window, cx: &mut Context<FriendsDialog>) {
    let view = cx.weak_entity();
    w.defer(cx, move |w, cx| {
        view.update(cx, |v, cx| {
            if let Some(h) = v.take_chat(cx) {
                return_draft(h, cx);
            }
        })
        .ok();
        w.remove_window();
    })
}

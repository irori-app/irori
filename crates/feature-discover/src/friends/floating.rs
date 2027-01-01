//! Desktop-only Friends windows. The small non-activating bubble has no
//! roster or network job. The list is created on demand. Only an explicitly
//! opened conversation receives live chat. The optional account watcher reads counts.
mod bubble;
pub(super) mod inbox;
mod placement;
#[cfg(test)]
mod tests;
mod windows;

use gpui_kit::InteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, Global, IntoElement, Pixels,
    Styled as _, Subscription, WeakEntity, Window, WindowId,
};
use irori_ui::i18n::t;
use irori_ui::{Route, models, nav};
use std::rc::Rc;

use super::{FriendsDialog, chat::Handoff, steam_store};
use placement::{Dock, Surface};

type Show = Rc<dyn Fn(Route, &mut App)>;
type Identity = (u64, u64);
#[derive(Clone)]
struct Panel {
    handle: AnyWindowHandle,
    view: WeakEntity<FriendsDialog>,
}
struct Detached {
    panel: Panel,
    origin: Panel,
    identity: Identity,
    friend: u64,
}
struct Alert {
    owner: Identity,
    friend: u64,
    avatar: String,
    name: String,
    target: WeakEntity<FriendsDialog>,
}

#[derive(Default)]
struct Desktop {
    show: Option<Show>,
    main: Option<AnyWindowHandle>,
    page: Option<Panel>,
    returning: Option<Handoff>,
    visible: bool,
    screen: Option<Bounds<Pixels>>,
    bubble: Option<AnyWindowHandle>,
    dock: Option<Dock>,
    list: Option<Panel>,
    free: bool,
    detached: Option<Detached>,
    parked: Option<Entity<FriendsDialog>>,
    inbox: inbox::Inbox,
    alert: Option<Alert>,
    observers: Vec<Subscription>,
}

impl Global for Desktop {}

/// Install once, after the desktop store ports and navigation model.
pub fn install(show: impl Fn(Route, &mut App) + 'static, cx: &mut App) {
    if cx.has_global::<Desktop>() {
        return;
    }
    cx.set_global(Desktop {
        show: Some(Rc::new(show)),
        ..Default::default()
    });
    let settings = models(cx).settings.clone();
    let accounts = models(cx).accounts.clone();
    let nav = nav::navigator(cx);
    cx.observe(&settings, |_, cx| cx.defer(reconcile)).detach();
    cx.observe(&accounts, |_, cx| cx.defer(reconcile)).detach();
    cx.observe(&nav, |_, cx| cx.defer(reconcile)).detach();
    cx.on_window_closed(closed).detach();
}

/// A real main window was created or restored from the tray.
pub fn main_opened(handle: AnyWindowHandle, cx: &mut App) {
    if !available(cx) {
        return;
    }
    let state = cx.global_mut::<Desktop>();
    state.main = Some(handle);
    state.observers.clear();
    handle
        .update(cx, |_, w, cx| {
            let screen = w.display(cx).map(|d| d.visible_bounds());
            let state = cx.global_mut::<Desktop>();
            state.visible = w.is_visible();
            state.screen = screen;
            state
                .observers
                .push(w.observe_window_visibility(move |v, _, cx| {
                    if cx.global::<Desktop>().main == Some(handle) {
                        cx.global_mut::<Desktop>().visible = v.is_visible();
                        cx.defer(reconcile);
                    }
                }));
            state.observers.push(w.observe_window_display(move |w, cx| {
                if cx.global::<Desktop>().main == Some(handle) {
                    let bounds = w.display(cx).map(|d| d.visible_bounds());
                    cx.global_mut::<Desktop>().screen = bounds;
                    cx.defer(reconcile);
                }
            }));
        })
        .ok();
    cx.defer(reconcile);
}

/// Closing to the tray releases auxiliary windows and private session state.
/// Minimizing the actual window instead follows the user's separate choice.
pub fn main_closed(cx: &mut App) {
    if !available(cx) {
        return;
    }
    let state = cx.global_mut::<Desktop>();
    state.main = None;
    state.returning = None;
    state.page = None;
    state.observers.clear();
    state.alert = None;
    state.parked = None;
    state.dock = None;
    state.free = false;
    let ids = [
        state.bubble.take(),
        state.list.take().map(|l| l.handle),
        state.detached.take().map(|d| d.panel.handle),
    ];
    for id in ids.into_iter().flatten() {
        remove(id, cx);
    }
}

pub(super) fn available(cx: &App) -> bool {
    cx.has_global::<Desktop>()
}

fn closed(cx: &mut App, id: WindowId) {
    let state = cx.global_mut::<Desktop>();
    if state.bubble.is_some_and(|w| w.window_id() == id) {
        state.bubble = None;
        state.dock = None;
    }
    if state
        .list
        .as_ref()
        .is_some_and(|l| l.handle.window_id() == id)
    {
        state.list = None;
    }
    if state
        .detached
        .as_ref()
        .is_some_and(|d| d.panel.handle.window_id() == id)
    {
        state.detached = None;
        state.alert = None;
    }
    refresh(cx);
}

fn remove(handle: AnyWindowHandle, cx: &mut App) {
    handle.update(cx, |_, w, _| w.remove_window()).ok();
}

fn display_dock(cx: &App) -> Option<Dock> {
    let display = cx
        .global::<Desktop>()
        .screen
        .or_else(|| cx.primary_display().map(|d| d.visible_bounds()))?;
    let ui = &models(cx).settings.read(cx).app.ui;
    let scale = (f32::from(cx.theme().font_size) / 18.).clamp(0.85, 1.75);
    Some(Dock {
        display,
        left: ui.friends_bubble_left,
        y: ui.friends_bubble_y.clamp(0., 1.),
        scale,
    })
}

fn enabled(opt_in: bool, minimized: bool, visible: bool, desktop: bool) -> bool {
    opt_in && desktop && (visible || minimized)
}

fn reconcile(cx: &mut App) {
    let identity = steam_store(cx)
        .and_then(|s| s.friends_identity())
        .filter(|_| !models::working_offline(cx));
    cx.global_mut::<Desktop>().inbox.reset_if_changed(identity);
    let state = cx.global::<Desktop>();
    let Some(_main) = state.main else { return };
    let ui = &models(cx).settings.read(cx).app.ui;
    if !ui.friends_bubble
        && state.bubble.is_none()
        && state.list.is_none()
        && state.parked.is_none()
        && state.alert.is_none()
        && state.detached.is_none()
        && state.returning.is_none()
    {
        return;
    }
    let desktop = *nav::navigator(cx).read(cx).current() != Route::BigPicture;
    let wanted = enabled(
        ui.friends_bubble,
        ui.friends_bubble_minimized,
        state.visible,
        desktop,
    );
    let keep = ui.friends_bubble;
    let dock = wanted.then(|| display_dock(cx)).flatten();
    let changed = dock != state.dock;
    let identity = steam_store(cx).and_then(|s| s.friends_identity());
    let offline = models::working_offline(cx);
    let discard = state
        .parked
        .as_ref()
        .is_some_and(|p| offline || p.read(cx).owners.steam != identity);
    let stale = state
        .alert
        .as_ref()
        .is_some_and(|a| offline || Some(a.owner) != identity || a.target.upgrade().is_none());
    let invalid_chat = state
        .detached
        .as_ref()
        .is_some_and(|d| offline || Some(d.identity) != identity);
    let state = cx.global_mut::<Desktop>();
    if offline
        || state
            .returning
            .as_ref()
            .is_some_and(|h| Some(h.identity()) != identity)
    {
        state.returning = None;
    }
    if discard || !keep {
        state.parked = None;
    }
    if stale || !keep {
        state.alert = None;
    }
    if invalid_chat && let Some(chat) = state.detached.take() {
        remove(chat.panel.handle, cx);
    }
    if changed {
        if let Some(prev) = cx.global_mut::<Desktop>().bubble.take() {
            remove(prev, cx);
        }
        cx.global_mut::<Desktop>().dock = dock;
    }
    if let Some(dock) = dock {
        if cx.global::<Desktop>().bubble.is_none() {
            match bubble::open(dock, cx) {
                Ok(handle) => cx.global_mut::<Desktop>().bubble = Some(handle),
                Err(e) => tracing::warn!("opening Friends bubble: {e:#}"),
            }
        }
        if changed && cx.global::<Desktop>().list.is_some() && !is_free(cx) {
            windows::park(cx);
            windows::open_list(cx);
        }
    } else if keep {
        windows::park(cx);
    } else {
        let state = cx.global_mut::<Desktop>();
        state.free = false;
        if let Some(list) = state.list.take() {
            remove(list.handle, cx);
        }
    }
    refresh(cx);
}

fn refresh(cx: &mut App) {
    let state = cx.global_mut::<Desktop>();
    if state
        .alert
        .as_ref()
        .is_some_and(|a| state.inbox.count(a.friend) == 0)
    {
        state.alert = None;
    }
    let bubble = state.bubble;
    let page = state.page.as_ref().map(|p| p.view.clone());
    let list = state.list.as_ref().map(|l| l.view.clone());
    cx.defer(move |cx| {
        if let Some(w) = bubble {
            w.update(cx, |_, window, _| window.refresh()).ok();
        }
        if let Some(page) = page {
            page.update(cx, |_, cx| cx.notify()).ok();
        }
        if let Some(list) = list {
            list.update(cx, |_, cx| cx.notify()).ok();
        }
    });
}

pub(super) fn can_detach(cx: &App) -> bool {
    cx.try_global::<Desktop>()
        .is_some_and(|s| s.detached.is_none())
}

pub(super) fn toggle_button(cx: &App) -> AnyElement {
    let active = models(cx).settings.read(cx).app.ui.friends_bubble;
    let text = if active {
        t("manage.friends.float.disable")
    } else {
        t("manage.friends.float.enable")
    };
    Button::new("friends-floating-toggle")
        .debug_selector(|| "friends-floating-toggle".into())
        .ghost()
        .selected(active)
        .toggled(active)
        .rounded_full()
        .icon(IconName::Users)
        .tooltip(text.clone())
        .accessibility_label(text)
        .on_click(move |_, _, cx| {
            let backend = irori_ui::backend(cx);
            let setter = backend.clone();
            drop(backend.spawn_blocking(move || {
                setter
                    .settings
                    .update_app(|app| app.ui.friends_bubble = !active)
            }));
        })
        .into_any_element()
}

pub(super) fn minimize(window: &mut Window, cx: &mut App) {
    if available(cx)
        && cx
            .global::<Desktop>()
            .list
            .as_ref()
            .is_some_and(|l| l.handle == window.window_handle())
    {
        cx.defer(windows::park);
    }
}

pub(super) fn is_free(cx: &App) -> bool {
    cx.try_global::<Desktop>().is_some_and(|s| s.free)
}

pub(super) fn toggle_free(_: &mut Window, cx: &mut App) {
    if !available(cx) {
        return;
    }
    cx.defer(|cx| {
        let free = !is_free(cx);
        windows::park(cx);
        cx.global_mut::<Desktop>().free = free;
        windows::open_list(cx);
    })
}

fn navigate(route: Route, cx: &mut App) {
    if let Some(show) = cx.try_global::<Desktop>().and_then(|s| s.show.clone()) {
        cx.defer(move |cx| {
            windows::park(cx);
            show(route, cx);
        })
    }
}
pub(super) fn show_full(cx: &mut App) {
    navigate(Route::Friends, cx);
}
pub(super) fn settings(cx: &mut App) {
    navigate(Route::Settings("field:iroriUi.friendsBubble".into()), cx);
}

pub(super) fn unread(friend: u64, cx: &App) -> usize {
    inbox::state(cx).map_or(0, |inbox| inbox.count(friend))
}

pub(super) fn chat_seen(friend: u64, cx: &mut App) {
    if unread(friend, cx) > 0 {
        let state = cx.global_mut::<Desktop>();
        state.inbox.seen(friend);
        if state.alert.as_ref().is_some_and(|a| a.friend == friend) {
            state.alert = None;
        }
        refresh(cx);
    }
}

pub(super) fn incoming(
    identity: Identity,
    friend: u64,
    stamp: u64,
    cx: &mut Context<FriendsDialog>,
) {
    if !available(cx) {
        return;
    }
    let view = cx.weak_entity();
    cx.defer(move |cx| {
        let state = cx.global::<Desktop>();

        let Some(sender) = view.upgrade() else { return };
        let source = sender.read(cx);
        if source.owners.steam != Some(identity) {
            return;
        }
        let Some((id, avatar)) = source.unread_profile() else {
            return;
        };
        if id != friend {
            return;
        }
        let name = source
            .chat
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let window = if source.detached {
            state.detached.as_ref().map(|d| d.panel.handle)
        } else if source.mini {
            state
                .list
                .as_ref()
                .filter(|l| l.view == view)
                .map(|l| l.handle)
        } else {
            state.main
        };
        let visible = !source.info
            && !source.social.open
            && window.is_some_and(|w| {
                w.update(cx, |_, w, _| w.is_window_active() && w.is_visible())
                    .unwrap_or(false)
            });
        let state = cx.global_mut::<Desktop>();
        state.inbox.reset_if_changed(Some(identity));
        state.inbox.live(friend, stamp, visible);
        if visible {
            refresh(cx);
            return;
        }
        let notify = state.inbox.notifications.then(|| state.inbox.total());
        state.alert = Some(Alert {
            owner: identity,
            friend,
            avatar,
            name,
            target: view,
        });
        if let Some(count) = notify {
            inbox::notify(count, cx);
        }
        refresh(cx);
    })
}

pub(super) use windows::page_opened;
pub(super) use windows::{attach, close_detached, detach, focus_chat};

#[cfg(test)]
pub(super) fn park_for_test(view: Entity<FriendsDialog>, cx: &mut App) {
    cx.global_mut::<Desktop>().parked = Some(view);
}

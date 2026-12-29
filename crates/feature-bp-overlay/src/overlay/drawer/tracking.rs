//! Watch only the installed surface. Closing or replacing it drops its
//! subscriptions and cancels both halves of the geometry watcher.

use gpui_kit::{DisplayChanges, DisplayEvent, DisplayId, Task, px};
use irori_services::game_window::{WindowRect, watch_wayland_game, watch_x11_popup};
use tokio::sync::watch;

use super::metrics::{self, DisplayMetrics};
use super::*;

pub(super) struct Tracking {
    _display: Subscription,
    _bounds: Subscription,
    _outputs: Subscription,
    _theme: Subscription,
    requested: Option<DisplayId>,
    worker: Option<Worker>,
}

struct Worker {
    _task: Task<()>,
    popup_layout: Option<watch::Sender<DisplayMetrics>>,
}

pub(super) fn attach(
    handle: AnyWindowHandle,
    view: &Entity<OverlayDrawerView>,
    meta: &mut DrawerSurfaceMeta,
    cx: &mut App,
) -> Option<Tracking> {
    let (display, bounds, scale) = handle
        .update(cx, |_, window, cx| {
            // GPUI draws once before the surface metadata is installed.
            if window.rem_size() != meta.metrics.rem() {
                window.refresh();
            }
            let display = window.observe_window_display(move |_, cx| refresh(handle, cx));
            let bounds = view.update(cx, |_, cx| {
                cx.observe_window_bounds(window, move |_, _, cx| refresh(handle, cx))
            });
            (display, bounds, window.scale_factor())
        })
        .ok()?;
    meta.metrics.scale_factor = scale;
    let theme = cx.observe_global::<gpui_kit::component::Theme>(move |cx| refresh(handle, cx));
    let outputs = cx.observe_displays(move |event, cx| {
        if topology_changed(event) {
            cx.defer(move |cx| {
                let Some(open) = current(handle, cx) else {
                    return;
                };
                if open.meta.x11_window.is_none() {
                    let worker = watch(handle, &open.meta, cx);
                    if let Some(track) = global_state(cx)
                        .open
                        .as_mut()
                        .and_then(|o| o.tracking.as_mut())
                    {
                        track.worker = worker;
                    }
                    update(handle, None, cx);
                }
            });
        }
    });
    if meta.x11_window.is_none() {
        refresh(handle, cx);
    }
    Some(Tracking {
        _display: display,
        _bounds: bounds,
        _outputs: outputs,
        _theme: theme,
        requested: meta.metrics.id,
        worker: watch(handle, meta, cx),
    })
}

fn topology_changed(event: DisplayEvent) -> bool {
    match event {
        DisplayEvent::Added(_) | DisplayEvent::Removed(_) => true,
        DisplayEvent::Changed { changes, .. } => changes.contains(DisplayChanges::BOUNDS),
        _ => false,
    }
}

pub(super) fn current(handle: AnyWindowHandle, cx: &App) -> Option<&OpenDrawer> {
    cx.try_global::<DrawerGlobal>()?
        .open
        .as_ref()
        .filter(|o| o.window == handle)
}

fn refresh(handle: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| update(handle, None, cx));
}

fn watch(handle: AnyWindowHandle, meta: &DrawerSurfaceMeta, cx: &App) -> Option<Worker> {
    let popup = meta.x11_window;
    if popup.is_none() && cx.displays().len() < 2 {
        return None;
    }
    let (tx, mut rx) = watch::channel(None);
    let source = irori_ui::backend(cx);
    if source.is_isolated() {
        return None;
    }
    let game = meta.game_id.clone();
    let side = meta.side;
    let popup_layout = popup.map(|_| watch::Sender::new(meta.metrics));
    let layout = popup_layout.as_ref().map(watch::Sender::subscribe);
    let worker = irori_ui::state::run_infallible(cx, async move {
        let result = if let Some((popup, layout)) = popup.zip(layout) {
            let place = move |output, metrics: DisplayMetrics| {
                DisplayMetrics::native(output, metrics.scale_factor, metrics.base_rem)
                    .native_drawer(side)
            };
            watch_x11_popup(source, game, popup, layout, place, tx).await
        } else {
            watch_wayland_game(source, game, tx).await
        };
        if let Err(err) = result {
            tracing::debug!("drawer is using the compositor output: {err:#}");
        }
    })
    .abort_on_drop();
    let task = cx.spawn(async move |cx| {
        let _worker = worker;
        while rx.changed().await.is_ok() {
            let rect = *rx.borrow_and_update();
            cx.update(|cx| update(handle, rect, cx));
        }
    });
    Some(Worker {
        _task: task,
        popup_layout,
    })
}

fn update(handle: AnyWindowHandle, rect: Option<WindowRect>, cx: &mut App) {
    let Ok((surface, scale)) = handle.update(cx, |_, window, cx| {
        (window.display(cx).map(|d| d.id()), window.scale_factor())
    }) else {
        return;
    };
    let Some(open) = current(handle, cx) else {
        return;
    };
    let old = open.meta.metrics;
    let requested = open.tracking.as_ref().and_then(|t| t.requested);
    let side = open.meta.side;
    let x11 = open.meta.x11_window.is_some();
    let base_rem = metrics::base_rem(cx);
    let rescale_popup = x11 && (old.scale_factor != scale || old.base_rem != base_rem);
    let next = if x11 {
        // A DPI or text-size change can arrive without a RandR event.
        if rect.is_none() && !rescale_popup {
            return;
        }
        DisplayMetrics::native(rect.unwrap_or_else(|| old.native_bounds()), scale, base_rem)
    } else {
        let outputs: Vec<_> = cx
            .hw
            .displays()
            .into_iter()
            .map(|d| DisplayMetrics {
                id: Some(d.id()),
                bounds: d.bounds(),
                scale_factor: scale,
                base_rem,
            })
            .filter(|d| d.bounds.size.width > px(0.) && d.bounds.size.height > px(0.))
            .collect();
        let primary = cx.primary_display().map(|d| d.id());
        let Some(next) = metrics::resolve(&outputs, rect, surface.or(old.id), primary) else {
            return;
        };
        // Layer-shell output is immutable. Unbind a vanished target when
        // there is no primary. Avoid retry loops if a compositor assigned a
        // different output than requested.
        let detached = next.id.is_none() && old.id.is_some();
        let moving =
            next.id != surface && next.id != old.id && (rect.is_some() || old.id.is_some());
        if detached || moving {
            if detached || next.id != requested {
                replace(None, None, Some(next), cx);
            }
            return;
        }
        next
    };
    if old == next {
        return;
    }
    if rescale_popup
        && let Some(layout) = open
            .tracking
            .as_ref()
            .and_then(|t| t.worker.as_ref())
            .and_then(|w| w.popup_layout.as_ref())
        && layout.send(next).is_err()
        && old.native_drawer(side) != next.native_drawer(side)
    {
        // Without RandR, resize alone would leave a right-hand popup at
        // its old origin. Reuse the view and lease at the new bounds.
        replace(None, None, Some(next), cx);
        return;
    }
    if let Some(open) = global_state(cx).open.as_mut() {
        open.meta.metrics = next;
    }
    if let Err(err) = handle.update(cx, |_, window, _| {
        if !x11 && next.drawer(side).size != old.drawer(side).size {
            window.resize(next.drawer(side).size);
        }
        window.refresh();
    }) {
        tracing::debug!(?err, "drawer closed while updating display metrics");
    }
}

pub(super) fn keyboard(enable: bool, cx: &mut App) {
    defer_change(None, Some(enable), cx);
}

pub(super) fn side(side: OverlaySide, cx: &mut App) {
    defer_change(Some(side), None, cx);
}

fn defer_change(side: Option<OverlaySide>, keyboard: Option<bool>, cx: &mut App) {
    // Hooks run inside an update of the view that the replacement reuses.
    let Some(view) = global_state(cx).open.as_ref().map(|o| o.view.entity_id()) else {
        return;
    };
    cx.defer(move |cx| {
        if global_state(cx)
            .open
            .as_ref()
            .is_some_and(|o| o.view.entity_id() == view)
        {
            replace(side, keyboard, None, cx);
        }
    });
}

fn replace(
    next_side: Option<OverlaySide>,
    next_kb: Option<bool>,
    target: Option<DisplayMetrics>,
    cx: &mut App,
) {
    let Some(current) = global_state(cx).open.as_ref() else {
        return;
    };
    let side = next_side.unwrap_or(current.meta.side);
    let physical_keyboard = next_kb.unwrap_or(current.meta.physical_keyboard);
    let metrics = target.unwrap_or(current.meta.metrics);
    if side == current.meta.side
        && physical_keyboard == current.meta.physical_keyboard
        && metrics == current.meta.metrics
    {
        return;
    }
    let previous = current.window;
    let existing_view = current.view.clone();
    let game_id = current.meta.game_id.clone();
    let lease = Rc::clone(&current.lease);
    let Some(mut options) = surface::drawer_window_options(side, physical_keyboard, metrics, cx)
    else {
        return;
    };
    // Only a direct keyboard request may take focus. Never steal it back
    // after an Alt+Tab just because the monitor changed.
    options.focus = physical_keyboard
        && (next_kb == Some(true)
            || previous
                .update(cx, |_, window, _| window.is_window_active())
                .unwrap_or(false));
    let mut x11_window = None;
    match super::super::window::open_overlay_window(options, cx, |window, cx| {
        x11_window = surface::x11_window_id(window);
        if physical_keyboard {
            if next_kb == Some(true) {
                window.activate_window();
            }
            existing_view.read(cx).focus.clone().focus(window, cx);
        }
        existing_view
    }) {
        Ok((new_window, view)) => {
            let prev = global_state(cx).open.take();
            notify_gamescope_overlay(&game_id, x11_window, true, cx);
            install_open_drawer(
                new_window,
                view,
                lease,
                DrawerSurfaceMeta {
                    game_id,
                    side,
                    physical_keyboard,
                    x11_window,
                    metrics,
                },
                cx,
            );
            if let Some(prev) = prev {
                notify_gamescope_overlay(&prev.meta.game_id, prev.meta.x11_window, false, cx);
                if let Err(err) = prev
                    .window
                    .update(cx, |_, window, _| window.remove_window())
                {
                    tracing::debug!(?err, "previous overlay drawer surface already closed");
                }
            }
        }
        Err(err) => tracing::warn!("reconfiguring overlay drawer surface failed: {err:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_stationary_games_again_after_rearrangement_but_not_refresh_rate_changes() {
        let id = DisplayId::new(2);
        assert!(topology_changed(DisplayEvent::Added(id)));
        assert!(topology_changed(DisplayEvent::Removed(id)));
        assert!(topology_changed(DisplayEvent::Changed {
            id,
            changes: DisplayChanges::BOUNDS
        }));
        assert!(!topology_changed(DisplayEvent::Changed {
            id,
            changes: DisplayChanges::REFRESH_INTERVAL
        }));
    }
}

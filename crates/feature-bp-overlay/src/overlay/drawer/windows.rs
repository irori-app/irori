//! The GPUI popup is interactive, topmost and visible only while it has the
//! foreground. Losing activation closes it. XInput stays shared with the game.

use std::num::NonZeroIsize;
use std::time::Duration;

use gpui_kit::{AsyncApp, Bounds, DevicePixels, Task, WindowKind, WindowOptions, point, size};
use irori_services::Backend;
use irori_services::game_window::{DrawerFocus, DrawerTarget, ForegroundWindow, GameWindowSource};
use raw_window_handle::RawWindowHandle;

use super::super::window::{exclusive_fullscreen, needs_windows_fallback, passive_window_options};
use super::metrics::DisplayMetrics;
use super::*;

pub(super) struct Surface {
    pub(super) target: DrawerTarget,
    hwnd: NonZeroIsize,
    _watch: Task<()>,
}

fn current(handle: AnyWindowHandle, cx: &App) -> Option<&OpenDrawer> {
    cx.try_global::<DrawerGlobal>()?
        .open
        .as_ref()
        .filter(|o| o.window == handle)
}

pub(super) fn has_focus(open: &OpenDrawer, cx: &App) -> bool {
    open.native.as_ref().is_some_and(|s| {
        s.target.focus(&irori_ui::backend(cx), Some(s.hwnd)) == DrawerFocus::Drawer
    })
}

pub(super) fn close_hook(handle: AnyWindowHandle) -> CloseHook {
    Rc::new(move |cx| {
        if current(handle, cx).is_some() {
            close(cx);
        }
    })
}

pub(crate) fn close(cx: &mut App) {
    finish(true, cx);
}

pub(super) fn dismiss(cx: &mut App) {
    finish(false, cx);
}

fn finish(restore: bool, cx: &mut App) {
    let Some(open) = global_state(cx).open.take() else {
        return;
    };
    let handle = open.window;
    let surface = open.native;
    // A click or key can arrive inside this window's update. Do not borrow
    // the window again, or deliver synchronous WM_ACTIVATE, until it returns.
    cx.spawn(async move |cx| {
        if restore && let Some(s) = surface {
            let source = cx.update(|cx| {
                let live = handle
                    .update(cx, |_, window, _| hwnd(window))
                    .ok()
                    .flatten();
                (live == Some(s.hwnd)
                    && !is_open(cx)
                    && models(cx).statuses.read(cx).is_playing(s.target.game()))
                .then(|| irori_ui::backend(cx))
            });
            if let Some(source) = source {
                s.target.restore(s.hwnd, &source);
            }
        }
        cx.update(|cx| remove_window(handle, cx));
    })
    .detach();
}

pub(super) fn hwnd(window: &Window) -> Option<NonZeroIsize> {
    match raw_window_handle::HasWindowHandle::window_handle(window)
        .ok()?
        .as_raw()
    {
        RawWindowHandle::Win32(raw) => Some(raw.hwnd),
        _ => None,
    }
}

/// The supplied game is only a recency hint. Resolve the actual foreground
/// against all launch identities captured at the time of the shortcut.
pub(super) fn try_open(_game: GameId, cx: &mut App) -> bool {
    if global_state(cx).pending.take().is_some() {
        return true; // A second toggle cancels the outstanding lookup.
    }
    let source = irori_ui::backend(cx);
    if source.is_isolated() {
        return false;
    }
    let Some(window) = ForegroundWindow::capture() else {
        return true;
    };
    let launches = models(cx)
        .statuses
        .read(cx)
        .playing()
        .filter_map(|game| Some((game.clone(), source.window_session(game)?)))
        .collect();
    let worker = source.clone();
    let lookup = source.spawn_blocking(move || window.bind(launches, &worker));
    let task = cx.spawn(async move |cx| {
        let result = lookup.await;
        cx.update(|cx| {
            if let Some(task) = global_state(cx).pending.take() {
                task.detach();
            }
        });
        let target = match result {
            Ok(Some(target)) => target,
            Ok(None) => return, // Unrelated app or ambiguous process tree.
            Err(err) => {
                tracing::warn!(?err, "could not identify the foreground game");
                return;
            }
        };
        // A borderless window covering an entire monitor is still eligible.
        if needs_windows_fallback(
            || target.focus(&source, None) == DrawerFocus::Game,
            exclusive_fullscreen(),
            || open(&target, &source, cx),
        ) {
            cx.update(|cx| switch_to_shell(target, None, cx));
        }
    });
    global_state(cx).pending = Some(task);
    true
}

pub(super) fn promote(handle: AnyWindowHandle, dest: PendingBpDest, cx: &mut App) {
    let Some(open) = current(handle, cx) else {
        return;
    };
    let Some(surface) = open.native.as_ref() else {
        return;
    };
    let target = surface.target.clone();
    let foreground = has_focus(open, cx);
    dismiss(cx);
    if foreground {
        switch_to_shell(target, Some(dest), cx);
    }
}

/// Ask the shell once, while this request owns the foreground. Do not
/// reactivate every window after a delayed minimize or undo an Alt+Tab.
fn switch_to_shell(target: DrawerTarget, dest: Option<PendingBpDest>, cx: &mut App) {
    let Some(show) = super::super::state(cx).show_irori.clone() else {
        return;
    };
    irori_ui_bigpicture::overlay_state::set_pending_bp_dest(dest, cx);
    irori_ui_bigpicture::overlay_state::set_drawer_return(&target, cx);
    show(cx);
    super::super::navigate_big_picture(cx);
    let source = irori_ui::backend(cx);
    cx.spawn(async move |cx| {
        // GPUI schedules main window activation on its foreground executor.
        // Never minimize a game unless Windows actually gave us focus.
        let shell = cx.update(|cx| {
            let window = cx.active_window()?;
            window.update(cx, |_, w, _| hwnd(w)).ok().flatten()
        });
        if let Some(shell) = shell {
            let worker = source.clone();
            source.spawn(async move {
                if let Err(err) = worker.background_window(&target, shell).await {
                    tracing::warn!("could not background the foreground game: {err:#}");
                }
            });
        }
    })
    .detach();
}

fn metrics(target: &DrawerTarget, cx: &App) -> Option<DisplayMetrics> {
    let (rect, scale_factor) = target.monitor()?;
    let bounds = Bounds::<DevicePixels>::new(
        point(rect.x.into(), rect.y.into()),
        size(rect.width.into(), rect.height.into()),
    )
    .to_pixels(scale_factor);
    Some(DisplayMetrics {
        bounds,
        scale_factor,
        ..DisplayMetrics::initial(cx)
    })
}

fn open(target: &DrawerTarget, source: &Backend, cx: &AsyncApp) -> bool {
    let lease = Rc::new(RefCell::new(None));
    let created = cx.update(|cx| {
        let display = metrics(target, cx)?;
        let side = super::super::prefs(cx).side;
        let options = WindowOptions {
            show: false,
            ..passive_window_options(WindowKind::PopUp, display.drawer(side))
        };
        let mut raw = None;
        match super::super::window::open_overlay_window(options, cx, |window, cx| {
            raw = hwnd(window);
            let handle = window.window_handle();
            let view = live_view(target.game().clone(), &lease, window, cx);
            view.update(cx, |drawer, cx| {
                drawer.focus.focus(window, cx);
                drawer._subscriptions.push(cx.observe_window_activation(
                    window,
                    move |_, window, cx| {
                        if !window.is_window_active() && current(handle, cx).is_some() {
                            dismiss(cx);
                        }
                    },
                ));
            });
            window.on_window_should_close(cx, move |_, cx| {
                if current(handle, cx).is_some() {
                    close(cx);
                    false
                } else {
                    true
                }
            });
            view
        }) {
            Ok((handle, view)) => Some((handle, view, raw, display.native_drawer(side))),
            Err(err) => {
                tracing::info!("Windows drawer unavailable: {err:#}");
                None
            }
        }
    });
    let Some((handle, view, raw, bounds)) = created else {
        return false;
    };
    // No GPUI borrow here. Position first and request focus exactly once.
    let Some(hwnd) =
        raw.filter(|&h| target.place(h, bounds, source, true) && target.activate(h, source))
    else {
        cx.update(|cx| remove_window(handle, cx));
        return false;
    };
    cx.update(|cx| {
        let watch = cx.spawn(async move |cx| {
            loop {
                // Games can move to a different output without changing any
                // GPUI window or the display topology. Only watch while open.
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                if !refresh(handle, cx) {
                    return;
                }
            }
        });
        install_open_drawer(handle, view, lease, cx);
        if let Some(open) = global_state(cx).open.as_mut() {
            open.native = Some(Surface {
                target: target.clone(),
                hwnd,
                _watch: watch,
            });
        }
    });
    true
}

pub(super) fn side(_side: OverlaySide, cx: &mut App) {
    if let Some(handle) = global_state(cx).open.as_ref().map(|o| o.window) {
        cx.spawn(async move |cx| {
            refresh(handle, cx);
        })
        .detach();
    }
}

fn refresh(handle: AnyWindowHandle, cx: &AsyncApp) -> bool {
    let placement = cx.update(|cx| {
        let open = current(handle, cx)?;
        let surface = open.native.as_ref()?;
        let display = metrics(&surface.target, cx)?;
        let rect = display.native_drawer(super::super::prefs(cx).side);
        Some((
            surface.target.clone(),
            surface.hwnd,
            rect,
            irori_ui::backend(cx),
        ))
    });
    if let Some((target, hwnd, rect, source)) = placement
        && target.focus(&source, Some(hwnd)) == DrawerFocus::Drawer
    {
        // WM_DPICHANGED can alter the actual rectangle even when the desired
        // device bounds are unchanged by the new scale.
        if target.at_bounds(hwnd, rect) || target.place(hwnd, rect, &source, false) {
            return true;
        }
    }
    cx.update(|cx| {
        if current(handle, cx).is_some() {
            dismiss(cx);
        }
    });
    false
}

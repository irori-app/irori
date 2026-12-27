//! Window-level pointer activity observer for clearing controller-mode UI
//! (such as the desktop button-hint bar) whenever the user moves or clicks the
//! mouse.
//!
//! Built on the same zero-size capture-phase `canvas` pattern as
//! [`crate::middle_scroll::MiddleScroll`], so it sees pointer events even over
//! dialogs, sheets, and popovers without intercepting clicks.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{
    App, DispatchPhase, IntoElement, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels,
    Point, Styled as _, canvas, div,
};

/// Tracks the last seen pointer position so a duplicate `MouseMoveEvent` at the
/// same coordinate never spuriously clears controller hints.
#[derive(Clone, Default)]
pub struct PointerActivity {
    last_pos: Rc<Cell<Option<Point<Pixels>>>>,
}

impl PointerActivity {
    /// Zero-size element that invokes `on_activity` on real pointer motion or
    /// mouse button presses anywhere in the window.
    pub fn element(&self, on_activity: fn(&mut App)) -> impl IntoElement {
        let last = self.last_pos.clone();
        div().absolute().size_0().child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let moved_last = last.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture
                            && moved_last.replace(Some(e.position)) != Some(e.position)
                        {
                            on_activity(cx);
                        }
                    });
                    let down_last = last.clone();
                    window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            down_last.set(Some(e.position));
                            on_activity(cx);
                        }
                    });
                },
            )
            .size_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui_kit::{
        AppContext as _, Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
        PlatformInput, Render, TestAppContext, Window, div, point, px,
    };

    use super::*;

    static ACTIVITY_COUNT: AtomicUsize = AtomicUsize::new(0);

    fn bump(_: &mut App) {
        ACTIVITY_COUNT.fetch_add(1, Ordering::SeqCst);
    }

    struct Host {
        activity: PointerActivity,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.activity.element(bump))
        }
    }

    #[gpui_kit::test]
    fn mouse_move_and_down_notify_once_per_real_movement(cx: &mut TestAppContext) {
        ACTIVITY_COUNT.store(0, Ordering::SeqCst);
        let window = cx.add_window(|_, _| Host {
            activity: PointerActivity::default(),
        });
        cx.run_until_parked();

        // First move notifies.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(12.), px(24.)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
        })
        .unwrap();
        assert_eq!(ACTIVITY_COUNT.load(Ordering::SeqCst), 1);

        // Duplicate move at identical coordinates is ignored.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(12.), px(24.)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
        })
        .unwrap();
        assert_eq!(ACTIVITY_COUNT.load(Ordering::SeqCst), 1);

        // Clicking at the same coordinates always notifies.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: point(px(12.), px(24.)),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        })
        .unwrap();
        assert_eq!(ACTIVITY_COUNT.load(Ordering::SeqCst), 2);
    }
}

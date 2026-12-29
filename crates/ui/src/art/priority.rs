//! Let a just-restored command palette paint before starting cold image work.
//! Cached pixels and other windows, including the overlay, are unaffected.
use gpui_kit::{App, Global, Window, WindowId, WindowVisibility};
use std::rc::{Rc, Weak};

struct CommandFrame(WindowId, Weak<()>);
impl Global for CommandFrame {}

pub(super) fn wait_for_command(window: &Window, cx: &App) -> bool {
    cx.try_global::<CommandFrame>().is_some_and(|frame| {
        frame.0 == window.window_handle().window_id() && frame.1.strong_count() != 0
    })
}

pub fn prioritize_command(window: &Window, cx: &mut App) {
    let ticket = Rc::new(());
    cx.set_global(CommandFrame(
        window.window_handle().window_id(),
        Rc::downgrade(&ticket),
    ));
    // GPUI drains queued callbacks before drawing. Nest once to run after
    // the first presentation. Closing the window drops the ticket too.
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, cx| {
            let current = cx
                .try_global::<CommandFrame>()
                .is_some_and(|frame| frame.1.ptr_eq(&Rc::downgrade(&ticket)));
            if current {
                cx.remove_global::<CommandFrame>();
                if window.visibility() != WindowVisibility::Hidden {
                    window.refresh();
                }
            }
        });
    });
}

#[cfg(test)]
#[path = "priority_tests.rs"]
mod tests;

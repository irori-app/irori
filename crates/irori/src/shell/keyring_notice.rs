//! Notification action for retrying a locked system keyring unlock.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Sizable as _};
use irori_ui::i18n::t;

struct LoginsLockedNote;

/// The notice the backend raises when saved logins could not be opened because
/// the system keyring was locked or unavailable.
pub(super) fn is_logins_locked(n: &irori_core::Notice) -> bool {
    n.title_key == Some(irori_services::LOGINS_LOCKED_NOTICE)
}

/// Attach the persistent "Retry unlock" action to a locked-keyring notice.
pub(super) fn apply_logins_locked_action(note: Notification) -> Notification {
    let retrying = std::rc::Rc::new(std::cell::Cell::new(false));
    note.id::<LoginsLockedNote>()
        .autohide(false)
        .action(move |_, _, cx| {
            let is_retrying = retrying.get();
            let retrying = retrying.clone();
            Button::new("logins-locked-retry-unlock")
                .small()
                .primary()
                .label(t("shell.notice.retry_unlock"))
                .loading(is_retrying)
                .disabled(is_retrying)
                .on_click(cx.listener(move |_, _, window, cx| {
                    cx.stop_propagation();
                    if retrying.replace(true) {
                        return;
                    }
                    cx.notify();
                    let backend = irori_ui::backend(cx);
                    let task = irori_ui::state::run_infallible(cx, async move {
                        backend.retry_keyring_unlock().await
                    });
                    let retrying = retrying.clone();
                    cx.spawn_in(window, async move |note, cx| {
                        let unlocked = task.await.unwrap_or(false);
                        let _ = note.update_in(cx, |note, window, cx| {
                            retrying.set(false);
                            if unlocked {
                                note.dismiss(window, cx);
                            } else {
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }))
        })
}

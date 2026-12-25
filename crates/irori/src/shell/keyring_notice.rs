//! Notification action for retrying a locked system keyring unlock.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _};
use irori_secrets::UnreadableReason as Reason;
use irori_ui::{i18n::t, state::run_infallible, toast::Toast};
use std::{cell::Cell, rc::Rc};

struct LoginsLockedNote;
pub(super) fn is_logins_locked(n: &irori_core::Notice) -> bool {
    n.title_key == Some(irori_services::LOGINS_LOCKED_NOTICE)
}
pub(super) fn retry_failed_message(r: Option<Reason>) -> gpui_kit::SharedString {
    match r {
        Some(Reason::KeyMismatch) => t("shell.notice.retry_unlock_mismatch"),
        _ => t("shell.notice.retry_unlock_still_locked"),
    }
}
pub(super) fn apply_logins_locked_action(note: Toast) -> Toast {
    let busy = Rc::new(Cell::new(false));
    let note = note.id::<LoginsLockedNote>().autohide(false);
    note.action(move |_, _, cx| {
        let (loading, busy) = (busy.get(), busy.clone());
        let btn = Button::new("logins-locked-retry-unlock").small().primary();
        let btn = btn.label(t("shell.notice.retry_unlock"));
        btn.loading(loading)
            .disabled(loading)
            .on_click(cx.listener(move |_, _, w, cx| {
                cx.stop_propagation();
                if !busy.replace(true) {
                    cx.notify();
                    let (b, busy) = (irori_ui::backend(cx), busy.clone());
                    let task = run_infallible(cx, async move { b.retry_keyring_unlock().await });
                    cx.spawn_in(w, async move |note, cx| {
                        let ok = task.await.unwrap_or(false);
                        let _ = note.update_in(cx, |n, w, cx| {
                            busy.set(false);
                            if ok {
                                n.dismiss(w, cx);
                            } else {
                                cx.notify();
                                w.defer(cx, |w, cx| {
                                    let m =
                                        retry_failed_message(irori_secrets::unreadable_reason());
                                    let note = Toast::warning(m)
                                        .title(t("shell.notice.retry_unlock_failed"));
                                    note.id1::<LoginsLockedNote>("failed").push(w, cx);
                                });
                            }
                        });
                    })
                    .detach();
                }
            }))
    })
}

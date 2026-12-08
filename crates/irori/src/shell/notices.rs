//! Startup and backend notice helpers for [`super::AppShell`].

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, InteractiveElement as _, Window};
use irori_ui::i18n::t;

/// Names the notice of a countdown to sleeping or powering off, so it can be
/// taken away when the countdown ends.
pub(super) struct PowerCountdownNote;
struct LastCrashNote;

pub(super) type OpenCrashSheet = std::rc::Rc<dyn Fn(std::path::PathBuf, &mut Window, &mut App)>;

/// Build the startup crash-report toast. `Notification::on_click` already
/// dismisses the toast inside its entity update, so callers must not invoke
/// `window.remove_notification` there (re-entrant read of `Notification`), and
/// the action button must stop propagation so the sheet opens once.
pub(super) fn last_crash_notification(
    path: std::path::PathBuf,
    open_sheet: OpenCrashSheet,
) -> Notification {
    let click_path = path.clone();
    let click_open = open_sheet.clone();
    let action_path = path;
    Notification::warning(t("shell.notice.crashed_last_time_message"))
        .title(t("shell.notice.crashed_last_time"))
        .id::<LastCrashNote>()
        .autohide(false)
        .on_click(move |_, window, cx| {
            click_open(click_path.clone(), window, cx);
        })
        .action(move |_, _, cx| {
            let action_path = action_path.clone();
            let action_open = open_sheet.clone();
            Button::new("crash-review-report")
                .small()
                .primary()
                .label(t("shell.notice.crashed_review_action"))
                .debug_selector(|| "crash-review-report".into())
                .on_click(cx.listener(move |note, _, window, cx| {
                    cx.stop_propagation();
                    action_open(action_path.clone(), window, cx);
                    note.dismiss(window, cx);
                }))
        })
}

/// The notice the backend raises when a finished queue starts counting down
/// (not the ones saying the computer was left on).
pub(super) fn is_power_countdown(n: &irori_core::Notice) -> bool {
    n.title_key == Some(irori_services::DOWNLOADS_FINISHED_NOTICE)
        && matches!(
            n.message_key,
            Some("shell.notice.sleep_soon" | "shell.notice.power_off_soon")
        )
}

/// Whether `n` reports an in-place Wine/Proton component update that saved a
/// rollback build, so the toast can offer a direct shortcut to Wine Manager.
pub(super) fn has_wine_rollback_shortcut(n: &irori_core::Notice) -> bool {
    n.title_key == Some("shell.notice.component_updated")
        && n.args
            .iter()
            .any(|(k, v)| *k == irori_services::COMPONENT_ROLLBACK_ARG && !v.is_empty())
}

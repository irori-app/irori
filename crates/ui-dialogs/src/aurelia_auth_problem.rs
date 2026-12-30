//! Inline 1-click recovery notification when an Aurelia command fails with
//! `auth_required` (exit code 77).

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{App, SharedString, Window};
use irori_core::AureliaAuthRequired;

use irori_ui::i18n::t;
use irori_ui::toast::Toast;

/// Notification key so repeated failures replace the existing notice cleanly.
struct AureliaAuthNotice;

/// If `error` carries [`AureliaAuthRequired`], push a warning notification
/// titled `title` with a 1-click "Log in to Aurelia" button and return `true`.
pub fn resolve_with_title(
    title: impl Into<SharedString>,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if AureliaAuthRequired::of(error).is_none() {
        return false;
    }
    Toast::warning(t("ui.aurelia_auth.body"))
        .title(title.into())
        .id::<AureliaAuthNotice>()
        .autohide(false)
        .action(|_, _, cx| {
            Button::new("aurelia-auth-open-login")
                .primary()
                .small()
                .label(t("ui.aurelia_auth.login_button"))
                .on_click(cx.listener(|note, _, window, cx| {
                    cx.stop_propagation();
                    irori_ui::hooks::open_aurelia_login(window, cx);
                    note.dismiss(window, cx);
                }))
        })
        .push(window, cx);
    true
}

#[cfg(test)]
#[path = "aurelia_auth_problem_tests.rs"]
mod tests;

//! Inline 1-click recovery notification when an Aurelia command fails with
//! `auth_required` (exit code 77).

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{App, SharedString, Window};
use irori_core::AureliaAuthRequired;

use crate::i18n::t;
use crate::toast::Toast;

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
                    crate::hooks::open_aurelia_login(window, cx);
                    note.dismiss(window, cx);
                }))
        })
        .push(window, cx);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, Context, IntoElement, Render, WindowOptions, div};

    struct BlankView;

    impl Render for BlankView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn resolves_aurelia_auth_required_with_login_action(cx: &mut gpui_kit::TestAppContext) {
        let (handle, _view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::i18n::register(crate::i18n::CATALOGS);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| BlankView))
                .expect("window")
        });

        let auth_err: anyhow::Error =
            AureliaAuthRequired::new("Aurelia: not logged in", None).into();
        let handled = cx
            .update_window(handle, |_, window, cx| {
                resolve_with_title("Couldn't sync saves", &auth_err, window, cx)
            })
            .expect("window");
        assert!(handled);

        let wrapped = anyhow::Error::from(AureliaAuthRequired::new("not logged in", None))
            .context("Workshop failed");
        let handled_wrapped = cx
            .update_window(handle, |_, window, cx| {
                resolve_with_title("Workshop failed", &wrapped, window, cx)
            })
            .expect("window");
        assert!(handled_wrapped);

        let unrelated = anyhow::anyhow!("network timeout");
        let ignored = cx
            .update_window(handle, |_, window, cx| {
                resolve_with_title("Workshop failed", &unrelated, window, cx)
            })
            .expect("window");
        assert!(!ignored);
    }
}

//! Inline 1-click recovery notification when switching Steam accounts fails
//! because the target account does not have "Remember my password" enabled in
//! the Steam client.
//!
//! Reached from every game launch via [`crate::save_conflict::resolve_launch_error`]
//! and from Steam client actions (`Install`, `Uninstall`, `Verify`, `Show`).

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{App, SharedString, Window};
use irori_core::SteamAutoLoginRequired;

use crate::i18n::{t, t_args};

/// Notification key so repeated clicks replace the existing notice cleanly.
struct SteamAutoLoginNotice;

/// If `error` carries [`SteamAutoLoginRequired`], push an error notification
/// titled `title` with an inline 1-click "Open Steam" button and return `true`.
pub fn resolve_with_title(
    title: impl Into<SharedString>,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(required) = SteamAutoLoginRequired::of(error) else {
        return false;
    };
    let body = match required.account_name.as_deref().filter(|s| !s.is_empty()) {
        Some(name) => t_args("ui.steam_switch.remember_body_named", &[("name", name)]),
        None => t("ui.steam_switch.remember_body"),
    };
    let note = Notification::error(body)
        .title(title.into())
        .id::<SteamAutoLoginNotice>()
        .autohide(false)
        .action(|_, _, cx| {
            Button::new("steam-auto-login-open-steam")
                .primary()
                .small()
                .label(t("ui.steam_switch.open_steam"))
                .on_click(cx.listener(|note, _, window, cx| {
                    cx.stop_propagation();
                    cx.open_url("steam://open/main");
                    note.dismiss(window, cx);
                }))
        });
    window.push_notification(note, cx);
    true
}

/// Handle [`SteamAutoLoginRequired`] during a game launch.
pub(crate) fn resolve(error: &anyhow::Error, window: &mut Window, cx: &mut App) -> bool {
    resolve_with_title(t("ui.steam_switch.title"), error, window, cx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, Context, IntoElement, Render, WindowOptions, div};
    use irori_core::{GameId, Runner};
    use irori_services::LaunchParams;

    struct BlankView;

    impl Render for BlankView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn resolves_steam_auto_login_required_via_launch_and_client_action(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (handle, _view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::i18n::register(crate::i18n::CATALOGS);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| BlankView))
                .expect("window")
        });
        let id = GameId::new(Runner::Steam, "620");

        let named_err: anyhow::Error = SteamAutoLoginRequired::new(Some("Charlie".into())).into();
        let handled = cx
            .update_window(handle, |_, window, cx| {
                crate::save_conflict::resolve_launch_error(
                    &id,
                    LaunchParams::default(),
                    &named_err,
                    window,
                    cx,
                )
            })
            .expect("window");
        assert!(handled);

        let wrapped_err =
            anyhow::Error::from(SteamAutoLoginRequired::new(None)).context("Couldn't open Steam");
        let handled_client = cx
            .update_window(handle, |_, window, cx| {
                resolve_with_title("Couldn't open Steam", &wrapped_err, window, cx)
            })
            .expect("window");
        assert!(handled_client);

        let unrelated = anyhow::anyhow!("some other error");
        let handled_unrelated = cx
            .update_window(handle, |_, window, cx| {
                resolve_with_title("Couldn't open Steam", &unrelated, window, cx)
            })
            .expect("window");
        assert!(!handled_unrelated);
    }
}

//! Inline 1-click recovery notification when switching Steam accounts fails
//! because the target account does not have "Remember my password" enabled in
//! the Steam client.
//!
//! Reached from every game launch via [`crate::save_conflict::resolve_launch_error`]
//! and from Steam client actions (`Install`, `Uninstall`, `Verify`, `Show`).

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{App, SharedString, Window};
use irori_core::SteamAutoLoginRequired;

use crate::i18n::{t, t_args};
use crate::toast::Toast;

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
    Toast::error(body)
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
                    crate::deals_steam_hooks::open_steam_url("steam://open/main", cx);
                    note.dismiss(window, cx);
                }))
        })
        .push(window, cx);
    true
}

/// Handle [`SteamAutoLoginRequired`] during a game launch.
pub(crate) fn resolve(error: &anyhow::Error, window: &mut Window, cx: &mut App) -> bool {
    resolve_with_title(t("ui.steam_switch.title"), error, window, cx)
}

#[cfg(test)]
mod tests;

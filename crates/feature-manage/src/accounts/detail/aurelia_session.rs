//! Aurelia CLI session status, badge state, logout action, and session row UI
//! helpers for the `Stores > Steam` Aurelia card.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_steam::aurelia::{AureliaClient, AureliaSessionState};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use crate::common::{notify_error, notify_success, plain_tooltip};

use super::aurelia::{AureliaOps, aurelia_ops};
use super::aurelia_login::open_aurelia_login_dialog;

/// Visual status badge for the Aurelia card header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AureliaBadgeState {
    Optional,
    Checking,
    LoginNeeded,
    Offline,
    Active,
}

/// Pure badge state derivation from enablement, binary presence, and session.
pub(crate) fn badge_state(
    enabled: bool,
    has_binary: bool,
    checking_session: bool,
    session: &AureliaSessionState,
) -> AureliaBadgeState {
    if !enabled || !has_binary {
        return AureliaBadgeState::Optional;
    }
    if checking_session && !session.is_logged_in() {
        return AureliaBadgeState::Checking;
    }
    match session {
        AureliaSessionState::LoggedIn { .. } => AureliaBadgeState::Active,
        AureliaSessionState::LoggedOut => AureliaBadgeState::LoginNeeded,
        AureliaSessionState::Offline => AureliaBadgeState::Offline,
        AureliaSessionState::Unknown => AureliaBadgeState::Checking,
    }
}

/// Probe for an existing `aurelia` binary off the UI thread (managed tools
/// folder, custom path, or `PATH`), sync `SteamStore`, and check Aurelia's
/// Steam session when enabled.
pub(crate) fn refresh_discovery(cx: &mut App) {
    let ops = aurelia_ops(cx);
    let app = models(cx).settings.read(cx).app.clone();
    let steam = crate::steam_library::steam_store(cx);
    let enabled = app.steam_use_aurelia;
    if enabled {
        ops.update(cx, |state, cx| {
            state.checking_session = true;
            cx.notify();
        });
    }
    let task = irori_ui::state::run_infallible(cx, async move {
        let found = if let Some(ref store) = steam {
            store.refresh_aurelia_binary().await
        } else if app.steam_use_aurelia || app.aurelia_path.is_some() {
            irori_steam::aurelia::download::locate(app.aurelia_path.as_deref()).await
        } else {
            None
        };
        let session = if enabled && found.is_some() {
            if let Some(ref store) = steam {
                store.refresh_aurelia_session().await
            } else {
                AureliaSessionState::Unknown
            }
        } else {
            AureliaSessionState::Unknown
        };
        (found, session)
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            ops.update(cx, |state, cx| {
                if let Some((found, session)) = result {
                    state.located = found;
                    state.session = session;
                }
                state.checked = true;
                state.checking_session = false;
                cx.notify();
            });
        });
    })
    .detach();
}

/// Enable `iroriSteamUseAurelia` for an already-located binary and immediately
/// check Aurelia's Steam session status off the UI thread.
pub(super) fn enable_existing_and_check_session(cx: &mut App) {
    let ops = aurelia_ops(cx);
    ops.update(cx, |s, cx| {
        s.checking_session = true;
        cx.notify();
    });
    let b = backend(cx);
    let steam = crate::steam_library::steam_store(cx);
    let task = irori_ui::state::run_infallible(cx, async move {
        b.settings.update_app(|s| s.steam_use_aurelia = true);
        if let Some(ref store) = steam {
            let found = store.refresh_aurelia_binary().await;
            let session = if found.is_some() {
                store.refresh_aurelia_session().await
            } else {
                AureliaSessionState::Unknown
            };
            (found, session)
        } else {
            (None, AureliaSessionState::Unknown)
        }
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            ops.update(cx, |s, cx| {
                if let Some((found, session)) = result {
                    if found.is_some() {
                        s.located = found;
                    }
                    s.session = session;
                }
                s.checked = true;
                s.checking_session = false;
                cx.notify();
            });
        });
    })
    .detach();
}

/// Mirror `SteamStore::aurelia_session()` into `AureliaOps` when it changed.
pub(crate) fn sync_session_from_store(ops: &Entity<AureliaOps>, cx: &mut App) {
    if let Some(steam) = crate::steam_library::steam_store(cx) {
        let store_session = steam.aurelia_session();
        if ops.read(cx).session != store_session {
            ops.update(cx, |s, cx| {
                s.session = store_session;
                cx.notify();
            });
        }
    }
}

/// Re-run `aurelia --json login --health` off the UI thread and sync `AureliaOps`.
pub(crate) fn refresh_session(cx: &mut App) {
    let ops = aurelia_ops(cx);
    if ops.read(cx).checking_session {
        return;
    }
    let Some(steam) = crate::steam_library::steam_store(cx) else {
        return;
    };
    ops.update(cx, |s, cx| {
        s.checking_session = true;
        cx.notify();
    });
    let task =
        irori_ui::state::run_infallible(cx, async move { steam.refresh_aurelia_session().await });
    cx.spawn(async move |cx| {
        let session = task.await;
        cx.update(|cx| {
            ops.update(cx, |s, cx| {
                if let Some(session) = session {
                    s.session = session;
                }
                s.checking_session = false;
                cx.notify();
            });
        });
    })
    .detach();
}

/// Run `aurelia --json logout` off the UI thread and mark the session logged out.
pub(crate) fn logout_aurelia(window: &mut Window, cx: &mut App) {
    let ops = aurelia_ops(cx);
    if ops.read(cx).logging_out {
        return;
    }
    let steam = crate::steam_library::steam_store(cx);
    let client = steam.as_ref().and_then(|s| s.aurelia_client()).or_else(|| {
        ops.read(cx)
            .located
            .as_ref()
            .map(AureliaClient::from_located)
    });
    let Some(client) = client else {
        return;
    };
    ops.update(cx, |s, cx| {
        s.logging_out = true;
        cx.notify();
    });
    let task = irori_ui::run(cx, async move {
        client.logout().await?;
        if let Some(store) = steam {
            store.mark_aurelia_logged_out();
        }
        Ok(())
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| {
                ops.update(cx, |s, cx| {
                    s.logging_out = false;
                    if result.is_ok() {
                        s.session = AureliaSessionState::LoggedOut;
                    }
                    cx.notify();
                });
                match result {
                    Ok(()) => {
                        notify_success(t("manage.steam.aurelia.logged_out_notice"), window, cx)
                    }
                    Err(e) => notify_error(t("manage.steam.aurelia.logout_failed"), &e, window, cx),
                }
            });
        })
        .detach();
}

/// Render the header pill badge for `badge`.
pub(super) fn render_status_badge(badge: AureliaBadgeState, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let bg = theme.background;
    let secondary = theme.secondary;
    let warning = theme.warning;
    let success = theme.success;
    let border = hairline_color(cx);
    let success_fg = legible(success, &[bg, secondary], TEXT_CONTRAST, cx);
    let warning_fg = legible(warning, &[bg, secondary], TEXT_CONTRAST, cx);

    match badge {
        AureliaBadgeState::Active => h_flex()
            .items_center()
            .gap_1()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(success.opacity(0.16))
            .border_1()
            .border_color(success.opacity(0.45))
            .text_xs()
            .font_semibold()
            .text_color(success_fg)
            .child(t("manage.steam.aurelia.active")),
        AureliaBadgeState::LoginNeeded => h_flex()
            .items_center()
            .gap_1()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(warning.opacity(0.16))
            .border_1()
            .border_color(warning.opacity(0.45))
            .text_xs()
            .font_semibold()
            .text_color(warning_fg)
            .child(t("manage.steam.aurelia.login_needed")),
        AureliaBadgeState::Checking => h_flex()
            .items_center()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(secondary.opacity(0.55))
            .border_1()
            .border_color(border)
            .text_xs()
            .font_medium()
            .text_color(muted)
            .child(t("manage.steam.aurelia.checking_session")),
        AureliaBadgeState::Offline => h_flex()
            .items_center()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(secondary.opacity(0.55))
            .border_1()
            .border_color(border)
            .text_xs()
            .font_medium()
            .text_color(muted)
            .child(t("manage.steam.aurelia.offline")),
        AureliaBadgeState::Optional => h_flex()
            .items_center()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(secondary.opacity(0.55))
            .border_1()
            .border_color(border)
            .text_xs()
            .font_medium()
            .text_color(muted)
            .child(t("manage.steam.aurelia.optional")),
    }
    .into_any_element()
}

/// Render the session status and login/logout action row inside the Aurelia card.
pub(super) fn render_session_row(
    session: &AureliaSessionState,
    online: bool,
    checking_session: bool,
    logging_out: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let fg = theme.foreground;
    let radius = theme.radius;
    let bg = theme.background;
    let secondary = theme.secondary;
    let warning_bg = theme.warning.opacity(0.09);
    let warning_border = theme.warning.opacity(0.30);
    let success_fg = legible(theme.success, &[bg, secondary], TEXT_CONTRAST, cx);

    match session {
        AureliaSessionState::LoggedIn { account, .. } => {
            let label = match account.as_deref().filter(|a| !a.is_empty()) {
                Some(name) => t_args("manage.steam.aurelia.signed_in_as", &[("account", name)]),
                None => t("manage.steam.aurelia.signed_in"),
            };
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(rems(12.))
                        .items_center()
                        .gap_1p5()
                        .child(Icon::new(IconName::Check).xsmall().text_color(success_fg))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(fg)
                                .truncate()
                                .child(label),
                        ),
                )
                .child(
                    Button::new("steam-aurelia-logout")
                        .small()
                        .ghost()
                        .rounded_full()
                        .label(t("manage.steam.aurelia.logout_button"))
                        .loading(logging_out)
                        .disabled(logging_out || checking_session)
                        .on_click(|_, window, cx| logout_aurelia(window, cx)),
                )
                .into_any_element()
        }
        AureliaSessionState::LoggedOut => h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2p5()
            .p_2p5()
            .rounded(radius)
            .bg(warning_bg)
            .border_1()
            .border_color(warning_border)
            .child(
                div()
                    .flex_1()
                    .min_w(rems(12.))
                    .text_xs()
                    .text_color(fg)
                    .child(t("manage.steam.aurelia.login_hint")),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        Button::new("steam-aurelia-login")
                            .small()
                            .primary()
                            .rounded_full()
                            .icon(IconName::LogIn)
                            .label(t("manage.steam.aurelia.login_button"))
                            .disabled(!online || checking_session)
                            .on_click(|_, window, cx| open_aurelia_login_dialog(window, cx)),
                    )
                    .child(
                        div()
                            .id("steam-aurelia-recheck-tip")
                            .tooltip(|window, cx| {
                                plain_tooltip(t("manage.steam.aurelia.check_again"), window, cx)
                            })
                            .child(
                                Button::new("steam-aurelia-recheck")
                                    .small()
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::RefreshCw)
                                    .loading(checking_session)
                                    .disabled(checking_session || !online)
                                    .on_click(|_, _, cx| refresh_session(cx)),
                            ),
                    ),
            )
            .into_any_element(),
        AureliaSessionState::Offline => h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w(rems(12.))
                    .text_xs()
                    .text_color(muted)
                    .child(t("manage.steam.aurelia.offline_hint")),
            )
            .child(
                Button::new("steam-aurelia-recheck-offline")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.steam.aurelia.check_again"))
                    .loading(checking_session)
                    .disabled(checking_session || !online)
                    .on_click(|_, _, cx| refresh_session(cx)),
            )
            .into_any_element(),
        AureliaSessionState::Unknown => h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("manage.steam.aurelia.checking_session")),
            )
            .into_any_element(),
    }
}

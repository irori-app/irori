//! Aurelia CLI session status, badge state, logout action, and session row UI
//! helpers for the `Stores > Steam` Aurelia card.

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div, rems,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::AureliaSessionState;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::common::{info_tip, notify_error, notify_success};

use super::super::widgets::tip_wrap;
use super::aurelia::{AureliaOps, aurelia_ops, set_aurelia_launch};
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
        let flatpak_sandboxed = cfg!(target_os = "linux")
            && irori_core_io::host::is_flatpak()
            && !irori_core_io::host::can_spawn_host().await;
        let found = if let Some(ref store) = steam {
            store.refresh_aurelia_binary().await
        } else if app.steam_use_aurelia || app.aurelia_path.is_some() {
            irori_runtime::aurelia::locate(app.aurelia_path.as_deref()).await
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
        (found, session, flatpak_sandboxed)
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            ops.update(cx, |state, cx| {
                if let Some((found, session, flatpak_sandboxed)) = result {
                    state.located = found;
                    state.session = session;
                    state.flatpak_sandboxed = flatpak_sandboxed;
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
    let Some(steam) = crate::steam_library::steam_store(cx) else {
        return;
    };
    let fallback = ops.read(cx).located.clone();
    if !steam.has_aurelia_client() && fallback.is_none() {
        return;
    }
    ops.update(cx, |s, cx| {
        s.logging_out = true;
        cx.notify();
    });
    let task = irori_ui::run(cx, async move { steam.aurelia_logout(fallback).await });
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
pub(super) fn render_status_badge(badge: AureliaBadgeState, _cx: &App) -> AnyElement {
    match badge {
        AureliaBadgeState::Active => {
            Pill::tonal(t("manage.steam.aurelia.active"), PillTone::Success)
        }
        AureliaBadgeState::LoginNeeded => {
            Pill::tonal(t("manage.steam.aurelia.login_needed"), PillTone::Warning)
        }
        AureliaBadgeState::Checking => Pill::neutral(t("manage.steam.aurelia.checking_session")),
        AureliaBadgeState::Offline => Pill::neutral(t("manage.steam.aurelia.offline")),
        AureliaBadgeState::Optional => Pill::neutral(t("manage.steam.aurelia.optional")),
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
    let c = UiColors::of(cx);
    let radius = cx.theme().radius;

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
                        .child(Icon::new(IconName::Check).xsmall().text_color(c.success_fg))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(c.fg)
                                .truncate()
                                .child(label),
                        ),
                )
                .child(CapsuleBtn {
                    loading: logging_out,
                    disabled: logging_out || checking_session,
                    on_click: Some(Box::new(|_, window, cx| logout_aurelia(window, cx))),
                    ..CapsuleBtn::ghost(
                        "steam-aurelia-logout",
                        t("manage.steam.aurelia.logout_button"),
                    )
                })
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
            .bg(c.warning.opacity(0.09))
            .border_1()
            .border_color(c.warning.opacity(0.30))
            .child(
                div()
                    .flex_1()
                    .min_w(rems(12.))
                    .text_xs()
                    .text_color(c.fg)
                    .child(t("manage.steam.aurelia.login_hint")),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(CapsuleBtn {
                        icon: Some(IconName::LogIn),
                        disabled: !online || checking_session,
                        on_click: Some(Box::new(|_, window, cx| {
                            open_aurelia_login_dialog(window, cx)
                        })),
                        ..CapsuleBtn::primary(
                            "steam-aurelia-login",
                            t("manage.steam.aurelia.login_button"),
                        )
                    })
                    .child(tip_wrap(
                        "steam-aurelia-recheck-tip".into(),
                        t("manage.steam.aurelia.check_again"),
                        CapsuleBtn {
                            icon: Some(IconName::RefreshCw),
                            loading: checking_session,
                            disabled: checking_session || !online,
                            on_click: Some(Box::new(|_, _, cx| refresh_session(cx))),
                            ..CapsuleBtn::new(
                                "steam-aurelia-recheck".into(),
                                CapsuleBtnVariant::Outline,
                            )
                        }
                        .into_any_element(),
                    )),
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
                    .text_color(c.muted)
                    .child(t("manage.steam.aurelia.offline_hint")),
            )
            .child(CapsuleBtn {
                icon: Some(IconName::RefreshCw),
                loading: checking_session,
                disabled: checking_session || !online,
                on_click: Some(Box::new(|_, _, cx| refresh_session(cx))),
                ..CapsuleBtn::outline(
                    "steam-aurelia-recheck-offline",
                    t("manage.steam.aurelia.check_again"),
                )
            })
            .into_any_element(),
        AureliaSessionState::Unknown => h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("manage.steam.aurelia.checking_session")),
            )
            .into_any_element(),
    }
}

/// Launch toggle row inside the Aurelia control panel.
pub(super) fn render_launch_row(launch_enabled: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            h_flex()
                .flex_1()
                .min_w(rems(14.))
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(c.fg)
                        .child(t("manage.steam.aurelia.launch_title")),
                )
                .child(info_tip(
                    "steam-aurelia-launch-tip",
                    t("manage.steam.aurelia.launch_hint"),
                    cx,
                )),
        )
        .child(
            Switch::new("steam-aurelia-launch-switch")
                .checked(launch_enabled)
                .on_click(|checked, _, cx| set_aurelia_launch(*checked, cx)),
        )
        .into_any_element()
}

/// Inline notice shown under the Aurelia launch switch inside a sandboxed Linux
/// Flatpak without `org.freedesktop.Flatpak` host-spawn access.
pub(super) fn render_flatpak_launch_notice(cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .items_start()
        .gap_2()
        .p_2p5()
        .rounded(cx.theme().radius)
        .bg(c.warning.opacity(0.09))
        .border_1()
        .border_color(c.warning.opacity(0.30))
        .child(
            Icon::new(IconName::TriangleAlert)
                .xsmall()
                .text_color(c.warning)
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(c.fg)
                .child(t("manage.steam.aurelia.flatpak_launch_note")),
        )
        .into_any_element()
}

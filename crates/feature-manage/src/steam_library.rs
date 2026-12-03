//! Reading the Steam library from the Steam client, without a Steam sign-in
//! in Irori (`irori_steam::SteamStore::read_client_library`): the question
//! that turns it on, the restart of Steam it may need, and the part of
//! Steam's account card that shows and changes it, and what the card says
//! about the games hidden in Steam.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_steam::{
    ClientLibraryError, ClientLibraryMode, ClientLibraryState, SteamHiddenGames, SteamStore,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

use crate::common::{info_tip, notify_error, notify_success};

struct SteamHandle(Arc<SteamStore>);
impl Global for SteamHandle {}

/// Whether a read of the Steam client runs; views observe it.
#[derive(Default)]
pub(crate) struct SteamLibraryOps {
    pub reading: bool,
}

struct OpsHandle(Entity<SteamLibraryOps>);
impl Global for OpsHandle {}

/// Give the management screens the Steam store (the backend exposes
/// stores only as `dyn Store`), for reading the library from the Steam
/// client.
pub fn install_steam_library_store(store: Arc<SteamStore>, cx: &mut App) {
    cx.set_global(SteamHandle(store));
}

pub(crate) fn steam_store(cx: &App) -> Option<Arc<SteamStore>> {
    cx.try_global::<SteamHandle>().map(|h| h.0.clone())
}

pub(crate) fn steam_library_ops(cx: &mut App) -> Entity<SteamLibraryOps> {
    if let Some(h) = cx.try_global::<OpsHandle>() {
        return h.0.clone();
    }
    let e = cx.new(|_| SteamLibraryOps::default());
    cx.set_global(OpsHandle(e.clone()));
    e
}

/// Where reading the Steam client stands; `None` without the Steam store.
pub fn steam_client_library_state(cx: &App) -> Option<ClientLibraryState> {
    steam_store(cx).map(|s| s.client_library_state())
}

/// What Irori knows about the games hidden in Steam; `None` without the
/// Steam store.
pub fn steam_hidden_games(cx: &App) -> Option<SteamHiddenGames> {
    steam_store(cx).map(|s| s.hidden_games())
}

/// What the Steam card says about the games hidden in Steam: how many stay
/// hidden here, or why Irori can't see them. `None` when there is nothing
/// to say (no Steam here, or nothing hidden), and no count while hidden
/// games are `locked` behind their PIN.
pub(crate) fn hidden_games_text(state: &SteamHiddenGames, locked: bool) -> Option<SharedString> {
    if !state.steam_found {
        return None;
    }
    Some(match (state.known, state.signed_in, state.count) {
        (false, true, _) => t("manage.steam_hidden.unknown_account"),
        (false, false, _) => t("manage.steam_hidden.unknown_local"),
        (true, _, 0) => return None,
        (true, _, _) if locked => return None,
        (true, _, 1) => t("manage.steam_hidden.count_one"),
        (true, _, n) => t_args(
            "manage.steam_hidden.count_other",
            &[("count", &n.to_string())],
        ),
    })
}

/// Compact badge text for the Steam header summarizing games hidden in Steam;
/// full explanation stays in [`hidden_games_text`] for its tooltip.
pub(crate) fn hidden_games_chip(state: &SteamHiddenGames, locked: bool) -> Option<SharedString> {
    if !state.steam_found {
        return None;
    }
    Some(match (state.known, state.count) {
        (false, _) => t("manage.steam_hidden.chip_unknown"),
        (true, 0) => return None,
        (true, _) if locked => return None,
        (true, 1) => t("manage.steam_hidden.chip_one"),
        (true, n) => t_args(
            "manage.steam_hidden.chip_other",
            &[("count", &n.to_string())],
        ),
    })
}

/// Whether the library should suggest reading the Steam client.
pub fn suggest_steam_client_library(cx: &App) -> bool {
    steam_client_library_state(cx).is_some_and(|s| s.suggest())
}

/// Put the library's suggestion away for good.
pub fn dismiss_steam_client_library_hint(cx: &mut App) {
    let Some(steam) = steam_store(cx) else {
        return;
    };
    let task = irori_ui::run(cx, async move { steam.dismiss_client_library_hint().await });
    cx.spawn(async move |_| {
        if let Err(e) = task.await {
            tracing::warn!("putting the Steam library suggestion away: {e:#}");
        }
    })
    .detach();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SteamDialogChoice {
    Once,
    Keep,
    InstalledOnly,
}

#[derive(Clone, Copy)]
enum BadgeTone {
    Primary,
    Success,
    Muted,
}

struct SteamLibraryDialog {
    steam_local_off: bool,
    selected: SteamDialogChoice,
}

impl SteamLibraryDialog {
    fn select(&mut self, choice: SteamDialogChoice, cx: &mut Context<Self>) {
        if self.selected != choice {
            self.selected = choice;
            cx.notify();
        }
    }

    fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.selected;
        window.close_dialog(cx);
        match choice {
            SteamDialogChoice::Once => start(ClientLibraryMode::Once, false, window, cx),
            SteamDialogChoice::Keep => start(ClientLibraryMode::Keep, false, window, cx),
            SteamDialogChoice::InstalledOnly => {
                crate::accounts::connect_steam_one_click(window, cx)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_option_card(
        &self,
        choice: SteamDialogChoice,
        selector: &'static str,
        icon: IconName,
        title: SharedString,
        badge: SharedString,
        badge_tone: BadgeTone,
        description: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (primary, primary_fg, success, border, muted, bg, secondary, radius) = (
            theme.primary,
            theme.primary_foreground,
            theme.success,
            theme.border,
            theme.muted_foreground,
            theme.background,
            theme.secondary,
            theme.radius,
        );
        let active = self.selected == choice;
        let (badge_bg, badge_fg, badge_border) = match badge_tone {
            BadgeTone::Primary => (primary.opacity(0.15), primary, None),
            BadgeTone::Success => (success.opacity(0.15), success, None),
            BadgeTone::Muted => (secondary, muted, Some(border)),
        };
        h_flex()
            .id(selector)
            .debug_selector(move || selector.into())
            .keyboard_focusable(cx)
            .cursor_pointer()
            .w_full()
            .items_start()
            .gap_3()
            .p_3p5()
            .rounded(radius)
            .border_1()
            .border_color(if active { primary } else { border })
            .bg(if active { secondary } else { bg })
            .on_click(cx.listener(move |this, _, _, cx| this.select(choice, cx)))
            .child(
                div()
                    .mt_0p5()
                    .p_2()
                    .rounded(radius)
                    .bg(if active {
                        primary.opacity(0.15)
                    } else {
                        secondary
                    })
                    .flex_shrink_0()
                    .child(Icon::new(icon).small().text_color(if active {
                        primary
                    } else {
                        muted
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(div().text_sm().font_semibold().child(title))
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(badge_bg)
                                    .when_some(badge_border, |el, b| el.border_1().border_color(b))
                                    .text_xs()
                                    .font_medium()
                                    .text_color(badge_fg)
                                    .child(badge),
                            ),
                    )
                    .child(div().text_xs().text_color(muted).child(description)),
            )
            .child(
                div()
                    .mt_1()
                    .w_4()
                    .h_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(if active { primary } else { border })
                    .flex_shrink_0()
                    .when(active, |el| {
                        el.bg(primary)
                            .child(Icon::new(IconName::Check).xsmall().text_color(primary_fg))
                    }),
            )
            .into_any_element()
    }
}

impl Render for SteamLibraryDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, warning, radius) = (
            theme.muted_foreground,
            theme.border,
            theme.warning,
            theme.radius,
        );
        let subtitle = if self.steam_local_off {
            t("manage.steam_library.dialog.subtitle_connect")
        } else {
            t("manage.steam_library.dialog.subtitle_read")
        };
        let once_card = self.render_option_card(
            SteamDialogChoice::Once,
            "steam-library-opt-once",
            IconName::LibraryBig,
            t("manage.steam_library.dialog.once"),
            t("manage.steam_library.dialog.badge_recommended"),
            BadgeTone::Primary,
            t("manage.steam_library.dialog.once_help"),
            cx,
        );
        let keep_card = self.render_option_card(
            SteamDialogChoice::Keep,
            "steam-library-opt-keep",
            IconName::RefreshCw,
            t("manage.steam_library.dialog.keep"),
            t("manage.steam_library.dialog.badge_auto"),
            BadgeTone::Muted,
            t("manage.steam_library.dialog.keep_help"),
            cx,
        );
        let installed_card = self.steam_local_off.then(|| {
            self.render_option_card(
                SteamDialogChoice::InstalledOnly,
                "steam-library-dialog-installed-only",
                IconName::HardDrive,
                t("manage.steam_library.dialog.installed_only"),
                t("manage.steam_library.dialog.badge_offline"),
                BadgeTone::Success,
                t("manage.steam_library.dialog.installed_only_help"),
                cx,
            )
        });

        let warning_text: Option<SharedString> = match self.selected {
            SteamDialogChoice::Once => Some(t("manage.steam_library.dialog.warning_once")),
            SteamDialogChoice::Keep => Some(t("manage.steam_library.dialog.warning_keep")),
            SteamDialogChoice::InstalledOnly => None,
        };
        let cta_label = match self.selected {
            SteamDialogChoice::Once => t("manage.steam_library.dialog.cta_once"),
            SteamDialogChoice::Keep => t("manage.steam_library.dialog.cta_keep"),
            SteamDialogChoice::InstalledOnly => t("manage.steam_library.dialog.cta_installed"),
        };

        v_flex()
            .gap_4()
            .child(div().text_xs().text_color(muted).child(subtitle))
            .child(
                v_flex()
                    .gap_2p5()
                    .child(once_card)
                    .child(keep_card)
                    .children(installed_card),
            )
            .when_some(warning_text, |col, text| {
                col.child(
                    h_flex()
                        .debug_selector(|| "steam-library-dialog-warning".into())
                        .items_start()
                        .gap_2p5()
                        .p_3()
                        .rounded(radius)
                        .border_1()
                        .border_color(warning.opacity(0.35))
                        .bg(warning.opacity(0.1))
                        .child(
                            div().mt_0p5().flex_shrink_0().child(
                                Icon::new(IconName::TriangleAlert)
                                    .small()
                                    .text_color(warning),
                            ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(warning)
                                        .child(t("manage.steam_library.dialog.warning_title")),
                                )
                                .child(div().text_xs().text_color(muted).child(text)),
                        ),
                )
            })
            .child(
                h_flex()
                    .debug_selector(|| "steam-library-dialog-footer".into())
                    .w_full()
                    .justify_end()
                    .gap_2p5()
                    .pt_3()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        Button::new("steam-library-cancel")
                            .debug_selector(|| "steam-library-dialog-cancel".into())
                            .label(t("manage.steam_library.dialog.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("steam-library-confirm")
                            .debug_selector(|| "steam-library-dialog-confirm".into())
                            .primary()
                            .label(cta_label)
                            .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                    ),
            )
    }
}

/// Explain how reading the Steam client works with selectable option cards and
/// a single primary action. When local Steam detection is still off, also offer
/// detecting installed games only (offline, no Steam restart).
pub fn open_steam_library_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    if steam_store(cx).is_none() {
        return;
    }
    let steam_local_off = !models(cx).settings.read(cx).app.steam_local;
    let title = if steam_local_off {
        t("manage.steam_library.dialog.title_connect")
    } else {
        t("manage.steam_library.dialog.title")
    };
    let dialog = cx.new(|_| SteamLibraryDialog {
        steam_local_off,
        selected: SteamDialogChoice::Once,
    });
    let width = window.rem_size() * 34.;
    window.open_dialog(cx, move |d, _, _| {
        d.title(title.clone()).width(width).child(dialog.clone())
    });
}

/// Turn reading on in `mode` and read now, restarting Steam when `restart`.
fn start(mode: ClientLibraryMode, restart: bool, window: &mut Window, cx: &mut App) {
    let Some(steam) = steam_store(cx) else {
        return;
    };
    let ops = steam_library_ops(cx);
    if ops.read(cx).reading {
        return;
    }
    ops.update(cx, |o, cx| {
        o.reading = true;
        cx.notify();
    });
    let b = backend(cx);
    let task = irori_ui::run(cx, async move {
        if !b.settings.app().steam_local {
            b.connect_steam_local().await?;
        }
        if steam.client_library_state().mode != mode || !steam.client_library_state().marker {
            steam.enable_client_library(mode).await?;
        }
        steam.read_client_library(restart).await
    });
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = task.await;
        let _ = handle.update(cx, |_, window, cx| {
            ops.update(cx, |o, cx| {
                o.reading = false;
                cx.notify();
            });
            match result {
                Ok(count) => {
                    let message = match count {
                        1 => t("manage.steam_library.read_done_one"),
                        n => t_args(
                            "manage.steam_library.read_done_other",
                            &[("count", &n.to_string())],
                        ),
                    };
                    notify_success(message, window, cx);
                }
                Err(e) => match e.downcast_ref::<ClientLibraryError>() {
                    Some(ClientLibraryError::DebuggingOff { millennium: false }) if !restart => {
                        ask_to_restart(mode, window, cx)
                    }
                    Some(kind) if offers_sign_in(kind) => offer_sign_in(kind, window, cx),
                    Some(kind) => notify_error(
                        t("manage.steam_library.read_failed"),
                        &anyhow::anyhow!(error_text(kind)),
                        window,
                        cx,
                    ),
                    None => notify_error(t("manage.steam_library.read_failed"), &e, window, cx),
                },
            }
        });
    })
    .detach();
}

/// Whether the client can't be read for a reason restarting Steam doesn't
/// fix (another program holds the port), so signing in to Steam in Irori,
/// which needs no port, is the way to the whole library.
pub(crate) fn offers_sign_in(error: &ClientLibraryError) -> bool {
    matches!(error, ClientLibraryError::NotSteam { .. })
}

/// Explain why the client can't be read and offer Steam's own sign-in (a
/// QR code the Steam Mobile App scans) instead.
fn offer_sign_in(error: &ClientLibraryError, window: &mut Window, cx: &mut App) {
    let reason = error_text(error);
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert
            .title(t("manage.steam_library.sign_in_instead.title"))
            .description(format!(
                "{reason} {}",
                t("manage.steam_library.sign_in_instead.description")
            ))
            .show_cancel(true)
            .cancel_text(t("manage.steam_library.dialog.cancel"))
            .ok_text(t("manage.steam_library.sign_in_instead.ok"))
            .on_ok(|_, window, cx| {
                // The dialog is still open here; open the sign-in once it
                // has closed.
                window.defer(cx, |window, cx| {
                    crate::login::open_login_dialog(irori_core::Runner::Steam, window, cx)
                });
                true
            })
    });
}

/// Steam runs without remote debugging: ask before restarting it.
fn ask_to_restart(mode: ClientLibraryMode, window: &mut Window, cx: &mut App) {
    let can_restart = steam_client_library_state(cx).is_some_and(|s| s.can_restart_steam);
    if !can_restart {
        notify_error(
            t("manage.steam_library.read_failed"),
            &anyhow::anyhow!(error_text(&ClientLibraryError::SteamSession)),
            window,
            cx,
        );
        return;
    }
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert
            .title(t("manage.steam_library.restart.title"))
            .description(t("manage.steam_library.restart.description"))
            .show_cancel(true)
            .cancel_text(t("manage.steam_library.dialog.cancel"))
            .ok_text(t("manage.steam_library.restart.ok"))
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                // The dialog is still open here; start once it has closed.
                window.defer(cx, move |window, cx| start(mode, true, window, cx));
                true
            })
    });
}

/// Switch reading off: remove the file Irori created.
fn switch_off(window: &mut Window, cx: &mut App) {
    let Some(steam) = steam_store(cx) else {
        return;
    };
    let removes = steam.client_library_state().own_marker;
    let task = irori_ui::run(cx, async move { steam.disable_client_library().await });
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = task.await;
        let _ = handle.update(cx, |_, window, cx| match result {
            Ok(()) if removes => notify_success(t("manage.steam_library.switched_off"), window, cx),
            Ok(()) => {}
            Err(e) => notify_error(t("manage.steam_library.switch_off_failed"), &e, window, cx),
        });
    })
    .detach();
}

/// Forget the games read from the Steam client.
fn forget(window: &mut Window, cx: &mut App) {
    let Some(steam) = steam_store(cx) else {
        return;
    };
    let task = irori_ui::run(cx, async move { steam.forget_client_library().await });
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            let _ = handle.update(cx, |_, window, cx| {
                notify_error(t("manage.steam_library.forget_failed"), &e, window, cx)
            });
        }
    })
    .detach();
}

/// The user's words for why the client couldn't be read.
pub(crate) fn error_text(error: &ClientLibraryError) -> SharedString {
    match error {
        ClientLibraryError::NotRunning => t("manage.steam_library.error.not_running"),
        ClientLibraryError::DebuggingOff { millennium: false } => {
            t("manage.steam_library.error.debugging_off")
        }
        ClientLibraryError::DebuggingOff { millennium: true } => {
            t("manage.steam_library.error.millennium")
        }
        ClientLibraryError::NotSteam { port } => t_args(
            "manage.steam_library.error.not_steam",
            &[("port", &port.to_string())],
        ),
        ClientLibraryError::Starting => t("manage.steam_library.error.starting"),
        ClientLibraryError::Unsupported => t("manage.steam_library.error.unsupported"),
        ClientLibraryError::SteamSession => t("manage.steam_library.error.session"),
    }
}

/// What the Steam card says about reading the client, for `state`.
pub(crate) fn status_text(state: &ClientLibraryState, now: u64) -> SharedString {
    if let Some(at) = state.read_at {
        let when = crate::format::relative_time(at, now);
        return match state.games {
            1 => t_args("manage.steam_library.games_one", &[("when", &when)]),
            n => t_args(
                "manage.steam_library.games_other",
                &[("count", &n.to_string()), ("when", &when)],
            ),
        };
    }
    match state.mode {
        ClientLibraryMode::Off => t("manage.steam_library.hint"),
        _ => t("manage.steam_library.waiting"),
    }
}

/// The part of Steam's account card about reading the client, shown while
/// no Steam account is signed in to Irori.
pub(crate) fn render_section(state: &ClientLibraryState, reading: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let radius = theme.radius;
    let background = theme.background;
    let icon_bg = theme.muted.opacity(0.45);
    let now = irori_core::util::unix_now();
    let on = state.mode != ClientLibraryMode::Off;
    let has_read = state.read_at.is_some();
    let read_label = if has_read {
        t("manage.steam_library.read_again")
    } else {
        t("manage.steam_library.read")
    };
    let mode = if on {
        state.mode
    } else {
        ClientLibraryMode::Once
    };
    let read_icon = if has_read {
        IconName::RefreshCw
    } else {
        IconName::LibraryBig
    };
    let read = Button::new("steam-library-read")
        .debug_selector(|| "steam-library-read".into())
        .small()
        .outline()
        .icon(read_icon)
        .label(read_label)
        .loading(reading)
        .disabled(reading)
        .on_click(move |_, window, cx| {
            // The first time, explain before anything changes.
            if on {
                start(mode, false, window, cx)
            } else {
                open_steam_library_dialog(window, cx)
            }
        });

    let show_switch_off = on || state.own_marker;
    let show_forget = has_read && !on;
    let overflow = (show_switch_off || show_forget).then(|| {
        Button::new("steam-library-more")
            .debug_selector(|| "steam-library-more".into())
            .xsmall()
            .ghost()
            .icon(IconName::Ellipsis)
            .tooltip(t("manage.steam_library.more_actions"))
            .disabled(reading)
            .dropdown_menu(move |mut menu, _, _| {
                if show_switch_off {
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.steam_library.switch_off"))
                            .icon(IconName::PowerOff)
                            .disabled(reading)
                            .on_click(|_, window, cx| switch_off(window, cx)),
                    );
                }
                if show_forget {
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.steam_library.forget"))
                            .icon(IconName::Trash)
                            .disabled(reading)
                            .on_click(|_, window, cx| forget(window, cx)),
                    );
                }
                menu
            })
    });

    let mut debug_notes = Vec::new();
    if state.mode == ClientLibraryMode::Keep {
        debug_notes.push(t("manage.steam_library.kept_on").to_string());
    }
    if state.marker && !state.own_marker {
        debug_notes.push(t("manage.steam_library.other_program").to_string());
    }
    let debug_tip = (!debug_notes.is_empty()).then(|| {
        info_tip(
            "steam-library-debug",
            SharedString::from(debug_notes.join("\n\n")),
            cx,
        )
    });

    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3p5()
        .py_3()
        .rounded(radius)
        .bg(background)
        .border_1()
        .border_color(border)
        .child(
            h_flex()
                .flex_1()
                .min_w(rems(16.))
                .items_start()
                .gap_3()
                .child(
                    div()
                        .w_8()
                        .h_8()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius)
                        .bg(icon_bg)
                        .border_1()
                        .border_color(border)
                        .flex_shrink_0()
                        .child(Icon::new(IconName::LibraryBig).small().text_color(muted)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .child(t("manage.steam_library.section_title")),
                                )
                                .child(info_tip(
                                    "steam-library",
                                    t("manage.steam_library.section_tip"),
                                    cx,
                                ))
                                .children(debug_tip),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(status_text(state, now)),
                        ),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .child(read)
                .children(overflow),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_where_reading_stands() {
        crate::i18n::register();
        let never = ClientLibraryState::default();
        assert_eq!(status_text(&never, 0), t("manage.steam_library.hint"));
        let waiting = ClientLibraryState {
            mode: ClientLibraryMode::Once,
            ..Default::default()
        };
        assert_eq!(status_text(&waiting, 0), t("manage.steam_library.waiting"));
        let read = ClientLibraryState {
            games: 12,
            read_at: Some(100),
            ..Default::default()
        };
        assert!(status_text(&read, 130).contains("12"));
        for e in [
            ClientLibraryError::NotRunning,
            ClientLibraryError::DebuggingOff { millennium: true },
            ClientLibraryError::NotSteam { port: 8080 },
            ClientLibraryError::Starting,
            ClientLibraryError::Unsupported,
            ClientLibraryError::SteamSession,
        ] {
            assert!(!error_text(&e).starts_with("manage."), "{e:?}");
        }
        assert!(error_text(&ClientLibraryError::NotSteam { port: 8080 }).contains("8080"));
    }

    #[test]
    fn offers_the_qr_sign_in_when_the_port_is_taken() {
        assert!(offers_sign_in(&ClientLibraryError::NotSteam { port: 8080 }));
        // Restarting Steam, waiting or Millennium's settings help there.
        for e in [
            ClientLibraryError::NotRunning,
            ClientLibraryError::DebuggingOff { millennium: false },
            ClientLibraryError::DebuggingOff { millennium: true },
            ClientLibraryError::Starting,
            ClientLibraryError::SteamSession,
        ] {
            assert!(!offers_sign_in(&e), "{e:?}");
        }
    }

    #[test]
    fn says_what_it_knows_of_the_games_hidden_in_steam() {
        crate::i18n::register();
        let state = |known, signed_in, count| SteamHiddenGames {
            known,
            count,
            signed_in,
            steam_found: true,
        };
        assert_eq!(hidden_games_text(&state(true, false, 0), false), None);
        assert_eq!(
            hidden_games_text(&state(true, true, 1), false),
            Some(t("manage.steam_hidden.count_one"))
        );
        assert!(
            hidden_games_text(&state(true, false, 3), false)
                .unwrap()
                .contains('3')
        );
        assert_eq!(
            hidden_games_text(&state(false, true, 0), false),
            Some(t("manage.steam_hidden.unknown_account"))
        );
        assert_eq!(
            hidden_games_text(&state(false, false, 0), false),
            Some(t("manage.steam_hidden.unknown_local"))
        );
        let elsewhere = SteamHiddenGames {
            steam_found: false,
            ..state(false, false, 0)
        };
        assert_eq!(
            hidden_games_text(&elsewhere, false),
            None,
            "no Steam, no word"
        );
        // Locked behind the PIN: no count, but why Irori can't see them.
        assert_eq!(hidden_games_text(&state(true, false, 3), true), None);
        assert_eq!(
            hidden_games_text(&state(false, false, 0), true),
            Some(t("manage.steam_hidden.unknown_local"))
        );
    }
}

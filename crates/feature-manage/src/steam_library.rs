//! Reading the Steam library from the Steam client, without a Steam sign-in
//! in Irori (`irori_steam::SteamStore::read_client_library`): the question
//! that turns it on, the restart of Steam it may need, and the part of
//! Steam's account card that shows and changes it, and what the card says
//! about the games hidden in Steam.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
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

use crate::common::{PILL, info_tip, notify_error, notify_success};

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
    FullLibrary,
    InstalledOnly,
}

struct SteamLibraryDialog {
    steam_local_off: bool,
    selected: SteamDialogChoice,
    auto_sync: bool,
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
        let mode = if self.auto_sync {
            ClientLibraryMode::Keep
        } else {
            ClientLibraryMode::Once
        };
        window.close_dialog(cx);
        match choice {
            SteamDialogChoice::FullLibrary => start(mode, false, window, cx),
            SteamDialogChoice::InstalledOnly => {
                crate::accounts::connect_steam_one_click(window, cx)
            }
        }
    }

    fn render_auto_sync_row(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .debug_selector(|| "steam-library-auto-sync".into())
            .w_full()
            .pt_2p5()
            .mt_1()
            .border_t_1()
            .border_color(irori_ui::surface::hairline_color(cx))
            .items_center()
            .child(
                Switch::new("steam-library-auto-sync")
                    .small()
                    .checked(self.auto_sync)
                    .label(t("manage.steam_library.dialog.auto_sync"))
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.auto_sync = *on;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_option_row(
        &self,
        choice: SteamDialogChoice,
        selector: &'static str,
        icon: IconName,
        title: SharedString,
        badge: SharedString,
        description: SharedString,
        extra: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (primary, primary_fg, success, muted, bg, secondary, radius) = (
            theme.primary,
            theme.primary_foreground,
            theme.success,
            theme.muted_foreground,
            theme.background,
            theme.secondary,
            theme.radius,
        );
        let hairline = irori_ui::surface::hairline_color(cx);
        let active = self.selected == choice;
        let badge_fg = match choice {
            SteamDialogChoice::FullLibrary => primary,
            SteamDialogChoice::InstalledOnly => success,
        };
        let radio = div()
            .mt_0p5()
            .w_4()
            .h_4()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(if active { primary } else { hairline })
            .flex_shrink_0()
            .when(active, |el| {
                el.bg(primary)
                    .child(Icon::new(IconName::Check).xsmall().text_color(primary_fg))
            });
        v_flex()
            .id(selector)
            .debug_selector(move || selector.into())
            .keyboard_focusable(cx)
            .cursor_pointer()
            .w_full()
            .p_3()
            .gap_2()
            .rounded(radius)
            .border_1()
            .border_color(if active {
                primary.opacity(0.75)
            } else {
                hairline
            })
            .bg(if active { secondary } else { bg })
            .on_click(cx.listener(move |this, _, _, cx| this.select(choice, cx)))
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_2p5()
                    .child(
                        Icon::new(icon)
                            .small()
                            .mt_0p5()
                            .flex_shrink_0()
                            .text_color(if active { primary } else { muted }),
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
                                    .gap_2()
                                    .child(div().text_sm().font_semibold().child(title))
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(badge_fg.opacity(0.14))
                                            .text_xs()
                                            .font_medium()
                                            .text_color(badge_fg)
                                            .child(badge),
                                    ),
                            )
                            .child(div().text_xs().text_color(muted).child(description)),
                    )
                    .child(radio),
            )
            .children(extra)
            .into_any_element()
    }
}

impl Render for SteamLibraryDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, warning, secondary, radius) = (
            theme.muted_foreground,
            theme.warning,
            theme.secondary,
            theme.radius,
        );
        let hairline = irori_ui::surface::hairline_color(cx);
        let auto_sync_row = self.render_auto_sync_row(cx);

        let body: AnyElement = if self.steam_local_off {
            let full_row = self.render_option_row(
                SteamDialogChoice::FullLibrary,
                "steam-library-opt-full",
                IconName::LibraryBig,
                t("manage.steam_library.dialog.full_library"),
                t("manage.steam_library.dialog.badge_recommended"),
                t("manage.steam_library.dialog.full_library_help"),
                (self.selected == SteamDialogChoice::FullLibrary).then_some(auto_sync_row),
                cx,
            );
            let installed_row = self.render_option_row(
                SteamDialogChoice::InstalledOnly,
                "steam-library-dialog-installed-only",
                IconName::HardDrive,
                t("manage.steam_library.dialog.installed_only"),
                t("manage.steam_library.dialog.badge_offline"),
                t("manage.steam_library.dialog.installed_only_help"),
                None,
                cx,
            );
            v_flex()
                .gap_2()
                .child(full_row)
                .child(installed_row)
                .into_any_element()
        } else {
            v_flex()
                .p_3()
                .gap_2()
                .rounded(radius)
                .border_1()
                .border_color(hairline)
                .bg(secondary)
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("manage.steam_library.dialog.full_library_help")),
                )
                .child(auto_sync_row)
                .into_any_element()
        };

        let show_restart_note = self.selected == SteamDialogChoice::FullLibrary;
        let detail_tip = if self.auto_sync {
            t("manage.steam_library.dialog.warning_keep")
        } else {
            t("manage.steam_library.dialog.warning_once")
        };
        let cta_label = match self.selected {
            SteamDialogChoice::FullLibrary => t("manage.steam_library.dialog.cta_once"),
            SteamDialogChoice::InstalledOnly => t("manage.steam_library.dialog.cta_installed"),
        };

        let online = models(cx).accounts.read(cx).online;
        v_flex()
            .gap_3()
            .child(body)
            .when(show_restart_note, |col| {
                col.child(
                    h_flex()
                        .debug_selector(|| "steam-library-dialog-warning".into())
                        .items_center()
                        .gap_1p5()
                        .px_1()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .xsmall()
                                .flex_shrink_0()
                                .text_color(warning),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(muted)
                                .child(t("manage.steam_library.dialog.restart_note")),
                        )
                        .child(info_tip("steam-library-cef", detail_tip, cx)),
                )
            })
            .child(
                h_flex()
                    .debug_selector(|| "steam-library-dialog-footer".into())
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(hairline)
                    .child(
                        Button::new("steam-library-sign-in")
                            .debug_selector(|| "steam-library-sign-in".into())
                            .outline()
                            .small()
                            .rounded(PILL)
                            .icon(IconName::LogIn)
                            .label(t("manage.steam_library.dialog.sign_in"))
                            .disabled(!online)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                crate::open_login_dialog(irori_core::Runner::Steam, window, cx);
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("steam-library-cancel")
                                    .debug_selector(|| "steam-library-dialog-cancel".into())
                                    .outline()
                                    .small()
                                    .rounded(PILL)
                                    .label(t("manage.steam_library.dialog.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("steam-library-confirm")
                                    .debug_selector(|| "steam-library-dialog-confirm".into())
                                    .primary()
                                    .small()
                                    .rounded(PILL)
                                    .label(cta_label)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.confirm(window, cx)),
                                    ),
                            ),
                    ),
            )
    }
}

/// Choose how to connect Steam (full library with optional auto-sync, or
/// installed games only when local detection is still off).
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
        selected: SteamDialogChoice::FullLibrary,
        auto_sync: false,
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
        .rounded(crate::common::PILL)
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
            .rounded(crate::common::PILL)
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

    let mut tip_parts = vec![t("manage.steam_library.section_tip").to_string()];
    if state.mode == ClientLibraryMode::Keep {
        tip_parts.push(t("manage.steam_library.kept_on").to_string());
    }
    if state.marker && !state.own_marker {
        tip_parts.push(t("manage.steam_library.other_program").to_string());
    }
    let combined_tip = SharedString::from(tip_parts.join("\n\n"));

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
                                .child(info_tip("steam-library", combined_tip, cx)),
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
#[path = "steam_library_tests.rs"]
mod tests;

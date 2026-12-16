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
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_steam::{
    ClientLibraryError, ClientLibraryMode, ClientLibraryState, SteamCollectionsInfo,
    SteamHiddenGames, SteamStore,
};
use irori_ui::backend;
use irori_ui::hooks::SteamCollectionsImportSummary;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, danger_menu_item, legible};
use irori_ui::surface::{hairline_color, icon_halo};
use irori_ui::toast::Toast;

use crate::common::{info_tip, notify_error, notify_success};

#[path = "steam_library_dialog.rs"]
mod dialog;
pub use dialog::open_steam_library_dialog;

struct SteamHandle(Arc<SteamStore>);
impl Global for SteamHandle {}

/// Whether a read of the Steam client or a Steam collections import/removal
/// runs, plus selection state for the Steam collections popovers; views observe it.
#[derive(Default)]
pub(crate) struct SteamLibraryOps {
    pub reading: bool,
    pub importing_collections: bool,
    pub removing_collections: bool,
    pub sync_snapshot_loaded: bool,
    pub sync_snapshot_loading: bool,
    pub sync_snapshot: irori_ui::deals_steam_hooks::SteamCollectionsSyncSnapshot,
    pub import_initialized: bool,
    pub import_favs: bool,
    pub import_cols: std::collections::BTreeSet<String>,
    pub remove_favs: bool,
    pub remove_cols: std::collections::BTreeSet<String>,
}

impl SteamLibraryOps {
    pub(crate) fn apply_sync_snapshot(
        &mut self,
        snap: irori_ui::deals_steam_hooks::SteamCollectionsSyncSnapshot,
    ) {
        self.remove_cols = snap
            .imported_collections
            .iter()
            .map(|(n, _)| n.clone())
            .collect();
        self.remove_favs = false;
        self.sync_snapshot = snap;
        self.import_initialized = false;
    }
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

/// Summary of Steam's local favourites and manual collections; `None` without
/// the Steam store. Reads memory only.
pub(crate) fn steam_collections_info(cx: &App) -> Option<SteamCollectionsInfo> {
    steam_store(cx).map(|s| s.collections_info())
}

/// Whether the Command Palette should offer importing Steam favourites and
/// collections: Steam is installed on this computer or signed in.
pub fn steam_collections_available(cx: &App) -> bool {
    steam_collections_info(cx).is_some_and(|info| info.steam_found || info.signed_in)
}

/// Status line for the Stores > Steam "Favourites & collections" card.
pub(crate) fn collections_summary_text(info: &SteamCollectionsInfo) -> SharedString {
    if !info.steam_found {
        return t("manage.steam_collections.no_steam");
    }
    if !info.known {
        return if info.signed_in {
            t("manage.steam_collections.unknown_account")
        } else {
            t("manage.steam_collections.unknown_local")
        };
    }
    if info.favourites == 0 && info.collections == 0 {
        return t("manage.steam_collections.none_found");
    }
    let fav = match info.favourites {
        1 => t("manage.steam_collections.fav_one"),
        n => t_args(
            "manage.steam_collections.fav_other",
            &[("count", &n.to_string())],
        ),
    };
    let col = match info.collections {
        1 => t("manage.steam_collections.col_one"),
        n => t_args(
            "manage.steam_collections.col_other",
            &[("count", &n.to_string())],
        ),
    };
    t_args(
        "manage.steam_collections.detected",
        &[("favourites", fav.as_ref()), ("collections", col.as_ref())],
    )
}

/// Toast feedback for a manual Steam favourites/collections import.
/// Returns `(is_success, message)` (`false` = informational notice).
pub(crate) fn import_result_text(s: &SteamCollectionsImportSummary) -> (bool, SharedString) {
    if !s.known {
        return (false, t("manage.steam_collections.import_unavailable"));
    }
    let collections_changed = s.collections_added + s.collections_extended;
    if s.favourites_added == 0 && collections_changed == 0 {
        return (false, t("manage.steam_collections.import_up_to_date"));
    }
    let fav = match s.favourites_added {
        1 => t("manage.steam_collections.fav_one"),
        n => t_args(
            "manage.steam_collections.fav_other",
            &[("count", &n.to_string())],
        ),
    };
    let col = match collections_changed {
        1 => t("manage.steam_collections.col_one"),
        n => t_args(
            "manage.steam_collections.col_other",
            &[("count", &n.to_string())],
        ),
    };
    let mut text = t_args(
        "manage.steam_collections.import_done",
        &[("favourites", fav.as_ref()), ("collections", col.as_ref())],
    )
    .to_string();
    if s.collections_skipped > 0 {
        let skipped = match s.collections_skipped {
            1 => t("manage.steam_collections.skipped_one"),
            n => t_args(
                "manage.steam_collections.skipped_other",
                &[("count", &n.to_string())],
            ),
        };
        text.push(' ');
        text.push_str(skipped.as_ref());
    }
    (true, SharedString::from(text))
}

/// Run an on-demand import of Steam favourites and manual collections and show
/// a toast with the outcome.
pub fn import_steam_collections(window: &mut Window, cx: &mut App) {
    let ops = steam_library_ops(cx);
    if ops.read(cx).importing_collections {
        return;
    }
    ops.update(cx, |o, cx| {
        o.importing_collections = true;
        cx.notify();
    });
    let task = irori_ui::hooks::import_steam_collections(cx);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = task.await;
        let _ = handle.update(cx, |_, window, cx| {
            ops.update(cx, |o, cx| {
                o.importing_collections = false;
                cx.notify();
            });
            match result {
                Ok(summary) => {
                    let (success, message) = import_result_text(&summary);
                    if success {
                        notify_success(message, window, cx);
                    } else {
                        Toast::info(message).push(window, cx);
                    }
                }
                Err(e) => notify_error(t("manage.steam_collections.import_failed"), &e, window, cx),
            }
        });
    })
    .detach();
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

/// Turn reading on in `mode` and read now, restarting Steam when `restart`.
pub(super) fn start(mode: ClientLibraryMode, restart: bool, window: &mut Window, cx: &mut App) {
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
        let count = steam.read_client_library(restart).await?;
        if let Err(e) = b.sync_store_playtime_for(irori_core::Runner::Steam).await {
            tracing::warn!("syncing Steam playtime after client library read: {e:#}");
        }
        Ok(count)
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
    let info_color = theme.info;
    let border = hairline_color(cx);
    let radius = theme.radius;
    let background = theme.background;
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
        .rounded_full()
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
            .rounded_full()
            .icon(IconName::Ellipsis)
            .tooltip(t("manage.steam_library.more_actions"))
            .disabled(reading)
            .dropdown_menu(move |mut menu, _, cx| {
                let theme = cx.theme();
                let warn_color = legible(theme.warning, &[theme.popover], ICON_CONTRAST, cx);
                let danger_color = legible(theme.danger, &[theme.popover], ICON_CONTRAST, cx);
                if show_switch_off {
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.steam_library.switch_off"))
                            .icon(Icon::new(IconName::PowerOff).text_color(warn_color))
                            .disabled(reading)
                            .on_click(|_, window, cx| switch_off(window, cx)),
                    );
                }
                if show_forget {
                    menu = menu.item(
                        danger_menu_item(
                            t("manage.steam_library.forget"),
                            Icon::new(IconName::Trash).text_color(danger_color),
                            reading,
                        )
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
                .child(icon_halo(
                    IconName::LibraryBig,
                    if on || has_read { info_color } else { muted },
                    rems(2.0),
                    cx,
                ))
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

//! Account card classification, status badges, store icons, and summary helpers.

use std::collections::BTreeMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_core::{Runner, StoreAccount};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{notify_error, notify_success};
use crate::login::open_login_dialog;
use crate::stores::website_url_and_blurb;

use super::ACCOUNT_STORES;
use super::importers::ExternalLauncher;

/// Which item in the Stores Hub left rail is currently selected in the right
/// detail canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SourceSelection {
    Store(Runner),
    Importer(ExternalLauncher),
    WineLauncher(irori_launchers::LauncherKind),
    Romm,
}

/// Priority rank of `runner` inside `priority` (runners not listed fall back
/// to the tail so ordering is always total and deterministic).
pub(crate) fn store_priority_rank(priority: &[Runner], runner: Runner) -> usize {
    priority
        .iter()
        .position(|&r| r == runner)
        .unwrap_or(priority.len())
}

/// Sort connected store cards to match the user's effective store priority.
pub(crate) fn sort_connected_by_priority(cards: &mut [StoreCard], priority: &[Runner]) {
    irori_core::util::sort_by_key(cards, |c| store_priority_rank(priority, c.runner));
}

/// Build the full store priority order after dropping `from` onto `to` inside
/// the visible connected stores list, preserving all other runners below in
/// their previous relative order.
pub(crate) fn reordered_after_drop(
    full: &[Runner],
    visible: &[Runner],
    from: Runner,
    to: Runner,
) -> Option<Vec<Runner>> {
    if from == to {
        return None;
    }
    let from_ix = visible.iter().position(|&r| r == from)?;
    let to_ix = visible.iter().position(|&r| r == to)?;
    let mut moved = visible.to_vec();
    let item = moved.remove(from_ix);
    moved.insert(to_ix, item);

    let mut next = Vec::with_capacity(full.len());
    for runner in moved {
        if !next.contains(&runner) {
            next.push(runner);
        }
    }
    for &runner in full {
        if !next.contains(&runner) {
            next.push(runner);
        }
    }
    Some(next)
}

/// Build the full store priority order after shifting `runner` by `delta`
/// (`-1` up, `+1` down) inside the visible connected stores list.
pub(crate) fn reordered_after_shift(
    full: &[Runner],
    visible: &[Runner],
    runner: Runner,
    delta: isize,
) -> Option<Vec<Runner>> {
    let from_ix = visible.iter().position(|&r| r == runner)?;
    let to_ix = from_ix.checked_add_signed(delta)?;
    if to_ix >= visible.len() {
        return None;
    }
    reordered_after_drop(full, visible, runner, visible[to_ix])
}

/// Format `path` with a leading `~/` when it sits under the user's home folder.
pub(crate) fn shorten_home_path(path: &std::path::Path) -> String {
    let home = irori_runtime::locations::home();
    if !home.as_os_str().is_empty()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

/// Theme-harmonized accent token for a store's atmospheric hero banner & logo
/// medallion (always uses `cx.theme().*` tokens so contrast holds on every theme).
pub(super) fn store_accent(runner: Runner, cx: &App) -> gpui_kit::Hsla {
    let theme = cx.theme();
    match runner {
        Runner::Steam | Runner::Psn => theme.info,
        Runner::Xbox => theme.success,
        Runner::Legendary
        | Runner::Gog
        | Runner::Nile
        | Runner::Zoom
        | Runner::Itch
        | Runner::GameJolt => theme.primary,
        _ => theme.primary,
    }
}

/// Visual section a store card belongs to on the Accounts page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccountSection {
    Connected,
    Available,
    Inactive,
}

/// Group a store card by whether it is active/connected, ready to set up, or
/// turned off.
pub(crate) fn classify_card(card: &StoreCard) -> AccountSection {
    if card.disabled {
        AccountSection::Inactive
    } else if card.local {
        if (card.steam_local
            && (card.user.is_some()
                || card
                    .steam_client
                    .as_ref()
                    .is_some_and(|client| client.steam_found)))
            || card.accounts.iter().any(|a| a.signed_in)
            || card.expired.is_some()
        {
            AccountSection::Connected
        } else {
            AccountSection::Available
        }
    } else if card.user.is_some()
        || card.accounts.iter().any(|a| a.signed_in)
        || card.expired.is_some()
        || card.xbox_live_connected
    {
        AccountSection::Connected
    } else {
        AccountSection::Available
    }
}

/// Classify the opt-in RomM library source into a Stores Hub rail section.
pub(crate) fn classify_romm(
    enabled: bool,
    status: &irori_emulation::RommStatusSnapshot,
) -> AccountSection {
    if !enabled {
        AccountSection::Inactive
    } else if status.connected {
        AccountSection::Connected
    } else {
        AccountSection::Available
    }
}

/// Whether the last RomM sync error indicates an expired or revoked API token.
pub(crate) fn romm_token_expired(status: &irori_emulation::RommStatusSnapshot) -> bool {
    status.connected
        && status
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("401") || e.contains("Unauthorized"))
}

#[derive(Clone, Copy)]
pub(super) enum StorefrontStyle {
    /// "Open store" outline button opening the store in the default browser.
    Full,
}

pub(super) fn render_storefront_buttons(
    runner: Runner,
    style: StorefrontStyle,
    _cx: &App,
) -> Option<AnyElement> {
    let (url, _) = website_url_and_blurb(runner)?;
    let open_id = ElementId::Name(format!("open-store-{}", runner.id()).into());
    let selector = format!("store-open-{}", runner.id());
    let open_store = move |cx: &mut App| {
        if let Some(valid) = irori_ui::web_url(url) {
            cx.open_url(&valid);
        }
    };
    let el = match style {
        StorefrontStyle::Full => Button::new(open_id)
            .debug_selector(move || selector.clone())
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::Store)
            .label(t("manage.stores.open_store"))
            .on_click(move |_, _, cx| open_store(cx))
            .into_any_element(),
    };
    Some(el)
}

#[derive(Clone, Copy)]
pub(super) enum StatusTone {
    Connected,
    Local,
    Warning,
    Muted,
}

/// Low-glare status pill with a leading indicator dot, using theme tokens only.
pub(super) fn status_pill(label: SharedString, tone: StatusTone, cx: &App) -> Div {
    let theme = cx.theme();
    let surfaces = [theme.background, theme.secondary];
    let (dot, fg, bg, border) = match tone {
        StatusTone::Connected => (
            theme.success,
            irori_ui::style::legible(theme.success, &surfaces, irori_ui::style::TEXT_CONTRAST, cx),
            theme.success.opacity(0.16),
            theme.success.opacity(0.45),
        ),
        StatusTone::Local => (
            theme.info,
            irori_ui::style::legible(theme.info, &surfaces, irori_ui::style::TEXT_CONTRAST, cx),
            theme.info.opacity(0.16),
            theme.info.opacity(0.45),
        ),
        StatusTone::Warning => (
            theme.warning,
            irori_ui::style::legible(theme.warning, &surfaces, irori_ui::style::TEXT_CONTRAST, cx),
            theme.warning.opacity(0.16),
            theme.warning.opacity(0.45),
        ),
        StatusTone::Muted => (
            theme.muted_foreground,
            theme.muted_foreground,
            theme.muted.opacity(0.55),
            irori_ui::surface::hairline_color(cx),
        ),
    };
    h_flex()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .flex_shrink_0()
        .child(div().w_1p5().h_1p5().rounded_full().bg(dot))
        .child(label)
}

/// Icon used for a store across the management screens: its mark where
/// Irori has one (`irori_ui::components::StoreLogo`), else a generic icon.
pub(crate) fn store_icon(runner: Runner) -> Icon {
    irori_ui::components::runner_icon(
        runner,
        match runner {
            Runner::Legendary => IconName::Gamepad2,
            Runner::Gog => IconName::Store,
            Runner::Nile => IconName::ShoppingBag,
            Runner::Zoom => IconName::Package,
            Runner::Itch => IconName::Gem,
            Runner::GameJolt => IconName::Zap,
            Runner::Xbox => IconName::GamepadDirectional,
            Runner::Steam => IconName::Joystick,
            Runner::Sideload => IconName::FolderOpen,
            Runner::Emulation => IconName::Gamepad,
            Runner::Launchers => IconName::Rocket,
            Runner::Recomp => IconName::Cpu,
            Runner::Psn => IconName::Gamepad2,
        },
    )
}

/// Whether a store is opt-in (turned on or off rather than shown or hidden).
pub(super) fn store_is_opt_in(runner: Runner) -> bool {
    matches!(
        runner,
        Runner::Zoom | Runner::Itch | Runner::GameJolt | Runner::Xbox | Runner::Psn
    )
}

/// Whether an opt-in store is turned on (stores without a switch always are).
pub(crate) fn store_enabled(app: &irori_core::AppSettings, runner: Runner) -> bool {
    match runner {
        Runner::Zoom => app.zoom_platform,
        Runner::Itch => app.itch_io,
        Runner::GameJolt => app.game_jolt,
        Runner::Xbox => app.xbox,
        Runner::Psn => app.psn,
        _ => true,
    }
}

pub(crate) fn set_store_enabled(app: &mut irori_core::AppSettings, runner: Runner, on: bool) {
    match runner {
        Runner::Zoom => app.zoom_platform = on,
        Runner::Itch => app.itch_io = on,
        Runner::GameJolt => app.game_jolt = on,
        Runner::Xbox => app.xbox = on,
        Runner::Psn => app.psn = on,
        _ => {}
    }
}

/// What a store card shows; derived from the models when they change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoreCard {
    pub runner: Runner,
    pub user: Option<String>,
    pub games: usize,
    pub installed: usize,
    /// The store (ZOOM Platform, itch.io, Xbox) is turned off in the settings.
    pub disabled: bool,
    /// Steam: whether local detection on this computer is enabled (`iroriSteamLocal`).
    pub steam_local: bool,
    /// The store refused the saved login, with its reason.
    pub expired: Option<String>,
    /// The store reads games installed on this computer; it has no login.
    pub local: bool,
    /// Every account of a store with accounts.
    pub accounts: Vec<StoreAccount>,
    /// Another account can log in beside the signed-in ones.
    pub can_add: bool,
    /// Steam without a signed-in account: reading its library from the
    /// Steam client ([`crate::steam_library`]).
    pub steam_client: Option<irori_steam::ClientLibraryState>,
    /// Steam: full explanation of games hidden in Steam (shown in tooltip).
    pub steam_hidden: Option<SharedString>,
    /// Steam: compact header chip label for games hidden in Steam.
    pub steam_hidden_chip: Option<SharedString>,
    /// Steam: the shortcut changes waiting for Steam to close.
    pub steam_waiting: Option<SharedString>,
    /// Linux Xbox: whether the optional Xbox Live account (playtime,
    /// achievements, friends) is signed in or expired.
    pub xbox_live_connected: bool,
}

/// Enable local Steam detection in one click and scan for installed games.
/// If Steam is not installed on this computer, fall back to the Steam sign-in dialog.
pub(crate) fn connect_steam_one_click(window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let task = irori_ui::run(cx, async move { b.connect_steam_local().await });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(true) => {
                    notify_success(t("manage.accounts.steam_connected"), window, cx);
                }
                Ok(false) => {
                    open_login_dialog(Runner::Steam, window, cx);
                }
                Err(e) => notify_error(
                    t_args(
                        "manage.accounts.refresh_failed",
                        &[("store", Runner::Steam.store_name())],
                    ),
                    &e,
                    window,
                    cx,
                ),
            });
        })
        .detach();
}

/// Cards for the stores this build has, in display order.
pub(crate) fn store_cards(cx: &App) -> Vec<StoreCard> {
    let b = backend(cx);
    let m = models(cx);
    let accounts = m.accounts.read(cx);
    let library = m.library.read(cx);
    let app = &m.settings.read(cx).app;
    let mut counts: BTreeMap<Runner, usize> = BTreeMap::new();
    let mut installed_counts: BTreeMap<Runner, usize> = BTreeMap::new();
    for g in library.snapshot.all_games() {
        *counts.entry(g.runner()).or_default() += 1;
        if g.is_installed {
            *installed_counts.entry(g.runner()).or_default() += 1;
        }
    }
    ACCOUNT_STORES
        .iter()
        .filter(|r| b.store(**r).is_some())
        .map(|&runner| {
            let steam_hidden_state =
                (runner == Runner::Steam).then(|| crate::steam_library::steam_hidden_games(cx));
            let steam_hidden_state = steam_hidden_state.flatten();
            StoreCard {
                runner,
                user: accounts.user(runner).map(|u| {
                    let name = u.display_name.trim();
                    if name.is_empty() {
                        t("manage.accounts.signed_in").to_string()
                    } else {
                        name.to_string()
                    }
                }),
                games: counts.get(&runner).copied().unwrap_or(0),
                installed: installed_counts.get(&runner).copied().unwrap_or(0),
                disabled: !store_enabled(app, runner),
                steam_local: app.steam_local,
                expired: accounts.login_expired(runner).map(str::to_string),
                local: !runner.has_account(),
                accounts: accounts.accounts(runner).to_vec(),
                can_add: b.store(runner).is_some_and(|s| s.can_add_account()),
                steam_client: (runner == Runner::Steam)
                    .then(|| crate::steam_library::steam_client_library_state(cx))
                    .flatten()
                    .filter(|s| !s.signed_in),
                steam_hidden: steam_hidden_state.as_ref().and_then(|s| {
                    crate::steam_library::hidden_games_text(s, library.snapshot.hidden_locked)
                }),
                steam_hidden_chip: steam_hidden_state.as_ref().and_then(|s| {
                    crate::steam_library::hidden_games_chip(s, library.snapshot.hidden_locked)
                }),
                steam_waiting: (runner == Runner::Steam)
                    .then(|| steam_waiting_text(b.steam_shortcuts_waiting()))
                    .flatten(),
                xbox_live_connected: cfg!(target_os = "linux")
                    && runner == Runner::Xbox
                    && crate::launchers::launchers_store(cx).is_some_and(|s| {
                        let st = s.xbox_account_status();
                        st.gamertag.is_some() || st.expired.is_some()
                    }),
            }
        })
        .collect()
}

/// Consolidated summary text for the page header (e.g. `3 stores · 1,521 games`).
pub(crate) fn connected_summary_text(cards: &[StoreCard]) -> Option<SharedString> {
    let mut stores = 0usize;
    let mut games = 0usize;
    for card in cards {
        if classify_card(card) == AccountSection::Connected {
            stores += 1;
            games += card.games;
        }
    }
    if stores == 0 {
        return None;
    }
    let stores_label = match stores {
        1 => t("manage.accounts.stores_one"),
        n => t_args("manage.accounts.stores_other", &[("count", &n.to_string())]),
    };
    let games_label = match games {
        1 => t("manage.accounts.games_one"),
        n => t_args("manage.accounts.games_other", &[("count", &n.to_string())]),
    };
    Some(t_args(
        "manage.accounts.summary",
        &[("stores", &stores_label), ("games", &games_label)],
    ))
}

/// What the Steam card says about shortcut changes waiting for Steam to
/// close; nothing when none wait.
pub(crate) fn steam_waiting_text(waiting: usize) -> Option<SharedString> {
    match waiting {
        0 => None,
        1 => Some(t("manage.steam_shortcuts.waiting_one")),
        n => Some(t_args(
            "manage.steam_shortcuts.waiting_other",
            &[("count", &n.to_string())],
        )),
    }
}

/// An account's name, or a stand-in when the store gave none.
pub(super) fn account_name(account: &StoreAccount) -> String {
    let name = account.display_name.trim();
    if name.is_empty() {
        t("manage.accounts.signed_in").to_string()
    } else {
        name.to_string()
    }
}

/// A store's own card actions use this in place of an account's slot.
pub(super) const STORE_WIDE: &str = "";

/// Read-only snapshot used by [`StoresView`](crate::StoresView) to render
/// header summary and bulk actions when the Stores tab is active.
pub(crate) struct AccountsHeaderState {
    pub summary: Option<SharedString>,
    pub connected_runners: Vec<Runner>,
    pub online: bool,
    pub syncing_all: bool,
    pub disconnecting_all: bool,
}

//! Account card classification, status badges, store icons, and summary helpers.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div,
};
use irori_core::{Runner, StoreAccount};
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
pub(crate) use irori_ui::manage_common::shorten_home_path;
use irori_ui::theme::UiColors;
#[cfg(test)]
pub(crate) use irori_ui_dialogs::store_cards::store_enabled;
pub(crate) use irori_ui_dialogs::store_cards::{
    AccountSection, StoreCard, classify_card, set_store_enabled, store_cards, store_icon,
};

use crate::common::{notify_error, notify_success};
use crate::login::open_login_dialog;
use crate::stores::website_url_and_blurb;

use super::importers::ExternalLauncher;

/// Which item in the Stores Hub left rail is currently selected in the right
/// detail canvas.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum SourceSelection {
    Store(Runner),
    Importer(ExternalLauncher),
    WineLauncher(irori_ui::store_ports::launchers::LauncherKind),
    XboxApp,
    Romm,
}

/// Priority rank of `runner` inside `priority` (runners not listed fall back
/// to the tail so ordering is always total and deterministic).
pub(crate) fn store_priority_rank(priority: &[Runner], runner: Runner) -> usize {
    priority
        .iter()
        .position(|r| *r == runner)
        .unwrap_or(priority.len())
}

/// Sort connected store cards to match the user's effective store priority.
pub(crate) fn sort_connected_by_priority(cards: &mut [StoreCard], priority: &[Runner]) {
    irori_core::util::sort_by_key(cards, |c| store_priority_rank(priority, c.runner.clone()));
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
    let from_ix = visible.iter().position(|r| *r == from)?;
    let to_ix = visible.iter().position(|r| *r == to)?;
    let mut moved = visible.to_vec();
    let item = moved.remove(from_ix);
    moved.insert(to_ix, item);

    let mut next = Vec::with_capacity(full.len());
    for runner in moved {
        if !next.contains(&runner) {
            next.push(runner);
        }
    }
    for runner in full {
        if !next.contains(runner) {
            next.push(runner.clone());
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
    let from_ix = visible.iter().position(|r| *r == runner)?;
    let to_ix = from_ix.checked_add_signed(delta)?;
    if to_ix >= visible.len() {
        return None;
    }
    reordered_after_drop(full, visible, runner, visible[to_ix].clone())
}

/// Display name for `runner`, honoring [`irori_core::StoreDescriptor::display_name`]
/// for dynamic extension stores.
pub(crate) fn store_display_name(runner: &Runner, cx: &App) -> SharedString {
    if matches!(runner, Runner::Extension(_))
        && let Some(desc) = backend(cx).stores_registry().descriptor(runner)
        && !desc.display_name.trim().is_empty()
    {
        return desc.display_name.into();
    }
    irori_ui::i18n::runner_name(runner)
}

/// Icon for `runner`, resolving [`irori_core::StoreIconHint::Named`] for
/// dynamic extension stores and falling back to [`store_icon`].
pub(crate) fn store_icon_for(runner: &Runner, cx: &App) -> gpui_kit::component::Icon {
    if matches!(runner, Runner::Extension(_))
        && let Some(desc) = backend(cx).stores_registry().descriptor(runner)
    {
        match desc.icon {
            irori_core::StoreIconHint::Named(ref name) => {
                if let Some(icon) = named_store_icon(name) {
                    return gpui_kit::component::Icon::new(icon);
                }
            }
            irori_core::StoreIconHint::File(_) => {
                return gpui_kit::component::Icon::new(IconName::Puzzle);
            }
            irori_core::StoreIconHint::Builtin => {}
        }
        return gpui_kit::component::Icon::new(IconName::Puzzle);
    }
    store_icon(runner)
}

fn named_store_icon(name: &str) -> Option<IconName> {
    match name.trim().to_ascii_lowercase().as_str() {
        "store" => Some(IconName::Store),
        "package" => Some(IconName::Package),
        "puzzle" => Some(IconName::Puzzle),
        "gamepad" | "gamepad2" => Some(IconName::Gamepad2),
        "download" => Some(IconName::Download),
        "globe" => Some(IconName::Globe),
        "sparkles" => Some(IconName::Sparkles),
        "folder" | "folder-open" => Some(IconName::FolderOpen),
        "rocket" => Some(IconName::Rocket),
        "cpu" => Some(IconName::Cpu),
        "shopping-bag" | "bag" => Some(IconName::ShoppingBag),
        "zap" => Some(IconName::Zap),
        _ => None,
    }
}

/// Theme-harmonized accent token for a store's atmospheric hero banner & logo
/// medallion (always uses `cx.theme().*` tokens so contrast holds on every theme).
pub(super) fn store_accent(runner: Runner, cx: &App) -> gpui_kit::Hsla {
    let theme = cx.theme();
    match runner {
        Runner::Steam | Runner::Psn | Runner::BattleNet => theme.info,
        Runner::Xbox => theme.success,
        Runner::Extension(_) => theme.info,
        Runner::Legendary
        | Runner::Gog
        | Runner::Nile
        | Runner::Zoom
        | Runner::Itch
        | Runner::GameJolt => theme.primary,
        _ => theme.primary,
    }
}

/// Classify the opt-in RomM library source into a Stores Hub rail section.
pub(crate) fn classify_romm(
    enabled: bool,
    status: &irori_ui::store_ports::emulation::RommStatusSnapshot,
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
pub(crate) fn romm_token_expired(
    status: &irori_ui::store_ports::emulation::RommStatusSnapshot,
) -> bool {
    status.connected
        && status
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("401") || e.contains("Unauthorized"))
}

#[derive(Clone, Copy)]
pub(super) enum StorefrontStyle {
    /// Named storefront link, opened in the default browser.
    Full,
}

pub(super) fn render_storefront_buttons(
    runner: Runner,
    style: StorefrontStyle,
    _cx: &App,
) -> Option<AnyElement> {
    let (url, _) = website_url_and_blurb(runner.clone())?;
    let open_id = ElementId::Name(format!("open-store-{}", runner.id()).into());
    let selector: SharedString = format!("store-open-{}", runner.id()).into();
    let open_store = move |cx: &mut App| {
        if let Some(valid) = irori_ui::web_url(url) {
            cx.open_url(&valid);
        }
    };
    let store = irori_ui::i18n::runner_name(&runner);
    let el = match style {
        StorefrontStyle::Full => CapsuleBtn {
            debug_id: Some(selector),
            icon: Some(IconName::ExternalLink),
            label: Some(t_args(
                "manage.stores.open_store",
                &[("store", store.as_str())],
            )),
            on_click: Some(Box::new(move |_, _, cx| open_store(cx))),
            ..CapsuleBtn::new(open_id, CapsuleBtnVariant::Outline)
        }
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
    let c = UiColors::of(cx);
    let (dot, fg, bg, border) = match tone {
        StatusTone::Connected => (
            c.success,
            c.success_fg,
            c.success.opacity(0.16),
            c.success.opacity(0.45),
        ),
        StatusTone::Local => (
            c.info,
            irori_ui::style::legible(
                c.info,
                &[c.bg, c.secondary],
                irori_ui::style::TEXT_CONTRAST,
                cx,
            ),
            c.info.opacity(0.16),
            c.info.opacity(0.45),
        ),
        StatusTone::Warning => (
            c.warning,
            c.warn_fg,
            c.warning.opacity(0.16),
            c.warning.opacity(0.45),
        ),
        StatusTone::Muted => (c.muted, c.muted, c.muted_bg.opacity(0.55), c.hairline),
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

/// Whether a store is opt-in (turned on or off rather than shown or hidden).
pub(super) fn store_is_opt_in(runner: Runner) -> bool {
    matches!(
        runner,
        Runner::Zoom
            | Runner::Itch
            | Runner::GameJolt
            | Runner::Xbox
            | Runner::Psn
            | Runner::BattleNet
    )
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
                Err(e) => {
                    let store = irori_ui::i18n::runner_name(&Runner::Steam);
                    notify_error(
                        t_args(
                            "manage.accounts.refresh_failed",
                            &[("store", store.as_str())],
                        ),
                        &e,
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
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

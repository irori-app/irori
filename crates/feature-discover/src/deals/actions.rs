//! In-app action execution and compact action buttons for `Stores -> Deals`
//! cards, comparison rows, and free giveaways.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, Entity, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_extras::discounts::{CatalogProduct, FreeGame};
use irori_services_discover::DiscoverServiceExt as _;
use irori_services_discover::{DealAction, OwnedLibraryIndex};
use irori_ui::components::{CapsuleBtnVariant, Pill, PillTone};
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, hooks, models, navigate};

use crate::common::{cap_btn, cap_btn_xs, notify_info};

use super::sections::mono_xs;
use super::{display_money, open_external_url};

/// Resolve the primary action for a [`CatalogProduct`] against the user's live
/// library, running statuses, and itch.io sign-in state.
pub(super) fn deal_action_for(
    p: &CatalogProduct,
    eff_steam_id: Option<&str>,
    owned: &OwnedLibraryIndex,
    cx: &App,
) -> DealAction {
    let itch_signed_in = backend(cx).itch_discover_signed_in();
    owned.resolve_product_action(p, eff_steam_id, itch_signed_in, |id| {
        models(cx).statuses.read(cx).is_playing(id)
    })
}

/// Resolve the primary action for a [`FreeGame`] against the user's library.
pub(super) fn free_action_for(g: &FreeGame, owned: &OwnedLibraryIndex, cx: &App) -> DealAction {
    owned.resolve_free_game_action(g, |id| models(cx).statuses.read(cx).is_playing(id))
}

/// Whether `action` runs inside Irori rather than opening an external browser.
pub(super) fn is_in_app_action(action: &DealAction) -> bool {
    !matches!(action, DealAction::OpenInBrowser { .. })
}

/// Icon and localized label for `action`.
pub(super) fn action_button_meta(action: &DealAction) -> (IconName, SharedString) {
    match action {
        DealAction::Stop(_) => (IconName::CircleStop, t("manage.deals.action.stop")),
        DealAction::Play(_) => (IconName::Play, t("manage.deals.action.play")),
        DealAction::InstallOwned(_) | DealAction::InstallFreeItch { .. } => {
            (IconName::Download, t("manage.deals.action.install"))
        }
        DealAction::OpenInLibrary(_) => (IconName::Gamepad2, t("manage.deals.action.open_library")),
        DealAction::OpenInBrowser { is_free: true, .. } => {
            (IconName::ExternalLink, t("manage.deals.action.get_free"))
        }
        DealAction::OpenInBrowser { is_free: false, .. } => {
            (IconName::ExternalLink, t("manage.deals.buy_btn"))
        }
    }
}

/// Execute `action` on Desktop, tracking pending free itch.io registrations so
/// duplicate clicks are ignored and failures fall back cleanly to the browser.
pub(super) fn execute_deal_action(
    action: DealAction,
    pending_itch: Entity<HashSet<u64>>,
    window: &mut Window,
    cx: &mut App,
) {
    match action {
        DealAction::Play(id) => hooks::play_game(id, window, cx),
        DealAction::Stop(id) => {
            let b = backend(cx);
            let task = irori_ui::run(cx, async move { b.stop(&id).await });
            window
                .spawn(cx, async move |_cx| {
                    if let Err(e) = task.await {
                        tracing::warn!("stopping game from deals: {e:#}");
                    }
                })
                .detach();
        }
        DealAction::InstallOwned(id) => hooks::install_game(id, window, cx),
        DealAction::OpenInLibrary(id) => navigate(Route::Game(id), cx),
        DealAction::InstallFreeItch {
            game_id,
            fallback_url,
            ..
        } => {
            let inserted = pending_itch.update(cx, |set, cx| {
                let added = set.insert(game_id);
                if added {
                    cx.notify();
                }
                added
            });
            if !inserted {
                return;
            }
            let b = backend(cx);
            let task = irori_ui::run(
                cx,
                async move { b.prepare_free_itch_install(game_id).await },
            );
            window
                .spawn(cx, async move |cx| {
                    let result = task.await;
                    if let Err(e) = cx.update(|window, cx| {
                        pending_itch.update(cx, |set, cx| {
                            set.remove(&game_id);
                            cx.notify();
                        });
                        match result {
                            Ok(id) => hooks::install_game(id, window, cx),
                            Err(e) => {
                                tracing::warn!(
                                    game_id,
                                    "free itch.io direct install unavailable, falling back to browser: {e:#}"
                                );
                                notify_info(t("manage.deals.itch_install_fallback"), window, cx);
                                open_external_url(&fallback_url, cx);
                            }
                        }
                    }) {
                        tracing::debug!(
                            game_id,
                            ?e,
                            "window dropped before free itch install completed"
                        );
                    }
                })
                .detach();
        }
        DealAction::OpenInBrowser { url, .. } => open_external_url(&url, cx),
    }
}

/// Compact in-app action pill shown inside a deal card footer when the game is
/// owned or directly installable for free from itch.io.
pub(super) fn render_card_action_pill(
    id_suffix: &str,
    action: DealAction,
    pending_itch: Entity<HashSet<u64>>,
    cx: &App,
) -> Option<AnyElement> {
    if !is_in_app_action(&action) {
        return None;
    }
    let busy = matches!(action, DealAction::InstallFreeItch { game_id, .. } if pending_itch.read(cx).contains(&game_id));
    let (icon, label) = action_button_meta(&action);
    let variant = match action {
        DealAction::Play(_) | DealAction::InstallOwned(_) | DealAction::InstallFreeItch { .. } => {
            CapsuleBtnVariant::Primary
        }
        DealAction::Stop(_) | DealAction::OpenInLibrary(_) | DealAction::OpenInBrowser { .. } => {
            CapsuleBtnVariant::Outline
        }
    };
    let sel = format!("deal-action-{id_suffix}");
    let mut btn = cap_btn_xs(
        ElementId::Name(sel.clone().into()),
        variant,
        Some(icon),
        label,
        move |_, window, cx| {
            cx.stop_propagation();
            execute_deal_action(action.clone(), pending_itch.clone(), window, cx);
        },
    );
    btn.disabled = busy;
    btn.debug_id = Some(sel.into());
    Some(btn.into_any_element())
}

/// Primary CTA (plus optional secondary library or store link) for the best
/// offer card in the Comparison modal.
pub(super) fn render_primary_offer_actions(
    action: DealAction,
    fallback_store_url: String,
    pending_itch: Entity<HashSet<u64>>,
    cx: &App,
) -> AnyElement {
    let busy = matches!(action, DealAction::InstallFreeItch { game_id, .. } if pending_itch.read(cx).contains(&game_id));
    let (icon, label) = action_button_meta(&action);
    let secondary: Option<AnyElement> = match &action {
        DealAction::Play(id) | DealAction::Stop(id) | DealAction::InstallOwned(id) => {
            let gid = id.clone();
            let mut open_btn = cap_btn(
                "deals-open-library",
                CapsuleBtnVariant::Ghost,
                Some(IconName::Gamepad2),
                t("manage.deals.action.open_library"),
                move |_, _, cx| navigate(Route::Game(gid.clone()), cx),
            );
            open_btn.debug_id = Some("deals-open-library".into());
            Some(open_btn.into_any_element())
        }
        DealAction::InstallFreeItch { fallback_url, .. } if !fallback_url.is_empty() => {
            let url = fallback_url.clone();
            let mut ext_btn = cap_btn(
                "deals-open-store-ext",
                CapsuleBtnVariant::Ghost,
                Some(IconName::ExternalLink),
                t("manage.deals.action.open_store"),
                move |_, _, cx| open_external_url(&url, cx),
            );
            ext_btn.debug_id = Some("deals-open-store-ext".into());
            Some(ext_btn.into_any_element())
        }
        DealAction::OpenInLibrary(_) if !fallback_store_url.is_empty() => {
            let url = fallback_store_url;
            Some(
                cap_btn(
                    "deals-open-store-ext",
                    CapsuleBtnVariant::Ghost,
                    Some(IconName::ExternalLink),
                    t("manage.deals.action.open_store"),
                    move |_, _, cx| open_external_url(&url, cx),
                )
                .into_any_element(),
            )
        }
        _ => None,
    };

    let mut primary = cap_btn(
        "deals-buy-best",
        CapsuleBtnVariant::Primary,
        Some(icon),
        label,
        move |_, window, cx| {
            execute_deal_action(action.clone(), pending_itch.clone(), window, cx);
        },
    );
    primary.disabled = busy;
    primary.debug_id = Some("deals-buy-best".into());

    h_flex()
        .gap_1p5()
        .items_center()
        .flex_shrink_0()
        .children(secondary)
        .child(primary)
        .into_any_element()
}

/// Trailing indicator icon for secondary store rows in the Comparison modal.
pub(super) fn alt_offer_trailing_icon(action: &DealAction, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let (icon, color) = match action {
        DealAction::Play(_) => (IconName::Play, c.success),
        DealAction::Stop(_) => (IconName::CircleStop, c.warning),
        DealAction::InstallOwned(_) | DealAction::InstallFreeItch { .. } => {
            (IconName::Download, c.primary)
        }
        DealAction::OpenInLibrary(_) => (IconName::Gamepad2, c.success),
        DealAction::OpenInBrowser { .. } => (IconName::ExternalLink, c.muted),
    };
    Icon::new(icon)
        .xsmall()
        .text_color(color)
        .into_any_element()
}

/// Tonal external-link button used by Bundles cards.
pub(super) fn tonal_link_button(
    id: ElementId,
    tone: Hsla,
    label: SharedString,
    small: bool,
    cx: &App,
) -> Button {
    let t_theme = cx.theme();
    let fg = legible(
        tone,
        &[t_theme.background, t_theme.secondary, t_theme.popover],
        TEXT_CONTRAST,
        cx,
    );
    let v = ButtonCustomVariant::new(cx)
        .color(tone.opacity(0.16))
        .foreground(fg)
        .hover(tone.opacity(0.24))
        .active(tone.opacity(0.30))
        .shadow(false);
    let b = Button::new(id)
        .rounded_full()
        .custom(v)
        .border_1()
        .border_color(tone.opacity(if small { 0.55 } else { 0.45 }))
        .icon(IconName::ExternalLink)
        .label(label);
    if small { b.small() } else { b.xsmall() }
}

/// Formatted price group for a deal card, showing a `"Free"` tonal pill when free.
pub(super) fn render_price_group(p: &CatalogProduct, div_cur: Option<String>, cx: &App) -> Div {
    let c = UiColors::of(cx);
    if p.is_free {
        return h_flex()
            .gap_1p5()
            .items_baseline()
            .flex_shrink_0()
            .child(Pill::tonal(t("manage.deals.free_price"), PillTone::Success));
    }
    let mono = cx.theme().mono_font_family.clone();
    let final_txt = display_money(p.price.final_money.as_ref(), &p.price.r#final);
    let base_txt = (!p.price.base.is_empty() || p.price.base_money.is_some())
        .then(|| display_money(p.price.base_money.as_ref(), &p.price.base))
        .filter(|s| !s.is_empty());
    h_flex()
        .gap_1p5()
        .items_baseline()
        .flex_shrink_0()
        .when_some(base_txt, |r, b| {
            r.child(mono_xs(b, cx).line_through().text_color(c.muted))
        })
        .child(
            div()
                .font_family(mono)
                .text_sm()
                .font_bold()
                .child(final_txt),
        )
        .when_some(div_cur, |r, cur| r.child(Pill::neutral(cur.into())))
}

/// Action button for a Free tab card: Play / Install / Open in library when
/// already owned, otherwise Claim in the browser.
pub(super) fn render_free_action_button(
    g: &FreeGame,
    action: DealAction,
    accent: Hsla,
    pending_itch: Entity<HashSet<u64>>,
    cx: &App,
) -> AnyElement {
    let t_theme = cx.theme();
    let tone = if is_in_app_action(&action) {
        UiColors::of(cx).primary
    } else {
        accent
    };
    let fg = legible(
        tone,
        &[t_theme.background, t_theme.secondary, t_theme.popover],
        TEXT_CONTRAST,
        cx,
    );
    let v = ButtonCustomVariant::new(cx)
        .color(tone.opacity(0.16))
        .foreground(fg)
        .hover(tone.opacity(0.24))
        .active(tone.opacity(0.30))
        .shadow(false);
    let (icon, label) = if is_in_app_action(&action) {
        action_button_meta(&action)
    } else {
        (IconName::ExternalLink, t("manage.deals.free.claim"))
    };
    let sel = format!("free-claim-{}", g.id);
    div()
        .flex_shrink_0()
        .child(
            Button::new(ElementId::Name(sel.clone().into()))
                .rounded_full()
                .custom(v)
                .border_1()
                .border_color(tone.opacity(0.55))
                .icon(icon)
                .label(label)
                .small()
                .debug_selector(move || sel.clone())
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    execute_deal_action(action.clone(), pending_itch.clone(), w, cx);
                }),
        )
        .into_any_element()
}

//! Secondary catalog layouts for `Stores -> Recomp`: wide banner cards and
//! compact horizontal list rows.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t;
use irori_ui::surface::hairline_color;

use crate::common::card;

use super::actions::{action_button, status_indicator, toggle_recomp_favorite};
use super::cards::{card_context_menu, card_tags_row, cover_box, render_art_or_monogram};
use super::detail::open_detail_dialog;
use super::query::{StoreSnapshot, original_game_subtitle, truncate_ellipsis};
use super::{DisplayGroup, format_stars};

/// Wide banner card used in the secondary Wide view.
pub(crate) fn render_wide_card(
    group: &DisplayGroup,
    origin_label: Option<String>,
    snap: &StoreSnapshot,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let entry = &group.primary;
    let state = snap.resolve_group(group);
    let (muted, muted_bg, primary, warning, radius) = {
        let theme = cx.theme();
        (
            theme.muted_foreground,
            theme.muted,
            theme.primary,
            theme.warning,
            theme.radius,
        )
    };
    let hairline = hairline_color(cx);
    let art_url = entry
        .hero
        .as_deref()
        .or(entry.cover.as_deref())
        .or(entry.icon.as_deref());
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let alt_count = group.alternatives.len();
    let blurb = original_game_subtitle(&group.title, entry)
        .map(|s| SharedString::from(s.to_owned()))
        .or_else(|| {
            entry
                .best_blurb()
                .map(|s| SharedString::from(truncate_ellipsis(s, 130).0))
        });
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let detail_copy = state.detected_copy.cloned();
    let fav_id = entry.id.clone();
    let fav_icon = if state.is_favorite {
        Icon::new(IconName::StarFill).text_color(warning)
    } else {
        Icon::new(IconName::Star).text_color(muted)
    };
    let fav_tip = if state.is_favorite {
        t("manage.recomps.action.unfavorite")
    } else {
        t("manage.recomps.action.favorite")
    };
    let menu_fn = card_context_menu(group, &origin_label, state);
    let card_selector = format!("recomp-card-{}", entry.id);

    card(cx)
        .id(ElementId::Name(card_selector.clone().into()))
        .debug_selector(move || card_selector.clone())
        .h(rems(19.5))
        .overflow_hidden()
        .p_3p5()
        .gap_2p5()
        .cursor_pointer()
        .hover(move |s| s.border_color(primary.opacity(0.55)))
        .on_click(move |_, window, cx| {
            open_detail_dialog(
                detail_group.clone(),
                detail_origin.clone(),
                detail_copy.clone(),
                window,
                cx,
            );
        })
        .child(
            div()
                .w_full()
                .h(rems(8.5))
                .rounded(radius)
                .overflow_hidden()
                .bg(muted_bg)
                .border_1()
                .border_color(hairline)
                .child(render_art_or_monogram(
                    art_url,
                    &entry.name,
                    rems(18.),
                    true,
                    window,
                    cx,
                )),
        )
        .child(
            div()
                .text_base()
                .font_semibold()
                .truncate()
                .child(SharedString::from(group.title.clone())),
        )
        .child(card_tags_row(entry, origin_label, alt_count, cx))
        .child(
            div()
                .flex_1()
                .w_full()
                .overflow_hidden()
                .text_xs()
                .text_color(muted)
                .line_clamp(2)
                .when_some(blurb, |el, text| el.child(text)),
        )
        .child(
            h_flex()
                .pt_2()
                .border_t_1()
                .border_color(hairline)
                .items_center()
                .gap_2()
                .child(status_indicator(entry, state, cx))
                .when_some(stars, |row, s| {
                    row.child(div().text_xs().text_color(muted).child(s))
                })
                .child(div().flex_1())
                .child(
                    Button::new(ElementId::Name(format!("wide-fav-{}", entry.id).into()))
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded_full()
                        .icon(fav_icon)
                        .tooltip(fav_tip.clone())
                        .accessibility_label(fav_tip)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            toggle_recomp_favorite(fav_id.clone(), cx);
                        }),
                )
                .child(action_button(state, "grid", false)),
        )
        .context_menu(menu_fn)
        .into_any_element()
}

/// Compact horizontal row used in List mode.
pub(crate) fn render_list_row(
    group: &DisplayGroup,
    origin_label: Option<String>,
    snap: &StoreSnapshot,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let entry = &group.primary;
    let state = snap.resolve_group(group);
    let (muted, card_bg, primary, warning, radius_lg) = {
        let theme = cx.theme();
        (
            theme.muted_foreground,
            theme.secondary,
            theme.primary,
            theme.warning,
            theme.radius_lg,
        )
    };
    let hairline = hairline_color(cx);
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let alt_count = group.alternatives.len();
    let blurb = entry
        .best_blurb()
        .map(|s| SharedString::from(truncate_ellipsis(s, 120).0));
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let detail_copy = state.detected_copy.cloned();
    let fav_id = entry.id.clone();
    let fav_icon = if state.is_favorite {
        Icon::new(IconName::StarFill).text_color(warning)
    } else {
        Icon::new(IconName::Star).text_color(muted)
    };
    let fav_tip = if state.is_favorite {
        t("manage.recomps.action.unfavorite")
    } else {
        t("manage.recomps.action.favorite")
    };
    let menu_fn = card_context_menu(group, &origin_label, state);

    h_flex()
        .id(ElementId::Name(format!("recomp-row-{}", entry.id).into()))
        .w_full()
        .h(rems(5.6))
        .overflow_hidden()
        .px_3p5()
        .py_2p5()
        .gap_3()
        .items_center()
        .rounded(radius_lg)
        .border_1()
        .border_color(hairline)
        .bg(card_bg)
        .cursor_pointer()
        .hover(move |s| s.border_color(primary.opacity(0.55)))
        .on_click(move |_, window, cx| {
            open_detail_dialog(
                detail_group.clone(),
                detail_origin.clone(),
                detail_copy.clone(),
                window,
                cx,
            );
        })
        .child(cover_box(entry, rems(3.), rems(4.), window, cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .truncate()
                                .child(SharedString::from(group.title.clone())),
                        )
                        .child(card_tags_row(entry, origin_label, alt_count, cx))
                        .child(status_indicator(entry, state, cx)),
                )
                .when_some(blurb, |col, text| {
                    col.child(div().text_xs().text_color(muted).truncate().child(text))
                }),
        )
        .when_some(stars, |row, s| {
            row.child(div().text_xs().text_color(muted).child(s))
        })
        .child(
            Button::new(ElementId::Name(format!("list-fav-{}", entry.id).into()))
                .ghost()
                .xsmall()
                .compact()
                .rounded_full()
                .icon(fav_icon)
                .tooltip(fav_tip.clone())
                .accessibility_label(fav_tip)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    toggle_recomp_favorite(fav_id.clone(), cx);
                }),
        )
        .child(action_button(state, "list", false))
        .context_menu(menu_fn)
        .into_any_element()
}

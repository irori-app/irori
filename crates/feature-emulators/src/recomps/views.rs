//! Secondary catalog layouts for `Stores -> Recomp`: wide banner cards and
//! compact horizontal list rows.

use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use crate::common::{card, muted_xs, title_sm};

use super::actions::{inline_fav_button, recomp_cta_button, status_indicator};
use super::cards::{
    card_context_menu, card_tags_row, cover_box, detail_click_handler, render_art_or_monogram,
};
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
    let c = UiColors::of(cx);
    let art_url = entry
        .hero
        .as_deref()
        .or(entry.cover.as_deref())
        .or(entry.icon.as_deref());
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let blurb = original_game_subtitle(&group.title, entry)
        .map(|s| SharedString::from(s.to_owned()))
        .or_else(|| {
            entry
                .best_blurb()
                .map(|s| SharedString::from(truncate_ellipsis(s, 130).0))
        });
    let on_click = detail_click_handler(group, &origin_label, state.detected_copy);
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
        .hover(move |s| s.border_color(c.primary.opacity(0.55)))
        .on_click(on_click)
        .child(
            div()
                .w_full()
                .h(rems(8.5))
                .rounded(cx.theme().radius)
                .overflow_hidden()
                .bg(c.muted_bg)
                .border_1()
                .border_color(c.hairline)
                .child(render_art_or_monogram(
                    art_url,
                    &entry.name,
                    rems(18.),
                    480,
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
        .child(card_tags_row(
            entry,
            origin_label,
            group.alternatives.len(),
            cx,
        ))
        .child(
            div()
                .flex_1()
                .w_full()
                .overflow_hidden()
                .text_xs()
                .text_color(c.muted)
                .line_clamp(2)
                .when_some(blurb, |el, text| el.child(text)),
        )
        .child(
            h_flex()
                .pt_2()
                .border_t_1()
                .border_color(c.hairline)
                .items_center()
                .gap_2()
                .child(status_indicator(entry, state, cx))
                .when_some(stars, |row, s| row.child(muted_xs(s, cx)))
                .child(div().flex_1())
                .child(inline_fav_button(
                    ElementId::Name(format!("wide-fav-{}", entry.id).into()),
                    entry.id.clone(),
                    state.is_favorite,
                    false,
                    true,
                    cx,
                ))
                .child(recomp_cta_button(state, "grid", false, false, false)),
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
    let c = UiColors::of(cx);
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let blurb = entry
        .best_blurb()
        .map(|s| SharedString::from(truncate_ellipsis(s, 120).0));
    let on_click = detail_click_handler(group, &origin_label, state.detected_copy);
    let menu_fn = card_context_menu(group, &origin_label, state);

    surface_box(cx)
        .flex()
        .flex_row()
        .id(ElementId::Name(format!("recomp-row-{}", entry.id).into()))
        .w_full()
        .h(rems(5.6))
        .overflow_hidden()
        .px_3p5()
        .py_2p5()
        .gap_3()
        .items_center()
        .cursor_pointer()
        .hover(move |s| s.border_color(c.primary.opacity(0.55)))
        .on_click(on_click)
        .child(cover_box(
            entry,
            rems(3.),
            rems(4.),
            false,
            cx.theme().radius,
            window,
            cx,
        ))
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
                        .child(title_sm(group.title.clone()))
                        .child(card_tags_row(
                            entry,
                            origin_label,
                            group.alternatives.len(),
                            cx,
                        ))
                        .child(status_indicator(entry, state, cx)),
                )
                .when_some(blurb, |col, text| col.child(muted_xs(text, cx).truncate())),
        )
        .when_some(stars, |row, s| row.child(muted_xs(s, cx)))
        .child(inline_fav_button(
            ElementId::Name(format!("list-fav-{}", entry.id).into()),
            entry.id.clone(),
            state.is_favorite,
            false,
            true,
            cx,
        ))
        .child(recomp_cta_button(state, "list", false, false, false))
        .context_menu(menu_fn)
        .into_any_element()
}

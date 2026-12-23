//! Full-bleed widescreen hero cards for the top showcase of `Stores -> Recomp`.

use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems, rgb, rgba,
};
use irori_ui::store_ports::recomp::CatalogEntry;
use irori_ui::theme::UiColors;

use crate::common::row_between;

use super::actions::{DisplayGroup, recomp_cta_button};
use super::cards::{
    card_context_menu, dark_overlay_pill, detail_click_handler, overlay_copy_pill,
    overlay_fav_button, render_art_or_monogram, v_scrim,
};
use super::format_stars;
use super::query::{ShowcaseKind, StoreSnapshot, original_game_subtitle, short_origin_label};

fn hero_subtitle(
    group: &DisplayGroup,
    short_origin: Option<&str>,
    entry: &CatalogEntry,
) -> Option<SharedString> {
    let mut parts: Vec<String> = Vec::with_capacity(3);
    if let Some(orig) = short_origin {
        parts.push(orig.to_owned());
    }
    for raw in entry.tags.iter().chain(entry.features.iter()) {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.len() > 24
            || parts.iter().any(|p| p.eq_ignore_ascii_case(trimmed))
        {
            continue;
        }
        parts.push(trimmed.to_owned());
        if parts.len() >= 3 {
            break;
        }
    }
    if parts.len() <= 1
        && let Some(game) = original_game_subtitle(&group.title, entry)
    {
        parts.push(game.to_owned());
    }
    (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")))
}

pub(crate) struct HeroCardCtx<'a> {
    pub group: &'a DisplayGroup,
    pub origin_label: Option<String>,
    pub showcase_kind: ShowcaseKind,
    pub snap: &'a StoreSnapshot,
    pub is_hovered: bool,
}

/// Full-bleed widescreen hero card rendered in the top showcase strip.
pub(crate) fn render_hero_card(
    ctx: HeroCardCtx<'_>,
    on_hover: impl Fn(&bool, &mut Window, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let HeroCardCtx {
        group,
        origin_label,
        showcase_kind,
        snap,
        is_hovered,
    } = ctx;
    let entry = &group.primary;
    let state = snap.resolve_group(group);
    let c = UiColors::of(cx);
    let short_orig = short_origin_label(entry.origin.as_deref(), origin_label.as_deref());
    let sub = hero_subtitle(group, short_orig.as_deref(), entry);
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let art_url = entry
        .hero
        .as_deref()
        .or(entry.cover.as_deref())
        .or(entry.icon.as_deref());

    let left_pill: Option<AnyElement> = if showcase_kind == ShowcaseKind::Compatible
        && let Some(copy) = state.detected_copy
    {
        Some(overlay_copy_pill("feat-copy", &entry.id, copy, c.success))
    } else {
        short_orig.map(|orig| dark_overlay_pill(orig).px_2p5().into_any_element())
    };

    let show_fav = state.is_favorite || is_hovered;
    let on_click = detail_click_handler(group, &origin_label, state.detected_copy);
    let menu_fn = card_context_menu(group, &origin_label, state);
    let feat_sel = format!("recomp-feat-{}", entry.id);

    div()
        .id(ElementId::Name(feat_sel.clone().into()))
        .debug_selector(move || feat_sel.clone())
        .relative()
        .w_full()
        .h(rems(11.4))
        .rounded(cx.theme().radius_lg)
        .overflow_hidden()
        .bg(c.muted_bg)
        .border_1()
        .border_color(if is_hovered {
            c.primary.opacity(0.65)
        } else {
            c.hairline
        })
        .cursor_pointer()
        .on_hover(on_hover)
        .on_click(on_click)
        .child(render_art_or_monogram(
            art_url,
            &entry.name,
            rems(28.),
            720,
            true,
            window,
            cx,
        ))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(rems(3.5))
                .bg(v_scrim(rgba(0x0a0c1060), rgba(0x0a0c1000))),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(rems(7.8))
                .bg(v_scrim(rgba(0x0a0c1000), rgba(0x0a0c10f2))),
        )
        .child(
            h_flex()
                .absolute()
                .top_2p5()
                .left_2p5()
                .right_2p5()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().children(left_pill))
                .children(show_fav.then(|| {
                    overlay_fav_button("feat-fav", &entry.id, state.is_favorite, 1.65, c.warning)
                })),
        )
        .child(
            v_flex()
                .absolute()
                .left_3()
                .right_3()
                .bottom_3()
                .gap_2()
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .text_color(rgb(0xf8fafc))
                                .truncate()
                                .child(SharedString::from(group.title.clone())),
                        )
                        .when_some(sub, |col, text| {
                            col.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xcbd5e1))
                                    .truncate()
                                    .child(text),
                            )
                        }),
                )
                .child(
                    row_between()
                        .gap_2()
                        .child(recomp_cta_button(state, "feat", true, false, true))
                        .when_some(stars, |row, s| {
                            row.child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(rgb(0xfde68a))
                                    .child(s),
                            )
                        }),
                ),
        )
        .context_menu(menu_fn)
        .into_any_element()
}

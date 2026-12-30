//! Native controls shared by desktop library regions.
use crate::host::GameInfo;
use crate::host::hooks::addons::card as renderer;
use crate::host::pack_theme::library::LIMIT;
use crate::host::pack_theme::scenes::{Legend, Region, Style, templates::Slot};
use crate::host::settings::CoverShape;
use crate::host::{
    i18n::t,
    nav::{Route, navigate},
    style::KeyboardFocusable as _,
};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
    component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex},
    div,
    prelude::FluentBuilder as _,
    rems,
};
use std::sync::Arc;
fn link(id: SharedString, game: &GameInfo, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let target = game.id();
    let hover = cx.theme().primary.opacity(0.12);
    div()
        .id(id)
        .keyboard_focusable(cx)
        .cursor_pointer()
        .rounded_lg()
        .overflow_hidden()
        .role(gpui_kit::Role::Button)
        .aria_label(format!(
            "{} · {}",
            t("library.command.open_page"),
            game.title
        ))
        .hover(move |el| el.bg(hover))
        .on_click(move |_, _, cx| navigate(Route::Game(target.clone()), cx))
}
pub fn feature(
    id: &str,
    g: &Arc<GameInfo>,
    region: Region,
    s: Style,
    w: f32,
    h: f32,
    cx: &App,
) -> AnyElement {
    let slot = if region == Region::Details {
        Slot::Details
    } else {
        Slot::Feature
    };
    if let Some(view) = super::images::instance(
        id,
        if region == Region::Details {
            "details"
        } else {
            "feature"
        },
        g,
        (w, h),
        true,
        cx,
    )
    .or_else(|| renderer(cx).and_then(|f| f(g, slot, (w, h), (false, false), None, cx)))
    {
        return link(format!("board-{id}").into(), g, cx)
            .size_full()
            .child(view)
            .into_any_element();
    }
    let side = region == Region::Details && h > 13. && w < h * 1.15;
    let shape = s
        .picture
        .unwrap_or_default()
        .resolve(if region == Region::Feature {
            CoverShape::Banner
        } else {
            CoverShape::Portrait
        });
    let image_w = if side {
        (w - 1.5).max(1.).min(h * 0.52 / shape.ratio())
    } else {
        (w * 0.44).min((h - 1.) / shape.ratio())
    };
    let cover = crate::host::components::GameCover::new(g.clone())
        .desktop(
            if region == Region::Feature {
                "feature"
            } else {
                "details"
            },
            cx,
        )
        .width(rems(image_w))
        .shape(shape);
    let labels = v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .overflow_hidden()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().primary)
                .child(scenes_title(region)),
        )
        .child(
            div()
                .text_lg()
                .font_semibold()
                .truncate()
                .child(g.title.clone()),
        )
        .children(g.developer.clone().map(|v| {
            div()
                .text_sm()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(v)
        }))
        .when(h > 10., |d| {
            d.children(g.description.as_ref().map(|v| {
                div()
                    .text_sm()
                    .max_w(rems(44.))
                    .child(v.chars().take(220).collect::<String>())
            }))
        });
    link(format!("board-{id}").into(), g, cx)
        .size_full()
        .flex()
        .gap_3()
        .p_2()
        .px_3()
        .items_center()
        .when(side, |d| d.flex_col())
        .bg(cx.theme().primary.opacity(0.065))
        .child(div().flex_shrink_0().child(cover))
        .child(labels)
        .into_any_element()
}
fn scenes_title(r: Region) -> SharedString {
    crate::host::pack_theme::studio_art::region_title(r)
}

pub fn strip(
    id: &str,
    r: Region,
    s: Style,
    games: &[Arc<GameInfo>],
    w: f32,
    h: f32,
    cx: &App,
) -> AnyElement {
    let shape = s.picture.unwrap_or_default().resolve(CoverShape::Banner);
    let legend = s.legend.unwrap_or_default();
    let th = if legend == Legend::Hidden || legend == Legend::Overlay {
        0.
    } else {
        1.4
    };
    let width = ((h - 2. - th).max(1.) / shape.ratio())
        .min(w.max(1.))
        .min(22.);
    let mut rail = h_flex()
        .id(SharedString::from(format!("shelf-{id}")))
        .min_h_0()
        .gap_2()
        .w_full()
        .overflow_x_scroll();
    for g in games.iter().take(LIMIT) {
        if let Some(view) = super::images::instance(id, "shelf", g, (width, h - 2.), false, cx)
            .or_else(|| {
                renderer(cx)
                    .and_then(|f| f(g, Slot::Shelf, (width, h - 2.), (false, false), None, cx))
            })
        {
            rail = rail.child(
                link(format!("shelf-{id}-{}", g.id().key()).into(), g, cx)
                    .flex_shrink_0()
                    .w(rems(width))
                    .h(rems(h - 2.))
                    .child(view),
            );
            continue;
        }
        let caption = div().truncate().w_full().text_sm().child(g.title.clone());
        let card = link(format!("shelf-{id}-{}", g.id().key()).into(), g, cx)
            .relative()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(legend == Legend::Above, |d| d.flex_col_reverse())
            .w(rems(width))
            .child(
                crate::host::components::GameCover::new(g.clone())
                    .desktop("shelf", cx)
                    .width(rems(width))
                    .shape(shape),
            )
            .when(
                legend != Legend::Hidden && g.wide_cover_art().is_some(),
                |d| {
                    d.child(caption.when(legend == Legend::Overlay, |v| {
                        v.absolute()
                            .bottom_0()
                            .bg(cx.theme().background.opacity(0.88))
                    }))
                },
            );
        rail = rail.child(card);
    }
    v_flex()
        .size_full()
        .px_3()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .truncate()
                .child(scenes_title(r)),
        )
        .child(rail)
        .into_any_element()
}

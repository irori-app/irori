//! A bounded row of text-only spines and one media stage. Sizes use rem.
//! Only the selected title requests images after the shared hero settles.

use std::time::Duration;

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, ClickEvent, Context, Div, ElementId,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::art::{cached_aspect, physical_art_for_game};
use irori_ui::components::{art_img, physical_width};
use irori_ui::motion::enter_curve;
use irori_ui::style::reduce_motion;

use super::{Action, Colors, Host, Metrics, index};
use crate::theme::{CoverShape, cover_aspect::system_default_cover_ratio};

#[derive(Clone, Copy)]
struct Stage {
    height: f32,
    pitch: f32,
    slots: usize,
    media: f32,
    motion: bool,
}

impl Stage {
    fn new(m: Metrics, motion: bool) -> Self {
        let room = (m.width - 2.0 * m.gutter).max(1.0);
        let height = (m.area() - if m.compact { 8.0 } else { 11.0 }).clamp(4.0, 42.0);
        let media = (room * 0.41).min(height * 1.20);
        let spines = (room - media - 0.8).max(1.0);
        // Allocate a readable title width. Neighbours never decode artwork.
        let slots = (spines / (8.3 * m.size.max(0.90))).clamp(1.0, 8.0) as usize;
        Self {
            height,
            pitch: spines / slots as f32,
            slots,
            media,
            motion,
        }
    }
}

/// Only the selected case and its nearest neighbours are part of the tree.
fn lineup(col: usize, total: usize, stage: Stage) -> std::ops::Range<usize> {
    index::visible(col, total, stage.slots + 1)
}

fn box_ratio(game: &GameInfo, shape: CoverShape, cx: &gpui_kit::App) -> f32 {
    if shape != CoverShape::Auto {
        return shape.ratio();
    }
    game.cover_art()
        .and_then(|url| cached_aspect(url, cx))
        .filter(|r| r.is_finite() && (0.4..=2.2).contains(r))
        .or_else(|| game.system.as_deref().map(system_default_cover_ratio))
        .unwrap_or_else(|| CoverShape::Portrait.ratio())
}

fn hearth_spine<T: Host>(
    game: &GameInfo,
    (row, col): (usize, usize),
    stage: Stage,
    c: Colors,
    cx: &mut Context<T>,
) -> AnyElement {
    let width = stage.pitch.min(15.);
    let height = (width * 1.85).min(stage.height * 0.84);
    let large = height >= 8.;
    let palette = super::edition(c, &game.title);
    let id = game.id();
    let title = SharedString::from(game.title.clone());
    let strip = v_flex()
        .id(ElementId::Name(format!("hearth-spine-{row}-{col}").into()))
        .role(Role::Button)
        .aria_label(title.clone())
        .w(rems((width - 0.53).max(1.)))
        .h(rems(height))
        .flex_shrink_0()
        .overflow_hidden()
        .justify_between()
        .rounded(rems(0.38))
        .border_1()
        .border_color(c.border)
        .cursor_pointer()
        .relative()
        .child(
            div()
                .absolute()
                .left(rems(0.21))
                .top_0()
                .bottom_0()
                .w(rems(0.105))
                .bg(c.foreground.opacity(0.13)),
        )
        .bg(gpui_kit::linear_gradient(
            131.,
            gpui_kit::linear_color_stop(palette.top, 0.),
            gpui_kit::linear_color_stop(c.popover, 0.89),
        ))
        .text_color(c.foreground)
        .hover(move |d| d.border_color(c.ring).bg(c.muted))
        .when(large, |d| {
            d.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(c.foreground.opacity(0.12))
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .font_semibold()
                            .text_color(c.ring)
                            .child(format!("{:02}", col + 1)),
                    )
                    .children(super::paging::store(game, c)),
            )
        })
        .child(
            div()
                .w_full()
                .px_3()
                .when(large, |d| d.pb_1())
                .line_height(rems(1.29))
                .font_bold()
                .line_clamp(if large { 3 } else { 1 })
                .child(title),
        )
        .when(large, |d| {
            d.child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(c.border)
                    .bg(c.background.opacity(0.42))
                    .px_2()
                    .py_2()
                    .truncate()
                    .text_sm()
                    .text_color(c.muted_foreground)
                    .child(crate::text::store_name(game.runner())),
            )
        })
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            if crate::model::click_acts(event.click_count()) {
                this.act(
                    Action::Details {
                        row,
                        col,
                        id: id.clone(),
                        item: None,
                    },
                    window,
                    cx,
                );
            }
        }));
    div()
        .w(rems(width))
        .flex_shrink_0()
        .flex()
        .justify_center()
        .child(strip)
        .into_any_element()
}

/// A typographic jacket is also the stand-in while focus is moving. It
/// never asks for a second image and reserves the exact final cover bounds.
fn jacket(game: &GameInfo, w: f32, h: f32, c: Colors) -> AnyElement {
    let palette = super::edition(c, &game.title);
    let large = w >= 7.5 && h >= 9.0;
    let title = div()
        .min_w_0()
        .line_clamp(if large { 4 } else { 2 })
        .text_color(c.foreground)
        .font_bold()
        .when(large, |d| d.text_xl())
        .child(game.title.clone());
    v_flex()
        .size_full()
        .overflow_hidden()
        .justify_center()
        .relative()
        .when(large, |d| d.child(palette.print(&game.title)))
        .px_2()
        .when(large, |d| {
            d.p_4()
                .justify_between()
                .bg(gpui_kit::linear_gradient(
                    135.,
                    gpui_kit::linear_color_stop(palette.top, 0.),
                    gpui_kit::linear_color_stop(c.popover, 1.),
                ))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .children(super::paging::store(game, c))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .text_color(c.muted_foreground)
                                .child(crate::text::store_name(game.runner())),
                        ),
                )
        })
        .when(large && h > 12.0, |d| {
            d.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(irori_ui::surface::imprint(
                        &game.title,
                        (w * 0.34).min(h * 0.20),
                        c.ring.opacity(0.62),
                    )),
            )
        })
        .child(title)
        .when(large, |d| {
            d.child(div().w(rems(w * 0.32)).h(rems(0.16)).bg(c.ring))
        })
        .into_any_element()
}

fn hearth_case<T: Host>(
    host: &T,
    game: &GameInfo,
    stage: Stage,
    c: Colors,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let id = game.id();
    let width = stage.media;
    let height = stage.height;
    let active = window.is_window_active();
    let settled = active && host.settled(&id);
    if settled && let Some(preview) = host.preview(&id, width, height, c, cx) {
        return preview;
    }
    let shape = host.shape();
    let wide = if host.expand() {
        game.wide_cover_art().or_else(|| game.hero_art())
    } else {
        None
    };
    let ratio = wide.map_or_else(
        || box_ratio(game, shape, cx),
        |url| crate::theme::cover_aspect::wide_cover_ratio(cached_aspect(url, cx)),
    );
    let url = wide.or_else(|| shape.art_for_ratio(game, ratio, |u| cached_aspect(u, cx)));
    let medium = if settled && wide.is_none() && width >= 12.0 && height >= 8.0 {
        let size = (width * 0.6).min(height * 0.85);
        physical_art_for_game(game, physical_width(rems(size), window), cx).map(|media| {
            media
                .image_cache(host.cache())
                .absolute()
                .right_0()
                .bottom(rems((height - size) * 0.5))
                .size(rems(size))
                .object_fit(ObjectFit::Contain)
        })
    } else {
        None
    };
    let max_w = if medium.is_some() {
        width * 0.65
    } else {
        width
    };
    let w = max_w.min(height / ratio);
    let h = w * ratio;
    let x = (max_w - w) * 0.5;
    let cover = if settled {
        url.and_then(|u| art_img(u, physical_width(rems(w), window), false, cx))
    } else {
        url.and_then(|u| irori_ui::art::cached_thumbnail(u, cx))
            .and_then(|path| {
                host.cache()
                    .read(cx)
                    .decoded(&gpui_kit::Resource::Path(path))
            })
            .map(gpui_kit::img)
    };
    let focused = host.shelf_focused();
    let case = v_flex()
        .absolute()
        .left(rems(x))
        .bottom(rems((height - h) * 0.5))
        .w(rems(w))
        .h(rems(h))
        .justify_center()
        .rounded(c.radius)
        .overflow_hidden()
        .bg(c.popover)
        .border_2()
        .border_color(if focused { c.ring } else { c.border })
        .when(focused, |d| d.shadow_lg())
        .child(match cover {
            Some(art) => art
                .image_cache(host.cache())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => jacket(game, w, h, c),
        })
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(rems(0.2))
                .bg(c.primary),
        );
    let face = if settled && stage.motion {
        case.with_animation(
            ElementId::Name(format!("hearth-case-{}", id.key()).into()),
            Animation::new(Duration::from_millis(145)).with_easing(enter_curve()),
            |d, t| d.opacity(0.91 + 0.09 * t),
        )
        .into_any_element()
    } else {
        case.into_any_element()
    };
    div()
        .id("hearth-case")
        .role(Role::Button)
        .aria_label(SharedString::from(game.title.clone()))
        .when(focused, |d| d.aria_active_descendant())
        .flex_shrink_0()
        .relative()
        .w(rems(width))
        .h(rems(height))
        .cursor_pointer()
        .children(medium)
        .child(face)
        .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
            if crate::model::click_acts(e.click_count()) {
                this.act(Action::Case(id.clone()), window, cx);
            }
        }))
        .into_any_element()
}

pub(super) fn hearth_stage<T: Host>(
    host: &T,
    (row, col): (usize, usize),
    c: Colors,
    m: Metrics,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Div {
    let stage = Stage::new(m, window.is_window_active() && !reduce_motion(cx));
    let games = host.games(row);
    let visible = lineup(col, games.len(), stage);
    let mut books = Vec::with_capacity(visible.len());
    for ix in visible {
        let game = &games[ix];
        books.push(if ix == col {
            hearth_case(host, game, stage, c, window, cx)
        } else {
            hearth_spine(game, (row, ix), stage, c, cx)
        });
    }
    v_flex()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .justify_center()
        .child(
            h_flex()
                .h(rems(stage.height))
                .w_full()
                .px(rems(m.gutter))
                .items_end()
                .justify_center()
                .children(books),
        )
        .child(div().w_full().h(rems(0.15)).bg(gpui_kit::linear_gradient(
            90.,
            gpui_kit::linear_color_stop(c.primary, 0.),
            gpui_kit::linear_color_stop(c.border, 1.),
        )))
        .child(div().w_full().h(rems(0.46)).bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(c.popover.blend(c.primary.opacity(0.18)), 0.),
            gpui_kit::linear_color_stop(c.background, 1.),
        )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_is_bounded_even_on_a_superwide_display() {
        for (w, h) in [(40., 25.), (80., 50.), (120., 67.5), (240., 67.5)] {
            let m = Metrics::styled(w, h, crate::theme::CoverStyle::default());
            let s = Stage::new(m, false);
            assert!((1..=12).contains(&s.slots));
            let occupied = s.pitch * s.slots as f32 + s.media + 0.8;
            assert!(occupied <= w - 2. * m.gutter + 0.01);
            assert!(s.height + 0.62 < m.area());
            assert!(!s.motion);
        }
    }

    #[test]
    fn active_case_is_unique_and_visible_at_both_ends() {
        for (w, h) in [
            (32., 24.),
            (60., 37.5),
            (80., 50.),
            (160., 45.),
            (240., 67.5),
        ] {
            let m = Metrics::styled(w, h, crate::theme::CoverStyle::default());
            let stage = Stage::new(m, false);
            for n in [1, 2, 9, 27, 10_000] {
                for col in [0, n / 2, n - 1] {
                    let range = lineup(col, n, stage);
                    assert!(range.contains(&col));
                    assert!(range.end <= n && range.len() <= 9);
                    assert!(
                        stage.media + (range.len() - 1) as f32 * stage.pitch
                            <= w - 2. * m.gutter + 0.01
                    );
                }
            }
        }
    }
}

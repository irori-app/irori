//! Home's Compact layout, for small screens such as the Steam Deck's: the
//! shelves as chips along the top, the focused shelf as a list of titles,
//! and the focused game's cover and facts beside it. Up and Down run along
//! the list; Left and Right change the shelf. Only the rows near the view
//! are built.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, ClickEvent, Context, Div, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_core::{GameInfo, Runner};
use irori_ui::components::{art_img, art_img_cover, physical_width};
use irori_ui::models;
use irori_ui_bigpicture::animated_art::whole_art_fill;
use irori_ui_bigpicture::composition;

use super::ambient::{THEATER_TILE_OPACITY, theater_fade};
use super::home::{InfoStyle, spring_scroll_y};
use super::tile::{CoverSlot, wide_art_is_cut, wide_ratio};
use super::{BigPictureView, Colors};
use crate::layout::home::{LIST_ROW, SHELF_CHIPS};
use crate::layout::{Metrics, end_scroll, list_scroll};
use crate::theme::CoverShape;
/// `height / width` of `game`'s cover: wide art keeps its own shape.
fn own_ratio(game: &GameInfo, shape: CoverShape, cx: &App) -> f32 {
    match shape {
        CoverShape::Landscape => wide_ratio(game, cx),
        _ => shape.ratio(),
    }
}

/// Width, height and corners of a list row's thumbnail. Titles line up, so
/// wide art is as wide as the others and lower instead.
fn thumb_box(
    game: &GameInfo,
    shape: CoverShape,
    ratio: f32,
    c: Colors,
    cx: &App,
) -> (f32, f32, Pixels) {
    let height = LIST_ROW * 0.65;
    if shape == CoverShape::Landscape {
        let width = height / shape.ratio().max(0.75);
        return (
            width,
            height.min(width * own_ratio(game, shape, cx)),
            c.radius,
        );
    }
    let width = (height / ratio).clamp(height * 0.62, height * 1.65);
    (width, height, c.radius)
}

impl BigPictureView {
    pub(super) fn cover_art_box(
        &self,
        game: &GameInfo,
        shape: CoverShape,
        (w, h, radius): (f32, f32, Pixels),
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let card_ratio = if w > 0.0 { h / w } else { 1.0 };
        let art_url =
            shape.art_for_ratio(game, card_ratio, |u| irori_ui::art::cached_aspect(u, cx));
        let whole = shape == CoverShape::Landscape && wide_art_is_cut(game, card_ratio, cx);
        let contain = !whole
            && art_url
                .and_then(|u| irori_ui::art::cached_aspect(u, cx))
                .is_some_and(|aspect| {
                    crate::theme::cover_aspect::should_contain_cover(
                        card_ratio,
                        aspect,
                        game.runner() == Runner::Emulation,
                    )
                });
        let art = art_url.and_then(|url| {
            if contain {
                art_img(url, physical_width(rems(w.max(h)), window), false, cx)
            } else {
                art_img_cover(
                    url,
                    physical_width(rems(w), window),
                    physical_width(rems(h), window),
                    false,
                    cx,
                )
            }
        });
        let fill = art_url
            .filter(|_| whole && art.is_some())
            .and_then(|url| whole_art_fill(url, radius, false, c, cx));
        let transparent_contain = contain && art.is_some();
        div()
            .relative()
            .flex_shrink_0()
            .w(rems(w))
            .h(rems(h))
            .overflow_hidden()
            .rounded(radius)
            .when(!transparent_contain, |d| d.bg(c.muted))
            .when(art_url.is_none(), |d| {
                d.child(composition::cover(c, &game.title, self.look.layout(), w, h))
            })
            .children(fill)
            .children(art.map(|img| {
                let img = img.image_cache(&self.image_cache).relative().size_full();
                if whole {
                    img.object_fit(ObjectFit::Contain).into_any_element()
                } else {
                    let fit = if contain {
                        ObjectFit::Contain
                    } else {
                        ObjectFit::Cover
                    };
                    div()
                        .size_full()
                        .when(contain, |d| d.p_1())
                        .child(img.rounded(radius).object_fit(fit))
                        .into_any_element()
                }
            }))
    }

    fn render_compact_detail(
        &self,
        game: &std::sync::Arc<GameInfo>,
        (shape, ratio): (CoverShape, f32),
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let layout = m.compact_layout();
        let side = (m.width - layout.list_w - 3.5 * m.gutter).max(12.0);
        let style = InfoStyle {
            title: if m.compact { 1.8 } else { 2.45 },
            logo: 0.0,
            lines: if m.compact { 0 } else { 2 },
            centered: false,
            max_w: side,
        };
        if self.home_search.osk.is_some() {
            return v_flex().flex_1().min_w_0().child(self.game_info(
                game,
                InfoStyle { lines: 0, ..style },
                c,
                window,
                cx,
            ));
        }
        let effective_ratio = if shape == CoverShape::Landscape {
            own_ratio(game, shape, cx)
        } else {
            ratio
        };
        let mut cover_w = (layout.cover_w * 1.18).min(side * 0.92);
        let mut cover_h = cover_w * effective_ratio;
        let max_h = (layout.list_h - 8.).max(3.).min(layout.list_h * 0.54);
        if cover_h > max_h {
            cover_h = max_h;
            cover_w = cover_h / effective_ratio;
        }
        let media = self
            .render_preview_box(
                &game.id(),
                side,
                layout.list_h * 0.52,
                c.radius_lg,
                c.foreground.opacity(0.16),
                cx,
            )
            .unwrap_or_else(|| {
                self.cover_art_box(game, shape, (cover_w, cover_h, c.radius_lg), c, window, cx)
                    .shadow_lg()
                    .into_any_element()
            });
        v_flex()
            .min_w_0()
            .gap_3()
            .child(h_flex().gap_4().items_end().child(media).when(
                side - cover_w > 12.
                    && !m.compact
                    && self.preview_frame_for(&game.id(), cx).is_none(),
                |d| {
                    let (row, index) = self.home_focused().unwrap_or_default();
                    d.child(composition::index_card(
                        c,
                        index,
                        self.home_games(row).len(),
                    ))
                },
            ))
            .child(
                div()
                    .relative()
                    .child(composition::detail_scrim(c))
                    .child(self.game_info(game, style, c, window, cx)),
            )
    }

    /// Only materialise visible game rows and the two guards on either side.
    pub(super) fn title_list(
        &self,
        (row, col): (usize, usize),
        (w, h): (f32, f32),
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list_id = "bp-compact-list";
        let games = self.home_games(row);
        let (shape, ratio) = self.resolve_row_cover_shape(
            row,
            self.look.theme().covers.shape,
            CoverShape::Portrait,
            cx,
        );
        let row_h = (h / 6.).clamp(2.65, 3.2);
        let total = games.len() as f32 * row_h;
        let offset = end_scroll(list_scroll(col, None, row_h, 0., h), total, h);
        let first = ((offset / row_h).floor() as usize).saturating_sub(2);
        let end = (((offset + h) / row_h).ceil() as usize + 2).min(games.len());
        let dim = self.theater_dim_active(cx);
        let items = games
            .iter()
            .enumerate()
            .take(end)
            .skip(first)
            .map(|(ix, g)| {
                let focus = col == ix && self.overlay.is_none() && self.look.editor.is_none();
                let ink = if focus { c.background } else { c.foreground };
                let slot = CoverSlot::Shelf { row, col: ix };
                let dims = thumb_box(g, shape, ratio, c, cx);
                let item = h_flex()
                    .id(SharedString::from(format!(
                        "{list_id}-{row}-{}",
                        g.id().key()
                    )))
                    .role(Role::ListBoxOption)
                    .aria_label(SharedString::from(g.title.clone()))
                    .aria_selected(focus)
                    .when(focus, |d| d.aria_active_descendant())
                    .absolute()
                    .top(rems(ix as f32 * row_h))
                    .left_0()
                    .right_0()
                    .h(rems(row_h - 0.16))
                    .px_3()
                    .gap_3()
                    .rounded(c.radius)
                    .items_center()
                    .cursor_pointer()
                    .when_else(
                        focus,
                        |d| d.bg(c.foreground).border_l_4().border_color(c.ring),
                        |d| {
                            d.bg(c.background.opacity(if ix % 2 == 0 { 0.48 } else { 0.22 }))
                                .hover(|s| s.bg(c.background.opacity(0.74)))
                        },
                    )
                    .when(w >= 24., |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_sm()
                                .text_color(ink.opacity(0.72))
                                .child(format!("{:02}", ix + 1)),
                        )
                    })
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        this.click_cover(slot, e.click_count(), cx);
                        this.focus.focus(window, cx);
                    }))
                    .child(
                        self.cover_art_box(g, shape, dims, c, window, cx)
                            .debug_selector(move || format!("bp-compact-thumb-{ix}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_lg()
                            .text_color(ink)
                            .child(SharedString::from(g.title.clone()))
                            .when_else(focus, |d| d.font_bold(), |d| d.font_medium())
                            .relative()
                            .with_spring(
                                (list_id, ix),
                                composition::emphasis(crate::layout::HomeLayout::Compact, focus),
                                move |el, f| el.left(rems(0.38 * f)),
                            ),
                    )
                    .when(w >= 22., |d| {
                        let minutes = models(cx).library.read(cx).playtime_minutes(&g.id());
                        d.when(minutes > 0, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_sm()
                                    .text_color(ink.opacity(0.84))
                                    .child(crate::text::playtime(minutes)),
                            )
                        })
                    });
                theater_fade(
                    item,
                    dim && !focus,
                    THEATER_TILE_OPACITY,
                    ("bp-title-dim", ix),
                    cx,
                )
            });
        div()
            .id(list_id)
            .role(Role::ListBox)
            .w(rems(w))
            .h(rems(h))
            .flex_none()
            .relative()
            .overflow_hidden()
            .when(games.is_empty(), |d| {
                d.child(irori_ui::i18n::t("bigpicture.library.empty"))
            })
            .child(spring_scroll_y(
                composition::travel(self.look.layout()),
                "bp-compact-scroll",
                offset,
                |v| -v,
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(rems(total))
                    .children(items),
            ))
            .into_any_element()
    }

    pub(super) fn render_compact(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = m.compact_layout();
        let (row, col) = self.home_focused().unwrap_or_default();
        let osk = self.home_osk_height(m);
        let h = (layout.list_h - osk).max(3.);
        let dims = self.resolve_row_cover_shape(
            row,
            self.look.theme().covers.shape,
            CoverShape::Portrait,
            cx,
        );
        let list = self.title_list((row, col), (layout.list_w, h), c, window, cx);
        let detail = self
            .tab_game()
            .map(|g| self.render_compact_detail(g, dims, c, m, window, cx));
        v_flex()
            .size_full()
            .pb(rems(osk))
            .child(
                if m.compact {
                    self.collection_header(row, m, c, cx)
                } else {
                    div()
                        .px(rems(m.gutter))
                        .child(self.shelf_switcher(row, false, c, cx))
                }
                .h(rems(SHELF_CHIPS))
                .flex_none(),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .px(rems(m.gutter))
                    .gap(rems(m.gutter))
                    .items_start()
                    .child(list)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h(rems(h))
                            .border_l_1()
                            .border_color(c.foreground.opacity(0.18))
                            .pl(rems(m.gutter * 0.5))
                            .justify_center()
                            .overflow_hidden()
                            .children(detail),
                    ),
            )
            .into_any_element()
    }
}

//! Home's Crossbar layout: a horizontal axis of shelf/collection icons
//! intersecting a vertical column of games for the active shelf, with
//! translucent unfocused entries and focused game details (plus optional
//! native-aspect retro video preview card) on the open right stage.
//! Left and Right switch shelves; Up and Down walk the active shelf's games.

use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_ui::i18n::t;
use irori_ui::models;

use super::ambient::{THEATER_TILE_OPACITY, theater_fade};
use super::home::{InfoStyle, spring_scroll_y};
use super::tile::CoverSlot;
use super::{BigPictureView, Colors};
use crate::layout::home::LIST_ROW;
use crate::layout::{Metrics, end_scroll, list_scroll};
use crate::theme::CoverShape;

const CROSSBAR_ROW_H: f32 = 3.5;

impl BigPictureView {
    pub(super) fn render_crossbar(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (row_ix, col) = self.home_focused().unwrap_or((0, 0));
        let osk_h = self.home_osk_height(m);
        let game = self.tab_game().cloned();
        let theater_dim = self.theater_dim_active(cx);

        let axis = self.render_crossbar_axis(row_ix, c, m, theater_dim, cx);
        let col_w = (m.width * 0.34).clamp(18.0, 28.0);
        let list_h = (m.area() - 6.75 - osk_h).max(6.0);
        let column = self.render_crossbar_column(row_ix, col, (col_w, list_h), c, window, cx);

        let right_w = (m.width - col_w - 3.0 * m.gutter).max(14.0);
        let preview_max_h = (list_h - if m.compact { 9.5 } else { 14.0 })
            .min(list_h * 0.56)
            .max(0.0);
        let preview = (osk_h == 0.0 && preview_max_h >= 4.0)
            .then(|| {
                game.as_ref().and_then(|g| {
                    self.hybrid_preview_card(
                        &g.id(),
                        right_w,
                        preview_max_h,
                        c.radius_lg,
                        c.foreground.opacity(0.18),
                        cx,
                    )
                })
            })
            .flatten();

        let detail = game.as_ref().map(|g| {
            let style = InfoStyle {
                title: if m.compact { 2.0 } else { 2.85 },
                logo: if m.compact { 0.0 } else { 5.2 },
                lines: if m.compact {
                    1
                } else {
                    3 - usize::from(preview.is_some())
                },
                centered: false,
                max_w: right_w,
            };
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .gap_4()
                .justify_start()
                .child(self.game_info(g, style, c, window, cx))
                .when_some(preview, |d, card| {
                    d.child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(card),
                    )
                })
        });

        v_flex()
            .id("bp-crossbar")
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(axis)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(rems(m.gutter))
                    .pb_3()
                    .gap(rems(m.gutter))
                    .items_stretch()
                    .child(column)
                    .child(
                        v_flex()
                            .debug_selector(|| "bp-crossbar-detail".into())
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .justify_start()
                            .pt_2()
                            .children(detail),
                    ),
            )
            .into_any_element()
    }

    fn render_crossbar_axis(
        &self,
        row_ix: usize,
        c: Colors,
        m: Metrics,
        theater_dim: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let user = models(cx).library.read(cx).user.clone();
        let first = row_ix.saturating_sub(2);
        let nodes: Vec<AnyElement> =
            self.rows
                .iter()
                .enumerate()
                .skip(first)
                .take(8)
                .map(|(i, row)| {
                    let active = i == row_ix;
                    let count = self.home_games(i).len();
                    let tint = row.kind.colour(&user, cx);
                    let node = v_flex()
                        .id(SharedString::from(format!(
                            "bp-crossbar-cat-{}",
                            row.kind.id()
                        )))
                        .role(Role::Tab)
                        .aria_selected(active)
                        .flex_shrink_0()
                        .w(rems(7.25))
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.select_shelf(i, window, cx);
                        }))
                        .child(
                            div()
                                .w(rems(if active { 2.9 } else { 2.4 }))
                                .h(rems(if active { 2.9 } else { 2.4 }))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .border_2()
                                .bg(if active {
                                    c.ring.opacity(0.22)
                                } else {
                                    c.foreground.opacity(0.08)
                                })
                                .border_color(if active {
                                    c.ring
                                } else {
                                    c.foreground.opacity(0.14)
                                })
                                .child(Icon::new(row.kind.icon(&user)).small().text_color(
                                    if active {
                                        c.foreground
                                    } else {
                                        tint.unwrap_or_else(|| c.foreground.opacity(0.7))
                                    },
                                )),
                        )
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_xs()
                                .map(|d| {
                                    if active {
                                        d.font_bold()
                                    } else {
                                        d.font_medium()
                                    }
                                })
                                .text_color(if active {
                                    c.foreground
                                } else {
                                    c.foreground.opacity(0.65)
                                })
                                .child(SharedString::from(format!(
                                    "{} · {count}",
                                    row.kind.title()
                                ))),
                        );
                    theater_fade(
                        node,
                        theater_dim && !active,
                        THEATER_TILE_OPACITY,
                        SharedString::from(format!("bp-crossbar-cat-dim-{}", row.kind.id())),
                        cx,
                    )
                })
                .collect();

        h_flex()
            .id("bp-crossbar-axis")
            .w_full()
            .h(rems(5.5))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .gap_3()
            .items_center()
            .children(nodes)
            .into_any_element()
    }

    fn render_crossbar_column(
        &self,
        row_ix: usize,
        col: usize,
        (col_w, list_h): (f32, f32),
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let games = self.home_games(row_ix);
        let len = games.len();
        if len == 0 {
            return div()
                .w(rems(col_w))
                .h(rems(list_h))
                .flex()
                .items_center()
                .text_base()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.library.empty"))
                .into_any_element();
        }
        let row_h = CROSSBAR_ROW_H.max(LIST_ROW);
        let total = len as f32 * row_h;
        let scroll = end_scroll(list_scroll(col, None, row_h, 0.0, list_h), total, list_h);
        let first = ((scroll / row_h).floor() as usize).saturating_sub(2);
        let last = (((scroll + list_h) / row_h).ceil() as usize + 2).min(len);
        let theater_dim = self.theater_dim_active(cx);
        let shape = self.look.theme().covers.shape;
        let (eff_shape, ratio) =
            self.resolve_row_cover_shape(row_ix, shape, CoverShape::Portrait, cx);

        let items: Vec<AnyElement> = (first..last)
            .map(|ix| {
                let g = games[ix].clone();
                let focused = ix == col && self.overlay.is_none();
                let state = Self::game_state(&g, cx);
                let (_, playtime) = Self::game_facts_labels(&g, state, cx);
                let key = g.id().key();
                let row = h_flex()
                    .id(SharedString::from(format!("bp-xmb-row-{row_ix}-{key}")))
                    .role(Role::ListItem)
                    .aria_selected(focused)
                    .absolute()
                    .top(rems(ix as f32 * row_h))
                    .left_0()
                    .right_0()
                    .h(rems(row_h - 0.35))
                    .px_2p5()
                    .gap_2p5()
                    .items_center()
                    .rounded(c.radius)
                    .cursor_pointer()
                    .border_1()
                    .bg(if focused {
                        c.ring.opacity(0.18)
                    } else {
                        c.foreground.opacity(0.05)
                    })
                    .border_color(if focused {
                        c.ring
                    } else {
                        c.foreground.opacity(0.08)
                    })
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        this.click_cover(
                            CoverSlot::Shelf {
                                row: row_ix,
                                col: ix,
                            },
                            e.click_count(),
                            cx,
                        );
                        this.focus.focus(window, cx);
                    }))
                    .child(
                        self.cover_art_box(
                            &g,
                            eff_shape,
                            {
                                let (thumb_w, thumb_h) = Metrics::crossbar_thumb(ratio, focused);
                                (thumb_w, thumb_h, px(6.))
                            },
                            c,
                            window,
                            cx,
                        )
                        .debug_selector(move || format!("bp-crossbar-thumb-{ix}")),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .map(|d| {
                                        if focused {
                                            d.font_bold()
                                        } else {
                                            d.font_medium()
                                        }
                                    })
                                    .text_color(if focused {
                                        c.foreground
                                    } else {
                                        c.foreground.opacity(0.75)
                                    })
                                    .child(SharedString::from(g.title.clone())),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(c.foreground.opacity(0.58))
                                    .child(playtime),
                            ),
                    );
                theater_fade(
                    row,
                    theater_dim && !focused,
                    THEATER_TILE_OPACITY,
                    SharedString::from(format!("bp-xmb-dim-{row_ix}-{key}")),
                    cx,
                )
            })
            .collect();

        div()
            .id("bp-crossbar-column")
            .role(Role::List)
            .w(rems(col_w))
            .h(rems(list_h))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .child(spring_scroll_y(
                "bp-crossbar-scroll",
                scroll,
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
}

//! Home's Tiles layout: a bold multi-column tile grid for the active shelf
//! with shelf/collection tabs along the top, respecting `CoverShape`
//! (including `Auto`), with virtualized row rendering and spring scrolling.
//! Preview videos always play in the backdrop behind the grid veil.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t;

use super::home::spring_scroll_y;
use super::tile::{Cover, CoverSlot};
use super::{BigPictureView, Colors, HomeFocus};
use crate::layout::home::{WALL_FOCUS_SCALE, WALL_GAP};
use crate::layout::{Metrics, end_scroll, list_scroll};

impl BigPictureView {
    pub(super) fn render_home_layout(
        &mut self,
        c: Colors,
        metrics: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.look.layout() {
            crate::layout::HomeLayout::Shelves => self.render_home(c, metrics, window, cx),
            crate::layout::HomeLayout::Spotlight => self.render_spotlight(c, metrics, window, cx),
            crate::layout::HomeLayout::Cinema => self.render_cinema(c, metrics, window, cx),
            crate::layout::HomeLayout::Wall => self.render_wall(c, metrics, window, cx),
            crate::layout::HomeLayout::Carousel => self.render_carousel(c, metrics, window, cx),
            crate::layout::HomeLayout::Compact => self.render_compact(c, metrics, window, cx),
            crate::layout::HomeLayout::Showcase => self.render_showcase(c, metrics, window, cx),
            crate::layout::HomeLayout::Dock => self.render_dock(c, metrics, window, cx),
            crate::layout::HomeLayout::Crossbar => self.render_crossbar(c, metrics, window, cx),
            crate::layout::HomeLayout::Tiles => self.render_tiles(c, metrics, window, cx),
        }
    }

    pub(super) fn tiles_cols(m: Metrics) -> usize {
        m.wall().cols.clamp(3, 7)
    }

    pub(super) fn render_tiles(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (row_ix, col) = self.home_focused().unwrap_or((0, 0));
        let osk_h = self.home_osk_height(m);
        let shape = self.look.theme().covers.shape;
        let games = self.home_games(row_ix);
        let game = self.tab_game().cloned();

        let tabs = self.theater_chrome(
            div()
                .w_full()
                .px(rems(m.gutter))
                .pt_1()
                .pb_1()
                .child(self.shelf_switcher(row_ix, false, c, cx)),
            "bp-tiles-tabs-theater",
            cx,
        );

        let header = game.as_ref().map(|g| {
            let state = Self::game_state(g, cx);
            let facts = Self::meta_line(g, state, true, cx);
            self.theater_chrome(
                h_flex()
                    .w_full()
                    .px(rems(m.gutter))
                    .pb_2()
                    .gap_3()
                    .items_baseline()
                    .child(
                        div()
                            .max_w(rems(m.width * 0.55))
                            .truncate()
                            .text_xl()
                            .font_bold()
                            .text_color(c.foreground)
                            .child(SharedString::from(g.title.clone())),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .text_color(c.foreground.opacity(0.72))
                            .child(facts),
                    ),
                "bp-tiles-header-theater",
                cx,
            )
        });

        let cols = Self::tiles_cols(m);
        let room = m.width - 2.0 * m.gutter + WALL_GAP;
        let base_tile = (room / cols as f32 - WALL_GAP) / WALL_FOCUS_SCALE;
        let (raw_tile, ratio_override) = self.row_cover_dims(row_ix, base_tile, shape, m, cx);
        let tile = raw_tile.min(base_tile);
        let ratio = ratio_override.unwrap_or_else(|| shape.ratio());
        let slot = tile * WALL_FOCUS_SCALE + WALL_GAP;
        let row_h = tile * ratio * WALL_FOCUS_SCALE + WALL_GAP;
        let view_h = (m.area() - 6.0 - osk_h).max(6.0);
        let len = games.len();
        let grid_rows = len.div_ceil(cols.max(1));
        let total = grid_rows as f32 * row_h;
        let focused_grid_row = col / cols.max(1);
        let scroll = end_scroll(
            list_scroll(focused_grid_row, None, row_h, 0.0, view_h),
            total,
            view_h,
        );
        let first_row = ((scroll / row_h).floor() as usize).saturating_sub(1);
        let last_row = (((scroll + view_h) / row_h).ceil() as usize + 2).min(grid_rows);
        let left = m.gutter - WALL_GAP / 2.0;
        let games_focused = self.home_focus == HomeFocus::Games && self.overlay.is_none();

        let body = if len == 0 {
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .px(rems(m.gutter))
                .items_center()
                .text_base()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.library.empty"))
                .into_any_element()
        } else {
            let mut row_els: Vec<AnyElement> =
                Vec::with_capacity(last_row.saturating_sub(first_row));
            for r in first_row..last_row {
                let start = r * cols;
                let end = (start + cols).min(len);
                let tiles: Vec<AnyElement> = (start..end)
                    .map(|ix| {
                        let g = games[ix].clone();
                        let key = g.id().key();
                        self.render_cover(
                            Cover {
                                game: g,
                                id: SharedString::from(format!("bp-tiles-{row_ix}-{key}")),
                                width: tile,
                                scale: WALL_FOCUS_SCALE,
                                shape,
                                ratio_override,
                                expand_wide: false,
                                gap: WALL_GAP,
                                focused: games_focused && ix == col,
                                slot: CoverSlot::Shelf {
                                    row: row_ix,
                                    col: ix,
                                },
                            },
                            c,
                            window,
                            cx,
                        )
                    })
                    .collect();
                row_els.push(
                    h_flex()
                        .absolute()
                        .top(rems(r as f32 * row_h))
                        .left(rems(left))
                        .w(rems(slot * cols as f32))
                        .h(rems(row_h))
                        .items_center()
                        .children(tiles)
                        .into_any_element(),
                );
            }
            div()
                .id("bp-tiles-grid")
                .role(Role::Grid)
                .flex_1()
                .min_h_0()
                .w_full()
                .relative()
                .overflow_hidden()
                .child(spring_scroll_y(
                    "bp-tiles-scroll",
                    scroll,
                    |v| -v,
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(rems(total))
                        .children(row_els),
                ))
                .into_any_element()
        };

        let stage_card = (osk_h == 0.0)
            .then(|| self.centered_stage_preview_card(c, m, cx))
            .flatten();
        v_flex()
            .id("bp-tiles")
            .debug_selector(|| "bp-tiles".into())
            .relative()
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(tabs)
            .when_some(header, |d, el| d.child(el))
            .child(body)
            .when_some(stage_card, |d, el| d.child(el))
            .into_any_element()
    }
}

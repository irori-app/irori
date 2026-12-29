//! Home's Tiles layout: a bold multi-column tile grid for the active shelf
//! with shelf/collection tabs along the top, respecting `CoverShape`
//! (including `Auto`), with virtualized row rendering and spring scrolling.
//! Preview videos always play in the backdrop behind the grid veil.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t;
use irori_ui_bigpicture::composition;

use super::home::spring_scroll_y;
use super::wall::GridLine;
use super::{BigPictureView, Colors};
use crate::layout::home::{WALL_FOCUS_SCALE, WALL_GAP};
use crate::layout::{Metrics, end_scroll, list_scroll};

impl BigPictureView {
    pub(super) fn no_home_matches(&self) -> bool {
        !self.home_search.query.is_empty()
            && self.home_search.games.is_empty()
            && self.active_home_search_row().is_some()
    }

    pub(super) fn render_home_layout(
        &mut self,
        c: Colors,
        metrics: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.no_home_matches() {
            let editing = self.home_search.osk.is_some() || self.home_search.searching;
            return composition::no_results(
                c,
                metrics,
                self.home_osk_height(metrics),
                self.home_search_row_title(),
                (!editing).then(|| self.home_search.query.clone()),
                cx.listener(|this, _: &gpui_kit::ClickEvent, window, cx| {
                    this.clear_home_search(window, cx);
                    this.focus.focus(window, cx);
                }),
            );
        }
        if let Some(index) = self.hearth_index.as_ref()
            && self.hearth_index_enabled()
            && self.home_focused().is_some_and(|(row, _)| row == index.row)
            && self.home_osk_height(metrics) == 0.
        {
            return irori_ui_bigpicture::hearth::hearth_index_view(self, index, c, metrics, cx);
        }
        match self.look.layout() {
            crate::layout::HomeLayout::Shelves if self.hearth_shelves() => {
                self.render_hearth(c, metrics, window, cx)
            }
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
        if m.width > 112. {
            (m.width / 25.).floor().clamp(4., 7.) as usize
        } else if m.width < 42. {
            2
        } else {
            3
        }
    }

    pub(super) fn render_tiles(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (row_ix, col) = self.home_focused().unwrap_or_default();
        let osk = self.home_osk_height(m);
        let side = !m.compact && m.width >= 58. && osk == 0.;
        let inset = if side { (m.width * 0.36).min(38.) } else { 0. };
        let width = m.width - inset;
        let shape = self.look.theme().covers.shape;
        let len = self.home_games(row_ix).len();
        let tabs = self.theater_chrome(
            div()
                .w_full()
                .h(rems(3.))
                .flex_none()
                .px(rems(m.gutter))
                .pt_1()
                .child(self.shelf_switcher(row_ix, false, c, cx)),
            "bp-tiles-tabs-theater",
            cx,
        );
        let cols = Self::tiles_cols(m);
        let locator = || {
            h_flex()
                .items_center()
                .gap_2()
                .child(composition::mosaic(c, col, len, cols))
                .child(composition::position(col, len, c))
        };
        let header = self.tab_game().map(|g| {
            let content = if side {
                let max_w = inset - m.gutter;
                let style = super::home::InfoStyle {
                    title: 2.65,
                    logo: 5.75,
                    lines: 2,
                    centered: false,
                    max_w,
                };
                v_flex()
                    .w(rems(inset))
                    .flex_none()
                    .pl(rems(m.gutter))
                    .justify_center()
                    .items_start()
                    .gap_4()
                    .child(div().w(rems(3.6)).h(rems(0.28)).bg(c.ring))
                    .child(self.game_info(g, style, c, window, cx))
                    .when(len > 1, |d| d.child(locator()))
                    .when(
                        Self::tile_actions(m) && self.home_focus == super::HomeFocus::Games,
                        |d| d.child(self.home_actions(g, c, cx)),
                    )
            } else {
                h_flex()
                    .h(rems(2.6))
                    .px(rems(m.gutter))
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xl()
                            .font_bold()
                            .text_color(c.foreground)
                            .truncate()
                            .child(g.title.clone()),
                    )
                    .when(len > 1 && width > 37., |d| d.child(locator()))
            };
            self.theater_chrome(content, "bp-tiles-header-theater", cx)
        });

        let view = (m.area() - osk - if side { 3. } else { 5.6 }).max(4.);
        let room = width - 2. * m.gutter + WALL_GAP;
        let (shape, ratio) =
            self.resolve_row_cover_shape(row_ix, shape, crate::theme::CoverShape::Landscape, cx);
        let tile = (((room / cols as f32 - WALL_GAP) / WALL_FOCUS_SCALE)
            .min((view - WALL_GAP) / (WALL_FOCUS_SCALE * ratio)))
        .max(1.);
        let row_h = tile * ratio * WALL_FOCUS_SCALE + WALL_GAP;
        let total = len.div_ceil(cols) as f32 * row_h;
        let scroll = end_scroll(list_scroll(col / cols, None, row_h, 0., view), total, view);
        let first = ((scroll / row_h).floor() as usize).saturating_sub(1);
        let last = (((scroll + view) / row_h).ceil() as usize + 1).min(len.div_ceil(cols));
        let left = (width - (tile * WALL_FOCUS_SCALE + WALL_GAP) * cols as f32) * 0.5;
        let lines = (first..last).map(|i| {
            self.grid_line(
                GridLine {
                    section: row_ix,
                    active: Some(col),
                    start: i * cols,
                    cols,
                    tile,
                    shape,
                    ratio_override: Some(ratio),
                    left,
                    y: i as f32 * row_h,
                    height: row_h,
                },
                c,
                window,
                cx,
            )
        });
        let grid = div()
            .id("bp-tiles-grid")
            .debug_selector(|| "bp-tiles-region".into())
            .role(Role::Grid)
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .overflow_hidden()
            .when(len == 0, |d| {
                d.px(rems(m.gutter))
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.library.empty"))
            })
            .child(spring_scroll_y(
                composition::travel(self.look.layout()),
                "bp-tiles-scroll",
                scroll,
                |v| -v,
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(rems(total))
                    .children(lines),
            ));
        let stack = v_flex().flex_1().min_w_0().child(tabs);
        let layout = if side {
            h_flex()
                .items_stretch()
                .children(header)
                .child(stack.h_full().child(grid))
        } else {
            stack.children(header).child(grid)
        };
        layout
            .id("bp-tiles")
            .size_full()
            .pb(rems(osk))
            .into_any_element()
    }
}

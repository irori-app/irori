//! Home's Wall layout: every shelf as a section of dense rows of small
//! covers under its heading. The arrows move across rows and on into the
//! next section at the same column ([`crate::layout::home::wall_step`]);
//! the wall glides to keep the focused row two fifths of the way down, and
//! only the rows near the view are built.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::models;
use irori_ui_bigpicture::composition;

use super::home::spring_scroll_y;
use super::tile::{Cover, CoverSlot};
use super::{BigPictureView, Colors, HomeFocus};
use crate::layout::Metrics;
use crate::layout::home::{WALL_FOCUS_SCALE, WALL_GAP};
use crate::theme::CoverShape;

/// Geometry shared by a visible row in Wall and Tiles. The index always
/// refers to the collection, even when only a slice is mounted.
pub(super) struct GridLine {
    pub section: usize,
    pub active: Option<usize>,
    pub start: usize,
    pub cols: usize,
    pub tile: f32,
    pub shape: CoverShape,
    pub ratio_override: Option<f32>,
    pub left: f32,
    pub y: f32,
    pub height: f32,
}

impl BigPictureView {
    pub(super) fn grid_line(
        &self,
        line: GridLine,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let GridLine {
            section,
            active,
            start,
            cols,
            tile,
            shape,
            ratio_override,
            left,
            y,
            height,
        } = line;
        let focused =
            active.filter(|_| self.home_focus == HomeFocus::Games && self.overlay.is_none());
        let games = self.home_games(section);
        let end = (start + cols).min(games.len());
        let cells = (start..end).filter_map(|ix| {
            let game = games.get(ix)?.clone();
            let key = game.id().key();
            Some(self.render_cover(
                Cover {
                    game,
                    id: format!("bp-grid-{section}-{key}").into(),
                    width: tile,
                    scale: WALL_FOCUS_SCALE,
                    shape,
                    ratio_override,
                    expand_wide: false,
                    gap: WALL_GAP,
                    focused: focused == Some(ix),
                    slot: CoverSlot::Shelf {
                        row: section,
                        col: ix,
                    },
                },
                c,
                window,
                cx,
            ))
        });
        h_flex()
            .absolute()
            .top(rems(y))
            .left(rems(left))
            .w(rems((tile * WALL_FOCUS_SCALE + WALL_GAP) * cols as f32))
            .h(rems(height))
            .items_center()
            .opacity(match active {
                Some(ix) if (start..end).contains(&ix) => 1.,
                Some(_) => 0.87,
                None => 0.69,
            })
            .when(
                self.look.layout() == crate::layout::HomeLayout::Wall
                    && focused.is_some_and(|ix| (start..end).contains(&ix)),
                |d| d.child(composition::ledge(c, 0., true)),
            )
            .children(cells)
            .into_any_element()
    }

    pub(super) fn render_wall(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wall = m.wall();
        let lens = self.lens();
        let focused = self.home_focused();
        let shape = self.look.theme().covers.shape;
        let sec_ratios: Vec<f32> = (0..self.rows.len())
            .map(|s| {
                self.resolve_row_cover_shape(s, shape, CoverShape::Portrait, cx)
                    .1
            })
            .collect();
        let section_specs: Vec<(usize, f32)> = lens
            .iter()
            .copied()
            .zip(sec_ratios.iter().copied())
            .collect();
        let (tops, total) = wall.sections_with_ratios(&section_specs);
        let view = (m.area() - self.home_osk_height(m)).max(4.);
        let focused_row_h = focused
            .and_then(|(s, _)| sec_ratios.get(s).copied())
            .map_or(wall.row, |r| wall.row_for_ratio(r));
        let scroll = focused.map_or(0.0, |f| {
            wall.section(lens.get(f.0).copied().unwrap_or_default())
                .scroll_with_height(&tops, total, f, focused_row_h, view)
        });
        let max_row_h = sec_ratios
            .iter()
            .copied()
            .map(|r| wall.row_for_ratio(r))
            .fold(wall.row, f32::max);
        // Keep one guard row above and below the viewport for motion.
        let (from, to) = (scroll - max_row_h, scroll + view + max_row_h);

        let left = m.gutter - WALL_GAP / 2.0;

        let user = models(cx).library.read(cx).user.clone();
        let mut children: Vec<AnyElement> = Vec::new();
        let mut pinned_heading = None;
        for (section, row) in self.rows.iter().enumerate() {
            let games = self.home_games(section);
            let len = games.len();
            if len == 0 {
                continue;
            }
            let wall = wall.section(len);
            let sec_ratio = sec_ratios.get(section).copied().unwrap_or(m.ratio);
            let row_h = wall.row_for_ratio(sec_ratio);
            let Some(&top) = tops.get(section) else {
                continue;
            };
            let bottom = top + wall.heading + wall.rows(len) as f32 * row_h;
            if bottom < from || top > to {
                continue;
            }
            let current = focused.filter(|(r, _)| *r == section).map(|(_, col)| col);
            let pinned = current.is_some() && top <= scroll;
            let title = current
                .and_then(|ix| games.get(ix))
                .map(|g| SharedString::from(g.title.clone()));
            let heading = composition::shelf_heading(
                row.kind.icon(&user),
                row.kind.colour(&user, cx),
                row.kind.title(),
                len,
                current,
                title.filter(|_| m.width > 38.),
                c,
            )
            .absolute()
            .top(rems(if pinned { 0. } else { top }))
            .left_0()
            .right_0()
            .px(rems(m.gutter))
            .h(rems(wall.heading))
            .bg(c.background.opacity(if pinned { 1.0 } else { 0.76 }))
            .when(current.is_some(), |d| d.border_l_2().border_color(c.ring));
            let ratio_override = (shape == CoverShape::Auto).then_some(sec_ratio);
            let first_y = top + wall.heading;
            let first = ((from - first_y) / row_h).floor().max(0.) as usize;
            let end = (((to - first_y) / row_h).ceil() as usize).min(wall.rows(len));
            for r in first..end {
                children.push(self.grid_line(
                    GridLine {
                        section,
                        active: current,
                        start: r * wall.cols,
                        cols: wall.cols,
                        tile: wall.tile,
                        shape,
                        ratio_override,
                        left,
                        y: first_y + r as f32 * row_h,
                        height: row_h,
                    },
                    c,
                    window,
                    cx,
                ));
            }
            // Keep the active heading in viewport coordinates throughout the
            // spring. A target offset inside the strip jumps on reversals.
            if pinned {
                pinned_heading = Some(heading.debug_selector(|| "bp-wall-pinned".into()));
            } else {
                children.push(heading.into_any_element());
            }
        }

        div()
            .id("bp-wall")
            .debug_selector(|| "bp-wall-region".into())
            .role(Role::Grid)
            .w_full()
            .h(rems(view))
            .relative()
            .overflow_hidden()
            .child(spring_scroll_y(
                composition::travel(self.look.layout()),
                "bp-wall-scroll",
                scroll,
                |v| -v,
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(rems(total))
                    .children(children),
            ))
            .when_some(focused, |d, (row, index)| {
                let n = self.home_games(row).len();
                let wall = wall.section(n);
                d.when(n > wall.cols, |d| {
                    d.child(composition::ruler(c, index, n, wall.cols))
                })
            })
            .children(pinned_heading)
            .into_any_element()
    }
}

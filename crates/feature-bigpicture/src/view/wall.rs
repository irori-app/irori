//! Home's Wall layout: every shelf as a section of dense rows of small
//! covers under its heading. The arrows move across rows and on into the
//! next section at the same column ([`crate::layout::home::wall_step`]);
//! the wall glides to keep the focused row two fifths of the way down, and
//! only the rows near the view are built.

use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::models;

use super::home::spring_scroll_y;
use super::tile::{Cover, CoverSlot};
use super::{BigPictureView, Colors};
use crate::layout::Metrics;
use crate::layout::home::{WALL_FOCUS_SCALE, WALL_GAP};
use crate::theme::CoverShape;

impl BigPictureView {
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
        let view = m.area();
        let focused_row_h = focused
            .and_then(|(s, _)| sec_ratios.get(s).copied())
            .map_or(wall.row, |r| wall.row_for_ratio(r));
        let scroll = focused.map_or(0.0, |f| {
            wall.scroll_with_height(&tops, total, f, focused_row_h, view)
        });
        let max_row_h = sec_ratios
            .iter()
            .copied()
            .map(|r| wall.row_for_ratio(r))
            .fold(wall.row, f32::max);
        // Rows within half a screen of the view are built, so the wall has
        // its neighbours ready while it glides there.
        let (from, to) = (
            scroll - view * 0.5 - max_row_h,
            scroll + view * 1.5 + max_row_h,
        );
        let slot = wall.tile * WALL_FOCUS_SCALE + WALL_GAP;
        let left = m.gutter - WALL_GAP / 2.0;

        let user = models(cx).library.read(cx).user.clone();
        let mut children: Vec<AnyElement> = Vec::new();
        for (section, row) in self.rows.iter().enumerate() {
            let games = self.home_games(section);
            let len = games.len();
            if len == 0 {
                continue;
            }
            let sec_ratio = sec_ratios.get(section).copied().unwrap_or(m.ratio);
            let row_h = wall.row_for_ratio(sec_ratio);
            let top = tops[section];
            let bottom = top + wall.heading + wall.rows(len) as f32 * row_h;
            if bottom < from || top > to {
                continue;
            }
            let current = focused.is_some_and(|(r, _)| r == section);
            children.push(
                Self::shelf_heading(
                    row.kind.icon(&user),
                    row.kind.colour(&user, cx),
                    row.kind.title(),
                    len,
                    current,
                    c,
                )
                .absolute()
                .top(rems(top))
                .left(rems(m.gutter))
                .right(rems(m.gutter))
                .h(rems(wall.heading))
                .into_any_element(),
            );
            let ratio_override = (shape == CoverShape::Auto).then_some(sec_ratio);
            for r in 0..wall.rows(len) {
                let y = top + wall.heading + r as f32 * row_h;
                if y + row_h < from || y > to {
                    continue;
                }
                let start = r * wall.cols;
                let end = (start + wall.cols).min(len);
                let tiles: Vec<AnyElement> = (start..end)
                    .map(|ix| {
                        let game = games[ix].clone();
                        let key = game.id().key();
                        self.render_cover(
                            Cover {
                                game,
                                id: SharedString::from(format!("bp-wall-{}-{key}", row.kind.id())),
                                width: wall.tile,
                                scale: WALL_FOCUS_SCALE,
                                shape,
                                ratio_override,
                                expand_wide: false,
                                gap: WALL_GAP,
                                focused: focused == Some((section, ix)) && self.overlay.is_none(),
                                slot: CoverSlot::Shelf {
                                    row: section,
                                    col: ix,
                                },
                            },
                            c,
                            window,
                            cx,
                        )
                    })
                    .collect();
                children.push(
                    h_flex()
                        .absolute()
                        .top(rems(y))
                        .left(rems(left))
                        .w(rems(slot * wall.cols as f32))
                        .h(rems(row_h))
                        .items_center()
                        .children(tiles)
                        .into_any_element(),
                );
            }
        }

        let stage_card = self.centered_stage_preview_card(c, m, cx);
        div()
            .id("bp-wall")
            .debug_selector(|| "bp-wall".into())
            .role(Role::Grid)
            .size_full()
            .relative()
            .overflow_hidden()
            .child(spring_scroll_y(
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
            .children(stage_card)
            .into_any_element()
    }
}

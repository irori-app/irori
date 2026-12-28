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
        let (tops, total) = wall.sections(&lens);
        let view = m.area();
        let scroll = focused.map_or(0.0, |f| wall.scroll(&tops, total, f, view));
        // Rows within half a screen of the view are built, so the wall has
        // its neighbours ready while it glides there.
        let (from, to) = (
            scroll - view * 0.5 - wall.row,
            scroll + view * 1.5 + wall.row,
        );
        let shape = self.look.effective_cover_style().shape;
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
            let top = tops[section];
            let bottom = top + wall.heading + wall.rows(len) as f32 * wall.row;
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
            for r in 0..wall.rows(len) {
                let y = top + wall.heading + r as f32 * wall.row;
                if y + wall.row < from || y > to {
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
                                ratio_override: None,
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
                        .h(rems(wall.row))
                        .items_center()
                        .children(tiles)
                        .into_any_element(),
                );
            }
        }

        div()
            .id("bp-wall")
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
            .into_any_element()
    }
}

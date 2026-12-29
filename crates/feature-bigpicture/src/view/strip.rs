//! A shelf's strip of covers, shared by Home's Shelves, Cinema and Spotlight
//! layouts. Covers in a strip are equally tall; wide art keeps its own width,
//! so a 920×430 banner and a 16:9 one sit side by side, both whole.

use gpui_kit::component::h_flex;
use gpui_kit::{
    AnimationExt as _, AnyElement, Context, IntoElement as _, ParentElement as _, SharedString,
    SpringAnimation, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t;

use super::home::SCROLL_SPRING;
use super::tile::{Cover, CoverSlot, wide_ratio};
use super::{BigPictureView, Colors, HomeFocus, uses_shelf_rail};
use crate::layout::strip::{StripTrack, strip_last_start};
use crate::layout::{FOCUS_SCALE, Metrics, TILE_GAP, strip_range, strip_tiles};
use crate::theme::CoverShape;

impl BigPictureView {
    /// A shelf's covers in a strip that glides to keep the focused one
    /// leading; only the covers in view and a few beside them are built.
    pub(super) fn render_strip_covers(
        &self,
        row_ix: usize,
        focused: Option<(usize, usize)>,
        (tile, shape, explicit_ratio): (f32, CoverShape, Option<f32>),
        (c, m): (Colors, Metrics),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let kind = row.kind.clone();
        let games = self.home_games(row_ix);
        if games.is_empty() {
            return h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .h_full()
                .px(rems(m.gutter))
                .items_center()
                .text_base()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.library.empty"))
                .into_any_element();
        }
        let (tile, ratio_override) = match explicit_ratio {
            Some(r) => (tile, Some(r)),
            None => self.row_cover_dims(row_ix, tile, shape, m, cx),
        };
        let col = self.grid.column(row_ix).min(games.len().saturating_sub(1));
        let height = tile * ratio_override.unwrap_or_else(|| shape.ratio());
        // Every cover is as tall as the next; a wide one is as wide as its art.
        let wide_ratio =
            |ix: usize| (shape == CoverShape::Landscape).then(|| wide_ratio(&games[ix], cx));
        let width = |ix: usize| wide_ratio(ix).map_or(tile, |ratio| height / ratio);
        // No cover is narrower than `tile`, so at most this many show.
        let shown = strip_tiles(m.width, m.gutter, tile);
        let start = col.min(strip_last_start(games.len(), m.width - m.gutter, width));
        let range = strip_range(start, games.len(), shown, 2);
        let track = StripTrack::new(range.start, range.clone().map(width), tile);
        let sizes: Vec<(f32, Option<f32>)> = range
            .clone()
            .map(|ix| (width(ix), wide_ratio(ix).or(ratio_override)))
            .collect();
        let games_focused =
            !(uses_shelf_rail(self.look.layout()) && self.home_focus == HomeFocus::ShelfBar);
        let tiles: Vec<AnyElement> = range
            .zip(sizes)
            .map(|(ix, (width, ratio_override))| {
                let game = games[ix].clone();
                let key = game.id().key();
                self.render_cover(
                    Cover {
                        game,
                        id: SharedString::from(format!("bp-tile-{}-{key}", kind.id())),
                        width,
                        scale: FOCUS_SCALE,
                        shape,
                        ratio_override,
                        expand_wide: self.shelves_expand_wide(),
                        gap: TILE_GAP,
                        focused: games_focused
                            && focused == Some((row_ix, ix))
                            && self.overlay.is_none(),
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
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .h_full()
            .relative()
            .child(
                h_flex()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .children(tiles)
                    .with_spring(
                        SharedString::from(format!("bp-shelf-scroll-{}", kind.id())),
                        SpringAnimation::new(SCROLL_SPRING).to(start as f32),
                        move |el, v: f32| el.left(rems(m.gutter - track.offset(v))),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "strip_tests.rs"]
mod tests;

//! Grid, Focus, and top-row rendering: cover rows and "Continue playing" /
//! "Favorites" strips. Individual tile rendering lives in [`tile`].

mod parts;
mod tile;

pub(in crate::view) use parts::render_physical_media_stage;

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Rems,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_core::settings::{CoverFit, CoverShape, LibraryLayout};

use super::{Item, LibraryView, item_rem};
use crate::grid;
use crate::top::TopKind;

/// How a tile draws its cover: its width, its shape, and with art drawn
/// whole, the picture's own size in rem inside its cell.
#[derive(Debug, Clone, Copy)]
pub(super) struct TileLook {
    pub(super) width: Rems,
    pub(super) cover: CoverShape,
    pub(super) whole: Option<(f32, f32)>,
    pub(super) physical_media: bool,
}

impl LibraryView {
    pub(super) fn render_grid_row(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let metrics = self.frame.metrics;
        let end = range.end.min(self.frame.games.len());
        let start = range.start.min(end);
        // Pre-trigger compat probes before borrowing `self.frame.games` so the
        // row renders directly from the slice without allocating a temporary Vec.
        if self.ui_prefs.cover_compat_badges && self.layout != LibraryLayout::Focus {
            for ix in start..end {
                if let Some(game) = self.frame.games.get(ix).cloned() {
                    self.request_compat(&game, true, cx);
                }
            }
        }
        // Focus keeps its column of boxes; the grid takes the chosen shape,
        // and only boxes can be drawn whole in their cells.
        let cover = match self.layout {
            LibraryLayout::Grid => self.cover_shape,
            _ => CoverShape::Portrait,
        };
        let slice = self.frame.games.get(start..end).unwrap_or(&[]);
        let shapes = (cover == CoverShape::Portrait)
            .then(|| self.whole_shapes(slice, metrics.tile_rem, cx))
            .flatten();
        let physical_media = self.layout == LibraryLayout::Grid && self.emulated_physical_media;
        h_flex()
            .items_start()
            .h(rems(metrics.row_rem))
            .pt(rems(grid::ROW_INSET_REM))
            .px(rems(grid::EDGE_REM))
            .gap(rems(metrics.gap_rem))
            .children(slice.iter().enumerate().map(|(ix, g)| {
                let shape = shapes.as_ref().and_then(|s| s.get(ix).copied());
                let look = TileLook {
                    width: rems(metrics.tile_rem),
                    cover,
                    whole: shape,
                    physical_media,
                };
                self.render_tile(g, look, false, window, cx)
            }))
            .into_any_element()
    }

    /// With covers drawn whole, each one's size in rem inside its cell
    /// ([`grid::whole_sizes`]) for one row of `games`; `None` while they are
    /// cropped to 2:3.
    fn whole_shapes(
        &self,
        games: &[Arc<GameInfo>],
        tile_rem: f32,
        cx: &mut Context<Self>,
    ) -> Option<Vec<(f32, f32)>> {
        if self.ui_prefs.cover_fit != CoverFit::Whole {
            return None;
        }
        let aspects: Vec<Option<f32>> = games
            .iter()
            .map(|g| g.cover_art().and_then(|url| irori_ui::art::aspect(url, cx)))
            .collect();
        Some(grid::whole_sizes(&aspects, tile_rem))
    }

    pub(super) fn render_top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((kind, games)) = self.frame.top.clone() else {
            return div().into_any_element();
        };
        let mut card_widths = self.frame.top_card_widths.clone();
        let card_height_rem = self.frame.top_card_height_rem;
        let collapsed = self.ui_prefs.library_top_collapsed;
        let in_recent = kind == TopKind::ContinuePlaying;
        let mut lead = 0;
        if in_recent && !collapsed && irori_ui::theme::is_irori_night(cx) {
            super::continue_card::balance_night_cards(&mut card_widths);
            if let Some(focused) = &self.focused {
                lead = games
                    .iter()
                    .take(card_widths.len())
                    .position(|g| &g.id() == focused)
                    .unwrap_or(0);
            }
        }
        let single = card_widths.len() == 1;
        let cards: Vec<AnyElement> = if collapsed {
            Vec::new()
        } else {
            games
                .iter()
                .zip(card_widths.iter())
                .enumerate()
                .map(|(ix, (g, &width_rem))| {
                    let slot = super::continue_card::night_slot(ix, lead);
                    let g = games.get(slot).unwrap_or(g);
                    let featured = single || (in_recent && ix == 0);
                    self.render_card(
                        g,
                        super::continue_card::TopCardSpec {
                            featured,
                            in_recent,
                            width_rem,
                            height_rem: card_height_rem,
                        },
                        window,
                        cx,
                    )
                })
                .collect()
        };
        let collapsed_hint = (in_recent && collapsed)
            .then(|| games.first().map(|g| SharedString::from(g.title.clone())))
            .flatten();
        v_flex()
            .w_full()
            .h(rems(item_rem(
                Item::Top,
                Some(kind),
                card_height_rem,
                collapsed,
                &self.frame.metrics,
            )))
            .child(
                h_flex()
                    .id("library-top-heading")
                    .debug_selector(|| "library-top-heading".into())
                    .track_focus(self.nav_focus.band(super::gamepad_nav::Band::Header))
                    .on_key_down(cx.listener(|this, e, window, cx| {
                        this.on_band_key_down(super::gamepad_nav::Band::Header, e, window, cx);
                    }))
                    .w_full()
                    .h(rems(grid::TOP_EYEBROW_REM))
                    .px(rems(grid::EDGE_REM))
                    .pt_2()
                    .pb_0p5()
                    .items_center()
                    .child(self.render_top_collapse_trigger(
                        kind.title(),
                        collapsed_hint,
                        collapsed,
                        cx,
                    )),
            )
            .when(!collapsed, |el| {
                el.child(
                    h_flex()
                        .id("library-top-row")
                        .track_focus(self.nav_focus.band(super::gamepad_nav::Band::TopRow))
                        .on_key_down(cx.listener(|this, e, window, cx| {
                            this.on_band_key_down(super::gamepad_nav::Band::TopRow, e, window, cx);
                        }))
                        .items_start()
                        .pt(rems(grid::ROW_INSET_REM))
                        .px(rems(grid::EDGE_REM))
                        .gap(rems(grid::GAP_REM))
                        .children(cards),
                )
            })
            .into_any_element()
    }
}

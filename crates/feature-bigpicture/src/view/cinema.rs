//! Home's Cinema layout: the focused game's art sharp in a wide band
//! between dark bars, its title over the band's lower edge, and the shelf as
//! a filmstrip of wide stills below. Up and Down change the shelf.
//!
//! The band follows the backdrop, which waits for the focus to rest, so
//! scrolling through the filmstrip fetches no art for each still passed.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, rems,
};

use super::home::InfoStyle;
use super::{BigPictureView, Colors};
use crate::layout::Metrics;
use crate::theme::CoverShape;

impl BigPictureView {
    pub(super) fn render_cinema(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.home_focused();
        let (row, _) = focused.unwrap_or((0, 0));
        let shape = self.look.theme().covers.shape;
        let (eff_shape, ratio) =
            self.resolve_row_cover_shape(row, shape, CoverShape::Landscape, cx);
        let cinema = m.cinema_for_ratio(ratio);
        let ratio_override = (eff_shape == CoverShape::Auto).then_some(ratio);
        let game = self.tab_game().cloned();
        let osk_h = self.home_osk_height(m);
        let tight = m.compact || osk_h > 0.0;
        let band_h = (cinema.band + cinema.bar * 2.0 - osk_h).max(0.0);
        let band_pt = 0.75;
        let band_pb = if osk_h > 0.0 { 0.75 } else { 1.5 };
        let card_max_h = (band_h - band_pt - band_pb).max(0.0);
        let left_w = m.width * 0.46;
        let card_max_w = (m.width - left_w - 3.0 * m.gutter).max(12.0);
        let preview_card = (osk_h == 0.0 && card_max_h >= 4.0)
            .then(|| {
                game.as_ref().and_then(|g| {
                    self.hybrid_preview_card(
                        &g.id(),
                        card_max_w,
                        card_max_h,
                        c.radius_lg,
                        c.foreground.opacity(0.16),
                        cx,
                    )
                })
            })
            .flatten();
        let has_card = preview_card.is_some();
        let info = game.as_ref().map(|game| {
            let style = InfoStyle {
                title: if tight { 2.0 } else { 3.25 },
                logo: if tight { 0.0 } else { 6.4 },
                lines: if tight { 0 } else { 2 },
                centered: false,
                max_w: if has_card { left_w } else { m.width * 0.6 },
            };
            self.game_info(game, style, c, window, cx)
        });
        let info_col = v_flex()
            .debug_selector(|| "bp-cinema-info".into())
            .min_w_0()
            .justify_end()
            .when(has_card, |d| d.w(rems(left_w)).flex_shrink_0())
            .when(!has_card, |d| d.flex_1())
            .when_some(info, |d, info| d.child(info));
        let band = h_flex()
            .id("bp-cinema-band")
            .debug_selector(|| "bp-cinema-band".into())
            .w_full()
            .h(rems(band_h))
            .flex_shrink_0()
            .overflow_hidden()
            .px(rems(m.gutter))
            .pt(rems(band_pt))
            .pb(rems(band_pb))
            .gap(rems(m.gutter))
            .items_end()
            .child(info_col)
            .when_some(preview_card, |d, card| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                )
            });

        v_flex()
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(band)
            .child(self.single_shelf_strip(
                row,
                focused,
                (cinema.strip, cinema.still, eff_shape, ratio_override),
                (c, m),
                window,
                cx,
            ))
            .into_any_element()
    }
}

//! Home's Cinema layout: the focused game's art sharp in a wide band
//! between dark bars, its title over the band's lower edge, and the shelf as
//! a filmstrip of wide stills below. Up and Down change the shelf.
//!
//! The band follows the backdrop, which waits for the focus to rest, so
//! scrolling through the filmstrip fetches no art for each still passed.

use gpui_kit::component::v_flex;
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
        let preview_card =
            self.home_preview((m.width * 0.44).max(12.), (band_h - 1.5).max(6.), c, cx);
        let info = game.as_ref().map(|game| {
            let style = InfoStyle {
                title: if tight { 2.3 } else { 4.7 },
                logo: if tight { 0.0 } else { 7.25 },
                lines: if band_h > 19. { 2 } else { 0 },
                centered: false,
                max_w: if preview_card.is_some() {
                    m.width * 0.46
                } else {
                    m.width * 0.6
                },
            };
            self.game_info(game, style, c, window, cx)
        });
        let band = div()
            .id("bp-cinema-band")
            .relative()
            .w_full()
            .h(rems(band_h))
            .flex_shrink_0()
            .overflow_hidden()
            .when_some(preview_card, |d, card| {
                d.child(
                    div()
                        .absolute()
                        .top(rems(0.75))
                        .bottom(rems(0.75))
                        .right(rems(m.gutter))
                        .flex()
                        .items_center()
                        .child(card),
                )
            })
            .when_some(info, |d, info| {
                d.child(
                    div()
                        .absolute()
                        .left(rems(m.gutter))
                        .right(rems(m.gutter))
                        .bottom(rems(1.1))
                        .border_l_2()
                        .border_color(c.ring)
                        .pl_4()
                        .child(info),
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

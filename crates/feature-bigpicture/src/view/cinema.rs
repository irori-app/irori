//! Home's Cinema layout: the focused game's art sharp in a wide band
//! between dark bars, its title over the band's lower edge, and the shelf as
//! a filmstrip of wide stills below. Up and Down change the shelf.
//!
//! The band follows the backdrop, which waits for the focus to rest, so
//! scrolling through the filmstrip fetches no art for each still passed.

use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_ui::motion::rise_in;

use super::home::InfoStyle;
use super::osk;
use super::{BigPictureView, Colors};
use crate::layout::Metrics;
use crate::layout::home::RAIL_GAP;
use crate::theme::CoverShape;

impl BigPictureView {
    pub(super) fn render_cinema(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cinema = m.cinema();
        let focused = self.home_focused();
        let (row, _) = focused.unwrap_or((0, 0));
        let game = self.tab_game().cloned();
        let key = game.as_ref().map(|g| g.id().key()).unwrap_or_default();

        let osk_h = if self.home_search.osk.is_some() {
            osk::dock_height(m)
        } else {
            0.0
        };
        let info = game.as_ref().map(|game| {
            let style = InfoStyle {
                title: if m.compact || osk_h > 0.0 { 2.0 } else { 3.25 },
                logo: if m.compact || osk_h > 0.0 { 0.0 } else { 6.4 },
                lines: if m.compact || osk_h > 0.0 { 0 } else { 2 },
                centered: false,
                max_w: m.width * 0.6,
            };
            self.game_info(game, style, c, window, cx)
        });
        let band_h = (cinema.band + cinema.bar * 2.0 - osk_h).max(0.0);
        let band = div()
            .id("bp-cinema-band")
            .relative()
            .w_full()
            .h(rems(band_h))
            .flex_shrink_0()
            .overflow_hidden()
            .when_some(info, |d, info| {
                d.child(
                    div()
                        .absolute()
                        .left(rems(m.gutter))
                        .right(rems(m.gutter))
                        .bottom(rems(if osk_h > 0.0 { 0.75 } else { 1.5 }))
                        .child(rise_in(
                            SharedString::from(format!("bp-cinema-info-{key}")),
                            info,
                            12.,
                        )),
                )
            });

        // Stills are always wide: a filmstrip of box art would read as
        // shelves.
        let still = CoverShape::Landscape;
        v_flex()
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(band)
            .child(
                v_flex()
                    .w_full()
                    .h(rems(cinema.strip))
                    .flex_shrink_0()
                    .gap(rems(RAIL_GAP))
                    .child(div().px(rems(m.gutter)).child(self.shelf_switcher(
                        row,
                        (IconName::ChevronUp, IconName::ChevronDown),
                        false,
                        c,
                        cx,
                    )))
                    .child(self.render_strip_covers(
                        row,
                        focused,
                        cinema.still,
                        still,
                        c,
                        m,
                        window,
                        cx,
                    )),
            )
            .into_any_element()
    }
}

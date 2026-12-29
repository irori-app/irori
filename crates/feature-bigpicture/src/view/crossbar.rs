//! Home's Crossbar layout: a horizontal axis of shelf/collection icons
//! intersecting a vertical column of games for the active shelf, with
//! translucent unfocused entries and focused game details (plus optional
//! native-aspect retro video preview card) on the open right stage.
//! Left and Right switch shelves; Up and Down walk the active shelf's games.

use super::home::InfoStyle;
use super::{BigPictureView, Colors};
use crate::layout::Metrics;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, rems,
};
use irori_ui_bigpicture::composition;

impl BigPictureView {
    pub(super) fn axis_width(m: Metrics) -> f32 {
        (m.width * 0.32).clamp(12., 32.)
    }

    pub(super) fn render_crossbar(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (row_ix, col) = self.home_focused().unwrap_or((0, 0));
        let osk_h = self.home_osk_height(m);
        let game = self.tab_game().cloned();
        let col_w = Self::axis_width(m);
        let searching = osk_h > 0. || !self.home_search.query.is_empty();
        let axis_h = if searching { 2.5 } else { 5.25 };
        let list_h = (m.area() - axis_h - osk_h).max(3.);
        let axis = self.theater_chrome(
            div()
                .id("bp-crossbar-axis")
                .h(rems(axis_h))
                .flex_none()
                .w_full()
                .child(if searching {
                    self.shelf_switcher(row_ix, false, c, cx)
                } else {
                    self.collection_axis(row_ix, m, c, cx)
                }),
            "bp-axis-dim",
            cx,
        );
        let (shape, ratio) = self.resolve_row_cover_shape(
            row_ix,
            self.look.theme().covers.shape,
            crate::theme::CoverShape::Portrait,
            cx,
        );
        let h = (list_h * 0.435 * m.size)
            .min(list_h * 0.68)
            .min(col_w * 0.9 * ratio);
        let column = self.icon_strip(
            (row_ix, col),
            Some((shape, h / ratio, h, list_h)),
            c,
            m,
            window,
            cx,
        );
        let right_w = (m.width - col_w - 3.0 * m.gutter).max(14.0);
        let preview = self.home_preview(right_w, (list_h * 0.48).max(6.), c, cx);
        let detail = game.as_ref().map(|g| {
            let style = InfoStyle {
                title: if m.compact { 2.25 } else { 3.85 },
                logo: if m.compact { 0.0 } else { 6.2 },
                lines: if m.compact || osk_h > 0. || preview.is_some() {
                    0
                } else {
                    2
                },
                centered: false,
                max_w: right_w,
            };
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_4()
                .justify_center()
                .when(self.home_games(row_ix).len() > 1 && osk_h == 0., |d| {
                    d.child(h_flex().child(composition::position(
                        col,
                        self.home_games(row_ix).len(),
                        c,
                    )))
                })
                .child(self.game_info(g, style, c, window, cx))
                .when_some(preview, |d, card| d.child(card))
        });

        v_flex()
            .id("bp-crossbar")
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(axis)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(rems(m.gutter))
                    .gap(rems(m.gutter))
                    .items_stretch()
                    .child(
                        div()
                            .relative()
                            .w(rems(col_w))
                            .flex_none()
                            .when(!searching, |d| {
                                d.child(composition::axis(
                                    c,
                                    self.home_focus != super::HomeFocus::Games
                                        || self.overlay.is_some(),
                                ))
                            })
                            .child(column),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_center()
                            .overflow_hidden()
                            .children(detail),
                    ),
            )
            .into_any_element()
    }
}

//! Home's Showcase layout: a compact horizontal top row of rounded square game
//! icons floating over the full-bleed hero backdrop/video, with the focused
//! game's logo, playtime/status pills, and a direct capsule Play CTA anchored
//! at bottom-left. Widescreen preview videos play in the right-anchored
//! backdrop with Theater Dim on unfocused icons; retro clips appear in a
//! native-aspect floating card on the right.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t;

use super::glyphs::{active_kind, glyph};
use super::home::InfoStyle;
use super::{BigPictureView, Colors};
use crate::layout::Metrics;
use crate::model::main_action;
use crate::theme::CoverShape;
use irori_ui::gamepad::GamepadInput;

pub(super) const ICON_GAP: f32 = 0.85;
pub(super) const ICON_FOCUS_SCALE: f32 = 1.24;

impl BigPictureView {
    pub(super) fn tile_actions(m: Metrics) -> bool {
        !m.compact && m.width >= 71. && m.area() >= 30.
    }

    pub(super) fn render_showcase(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.home_focused();
        let (row_ix, col) = focused.unwrap_or((0, 0));
        let osk_h = self.home_osk_height(m);
        let game = self.tab_game().cloned();

        let top_rail = self.theater_chrome(
            h_flex()
                .items_center()
                .gap_3()
                .px(rems(m.gutter))
                .pt_1()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(self.shelf_switcher(row_ix, false, c, cx)),
                )
                .when(!self.home_search.searching && m.width >= 55., |d| {
                    d.child(irori_ui_bigpicture::composition::position(
                        col,
                        self.home_games(row_ix).len(),
                        c,
                    ))
                }),
            "bp-showcase-rail-theater",
            cx,
        );
        let shape = self.look.theme().covers.shape;
        let (eff_shape, ratio) =
            self.resolve_row_cover_shape(row_ix, shape, CoverShape::Landscape, cx);
        let mut icons = m;
        icons.size *= if m.compact { 0.86 } else { 1.0 };
        let (tile_w, tile_h, row_h) = icons.showcase_tile(ratio, ICON_FOCUS_SCALE, ICON_GAP);
        let icon_row = self.icon_strip(
            (row_ix, col),
            Some((eff_shape, tile_w, tile_h, row_h)),
            c,
            m,
            window,
            cx,
        );

        let body_h = (m.area() - row_h - 2.5 - osk_h).max(6.0);
        let preview_card =
            self.home_preview((m.width * 0.42).max(12.), (body_h - 1.5).max(6.), c, cx);
        let tight = m.compact || osk_h > 0.0;
        let hero_block = game.as_ref().map(|g| {
            let style = InfoStyle {
                title: if tight { 2.1 } else { 3.7 },
                logo: if tight { 0.0 } else { 6.2 },
                lines: if body_h > 22. { 1 } else { 0 },
                centered: false,
                max_w: if preview_card.is_some() {
                    m.width * 0.48
                } else {
                    m.width * 0.62
                },
            };

            v_flex()
                .gap_4()
                .child(self.game_info(g, style, c, window, cx))
                .when(!tight && self.home_focus == super::HomeFocus::Games, |d| {
                    d.child(self.home_actions(g, c, cx))
                })
        });

        let stage = h_flex()
            .id("bp-showcase-stage")
            .flex_1()
            .min_h_0()
            .w_full()
            .px(rems(m.gutter))
            .pb(rems(if osk_h > 0.0 { 0.75 } else { 1.75 }))
            .gap(rems(m.gutter))
            .items_end()
            .justify_between()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .children(hero_block),
            )
            .when_some(preview_card, |d, card| d.child(card));

        v_flex()
            .id("bp-showcase")
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(top_rail)
            .child(icon_row)
            .child(stage)
            .into_any_element()
    }

    pub(super) fn home_actions(
        &self,
        game: &irori_core::GameInfo,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = Self::game_state(game, cx);
        let action = main_action(state);
        let details_id = game.id();
        let kind = active_kind(cx);
        let primary = h_flex()
            .id("bp-showcase-play")
            .role(Role::Button)
            .cursor_pointer()
            .gap_2()
            .items_center()
            .px_5()
            .py(rems(0.625))
            .rounded_full()
            .bg(c.ring)
            .text_color(c.background)
            .font_bold()
            .text_base()
            .shadow_md()
            .child(glyph(GamepadInput::Alt, kind, c, cx))
            .child(action.label())
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.quick_action(window, cx);
                this.focus.focus(window, cx);
            }));
        let details = h_flex()
            .id("bp-showcase-details")
            .role(Role::Button)
            .cursor_pointer()
            .gap_2()
            .items_center()
            .px_4()
            .py(rems(0.625))
            .rounded_full()
            .bg(c.background.opacity(0.83))
            .border_1()
            .border_color(c.foreground.opacity(0.2))
            .text_color(c.foreground)
            .font_semibold()
            .text_sm()
            .child(glyph(GamepadInput::Confirm, kind, c, cx))
            .child(t("bigpicture.hint.details"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_page(details_id.clone(), cx);
                this.focus.focus(window, cx);
            }));
        h_flex()
            .gap_3()
            .items_center()
            .child(primary)
            .child(details)
            .into_any_element()
    }
}

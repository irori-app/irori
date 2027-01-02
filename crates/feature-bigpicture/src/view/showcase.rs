//! Home's Showcase layout: a compact horizontal top row of rounded square game
//! icons floating over the full-bleed hero backdrop/video, with the focused
//! game's logo, playtime/status pills, and a direct capsule Play CTA anchored
//! at bottom-left. Widescreen preview videos play in the right-anchored
//! backdrop with Theater Dim on unfocused icons; retro clips appear in a
//! native-aspect floating card on the right.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_ui::i18n::t;

use super::dock::FocusStripSpec;
use super::glyphs::{active_kind, glyph};
use super::home::InfoStyle;
use super::{BigPictureView, Colors};
use crate::layout::Metrics;
use crate::model::main_action;
use crate::theme::CoverShape;
use irori_ui::gamepad::GamepadInput;

const ICON_GAP: f32 = 0.85;
const ICON_FOCUS_SCALE: f32 = 1.24;

impl BigPictureView {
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
            div()
                .px(rems(m.gutter))
                .pt_1()
                .child(self.shelf_switcher(row_ix, false, c, cx)),
            "bp-showcase-rail-theater",
            cx,
        );
        let shape = self.look.theme().covers.shape;
        let (eff_shape, ratio) =
            self.resolve_row_cover_shape(row_ix, shape, CoverShape::Landscape, cx);
        let (tile_w, tile_h, row_h) = m.showcase_tile(ratio, ICON_FOCUS_SCALE, ICON_GAP);
        let icon_row = self.render_focus_strip(
            FocusStripSpec {
                row_ix,
                col,
                eff_shape,
                tile_w,
                tile_h,
                strip_h: row_h,
                focus_scale: ICON_FOCUS_SCALE,
                gap: ICON_GAP,
                id_prefix: "bp-showcase-icon",
                debug_prefix: "bp-showcase-tile",
                strip_id: "bp-showcase-icons",
                inline_video: false,
                center_empty: false,
            },
            c,
            m,
            window,
            cx,
        );

        let body_h = (m.area() - row_h - 2.5 - osk_h).max(6.0);
        let preview_card = (osk_h == 0.0)
            .then(|| {
                game.as_ref().and_then(|g| {
                    self.hybrid_preview_card(
                        &g.id(),
                        (m.width * 0.42).max(12.0),
                        (body_h - 1.5).max(6.0),
                        c.radius_lg,
                        c.foreground.opacity(0.16),
                        cx,
                    )
                })
            })
            .flatten();

        let tight = m.compact || osk_h > 0.0;
        let hero_block = game.as_ref().map(|g| {
            let style = InfoStyle {
                title: if tight { 2.0 } else { 3.25 },
                logo: if tight { 0.0 } else { 6.2 },
                lines: if tight { 0 } else { 2 },
                centered: false,
                max_w: if preview_card.is_some() {
                    m.width * 0.48
                } else {
                    m.width * 0.62
                },
            };
            let cta = self.render_showcase_cta(g, c, cx);
            v_flex()
                .gap_4()
                .child(self.game_info(g, style, c, window, cx))
                .when(!tight, |d| d.child(cta))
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

    fn render_showcase_cta(
        &self,
        game: &irori_core::GameInfo,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = Self::game_state(game, cx);
        let action = main_action(state);
        let game_id = game.id();
        let details_id = game_id.clone();
        let kind = active_kind(cx);
        let primary = h_flex()
            .id("bp-showcase-play")
            .role(Role::Button)
            .cursor_pointer()
            .gap_2()
            .items_center()
            .px_5()
            .py(px(10.))
            .rounded_full()
            .bg(c.ring)
            .text_color(c.background)
            .font_bold()
            .text_base()
            .shadow_md()
            .child(glyph(GamepadInput::Alt, kind, c, cx))
            .child(Icon::new(IconName::Play).small().text_color(c.background))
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
            .py(px(10.))
            .rounded_full()
            .bg(c.foreground.opacity(0.12))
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

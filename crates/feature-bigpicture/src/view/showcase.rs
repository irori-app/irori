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
    AnimationExt as _, AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, SpringAnimation, StatefulInteractiveElement as _,
    Styled as _, Window, div, px, rems,
};
use irori_ui::i18n::t;

use super::ambient::{THEATER_TILE_OPACITY, theater_fade};
use super::glyphs::{active_kind, glyph};
use super::home::{InfoStyle, SCROLL_SPRING};
use super::tile::{CoverSlot, drop_shadow};
use super::{BigPictureView, Colors, HomeFocus};
use crate::layout::{Metrics, strip_range, strip_start};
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
        let icon_row = self.render_showcase_icons(
            (row_ix, col),
            (eff_shape, tile_w, tile_h, row_h),
            c,
            m,
            window,
            cx,
        );

        let body_h = (m.area() - row_h - 2.5 - osk_h).max(6.0);
        let left_w = m.width * 0.48;
        let card_max_w = (m.width - left_w - 3.0 * m.gutter).max(12.0);
        let preview_card = (osk_h == 0.0)
            .then(|| {
                game.as_ref().and_then(|g| {
                    self.hybrid_preview_card(
                        &g.id(),
                        card_max_w,
                        (body_h - 1.75).max(6.0),
                        c.radius_lg,
                        c.foreground.opacity(0.16),
                        cx,
                    )
                })
            })
            .flatten();
        let has_card = preview_card.is_some();

        let tight = m.compact || osk_h > 0.0;
        let hero_block = game.as_ref().map(|g| {
            let style = InfoStyle {
                title: if tight { 2.0 } else { 3.25 },
                logo: if tight { 0.0 } else { 6.2 },
                lines: if tight { 0 } else { 2 },
                centered: false,
                max_w: if has_card { left_w } else { m.width * 0.62 },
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
            .child(
                v_flex()
                    .min_w_0()
                    .justify_end()
                    .when(has_card, |d| d.w(rems(left_w)).flex_shrink_0())
                    .when(!has_card, |d| d.flex_1())
                    .children(hero_block),
            )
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
            .id("bp-showcase")
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(top_rail)
            .child(icon_row)
            .child(stage)
            .into_any_element()
    }

    fn render_showcase_icons(
        &self,
        (row_ix, col): (usize, usize),
        (eff_shape, tile_w, tile_h, row_h): (CoverShape, f32, f32, f32),
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let games = self.home_games(row_ix);
        if games.is_empty() {
            return h_flex()
                .w_full()
                .h(rems(row_h))
                .px(rems(m.gutter))
                .items_center()
                .text_base()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.library.empty"))
                .into_any_element();
        }
        let slot = tile_w * ICON_FOCUS_SCALE + ICON_GAP;
        let shown = ((m.width - 2.0 * m.gutter + ICON_GAP) / slot)
            .floor()
            .max(1.0) as usize;
        let start = strip_start(col, games.len(), shown);
        let range = strip_range(start, games.len(), shown, 2);
        let first = range.start;
        let games_focused = self.home_focus == HomeFocus::Games && self.overlay.is_none();
        let theater_dim = self.theater_dim_active(cx);

        let icons: Vec<AnyElement> = range
            .map(|ix| {
                let g = games[ix].clone();
                let is_focused = games_focused && ix == col;
                let scale = if is_focused { ICON_FOCUS_SCALE } else { 1.0 };
                let (w, h) = (tile_w * scale, tile_h * scale);
                let key = g.id().key();
                let id = SharedString::from(format!("bp-showcase-icon-{row_ix}-{key}"));
                let box_el = self
                    .cover_art_box(&g, eff_shape, (w, h, c.radius_lg), c, window, cx)
                    .id(id.clone())
                    .debug_selector(move || format!("bp-showcase-tile-{ix}"))
                    .role(Role::Button)
                    .aria_label(SharedString::from(g.title.clone()))
                    .cursor_pointer()
                    .border_2()
                    .border_color(if is_focused {
                        c.ring
                    } else {
                        c.foreground.opacity(0.14)
                    })
                    .when(is_focused, |d| {
                        d.shadow(vec![drop_shadow(c.ring.opacity(0.45), 6., 24., 0.)])
                    })
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        this.click_cover(
                            CoverSlot::Shelf {
                                row: row_ix,
                                col: ix,
                            },
                            e.click_count(),
                            cx,
                        );
                        this.focus.focus(window, cx);
                    }));
                let wrapped = div()
                    .flex_shrink_0()
                    .w(rems(slot))
                    .h(rems(row_h))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(box_el);
                theater_fade(
                    wrapped,
                    theater_dim && !is_focused,
                    THEATER_TILE_OPACITY,
                    SharedString::from(format!("bp-showcase-dim-{row_ix}-{key}")),
                    cx,
                )
            })
            .collect();

        div()
            .id("bp-showcase-icons")
            .w_full()
            .h(rems(row_h))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .child(
                h_flex()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .children(icons)
                    .with_spring(
                        SharedString::from(format!("bp-showcase-scroll-{row_ix}")),
                        SpringAnimation::new(SCROLL_SPRING).to(start as f32),
                        move |el, v: f32| {
                            let gutter = m.gutter - (slot - tile_w) / 2.0;
                            el.left(rems(gutter + (first as f32 - v) * slot))
                        },
                    ),
            )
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

//! Home's Spotlight layout: the focused game large (its cover beside its
//! title, facts and description) above one shelf in a strip. Up and Down
//! change the shelf the strip shows.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, rems,
};
use irori_ui::motion::rise_in;

use super::home::InfoStyle;
use super::tile::drop_shadow;
use super::{BigPictureView, Colors};
use crate::layout::Metrics;

impl BigPictureView {
    pub(super) fn render_spotlight(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = m.spotlight();
        let focused = self.home_focused();
        let (row, _) = focused.unwrap_or((0, 0));
        let shape = self.look.effective_cover_style().shape;
        let game = self.tab_game().cloned();
        let key = game.as_ref().map(|g| g.id().key()).unwrap_or_default();
        let osk_h = self.home_osk_height(m);
        let hero_h = (s.hero - osk_h).max(0.0);

        let feature = game.as_ref().map(|game| {
            let id = game.id();
            self.cover_art_box(
                game,
                shape,
                (s.feature_w, s.feature_h, c.radius_lg),
                c,
                window,
                cx,
            )
            .id("bp-spotlight-cover")
            .role(Role::Button)
            .aria_label(SharedString::from(game.title.clone()))
            .cursor_pointer()
            .shadow(vec![drop_shadow(c.ring.opacity(0.35), 16., 64., 0.)])
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_page(id.clone(), cx);
                this.focus.focus(window, cx);
            }))
        });
        let info = game.as_ref().map(|game| {
            let style = InfoStyle {
                title: if m.compact { 2.5 } else { 4.0 },
                logo: if m.compact { 4.0 } else { 7.0 },
                lines: if m.compact { 2 } else { 4 },
                centered: false,
                max_w: m.width * 0.5,
            };
            self.game_info(game, style, c, window, cx)
        });
        let preview = game.as_ref().and_then(|g| {
            self.render_preview_box(
                &g.id(),
                m.width * 0.38,
                hero_h * 0.88,
                c.radius_lg,
                c.foreground.opacity(0.16),
                cx,
            )
        });
        let right = preview.or_else(|| feature.map(|f| f.into_any_element()));
        let hero = h_flex()
            .w_full()
            .h(rems(hero_h))
            .flex_shrink_0()
            .overflow_hidden()
            .px(rems(m.gutter))
            .gap(rems(m.gutter))
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .when_some(info, |d, info| d.child(info)),
            )
            .when(osk_h == 0.0, |d| d.when_some(right, |d, f| d.child(f)));

        v_flex()
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(rise_in(
                SharedString::from(format!("bp-spotlight-{key}")),
                hero,
                12.,
            ))
            .child(self.single_shelf_strip(
                row,
                focused,
                (s.strip, s.tile, shape),
                (c, m),
                window,
                cx,
            ))
            .into_any_element()
    }
}

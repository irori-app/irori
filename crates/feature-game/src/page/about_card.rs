//! The About card atop the body's main column: the details line (release
//! date, platforms, genres), the compatibility and score badges, and the
//! store description with its sources. Long descriptions are
//! clamped behind "Read more", measured after layout rather than guessed.

use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, canvas, div, linear_color_stop, linear_gradient, px, rems,
};
use irori_core::GameInfo;
use irori_ui::i18n::t;

use super::GamePage;
use super::ui::sm;
use crate::load::Load;

impl GamePage {
    fn has_description_or_body(&self, game: &GameInfo, cx: &Context<Self>) -> bool {
        let viewer = irori_ui::models(cx).settings.read(cx).app.ui.viewer_mode;
        self.description_text(game, false).is_some()
            || matches!(self.extra, Load::Loading | Load::Failed(_))
            || (!viewer && matches!(self.extra, Load::Ready(_)))
            || crate::redmod::applies(game, cx)
            || crate::recomp_setup::render_game_page_card(&self.id, cx).is_some()
    }

    pub(super) fn render_about_card(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ink = self.ink;
        let meta = self
            .render_meta_line(game, cx)
            .map(|s| sm(s, ink.panel_muted).line_clamp(2));
        let mut badges = Vec::new();
        if let Some(reviews) = self.render_reception_badge(cx) {
            badges.push(reviews);
        }
        badges.extend(self.render_about_badges(game, cx));
        let badges = (!badges.is_empty()).then(|| {
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .flex_wrap()
                .children(badges)
        });
        let show_body = self.has_description_or_body(game, cx);
        if meta.is_none() && badges.is_none() && !show_body {
            return None;
        }
        let clamp_rem = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .about_section_size
            .clamp_rem();
        let body_section = show_body.then(|| {
            let body = self.render_about(game, cx);
            let Some(max_rem) = clamp_rem else {
                return v_flex()
                    .id("game-about-body")
                    .debug_selector(|| "game-about-body".into())
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .child(body)
                    .into_any_element();
            };

            // Measure the description's full height to learn whether it overflows.
            let measured = self.about_height.clone();
            let measure = canvas(
                move |bounds, window, _| {
                    let height = bounds.size.height;
                    let changed = measured
                        .get()
                        .is_none_or(|prev| (prev - height).abs() > px(0.5));
                    if changed {
                        measured.set(Some(height));
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            let clamp = window.rem_size() * max_rem;
            let overflows = self.about_height.get().is_some_and(|h| h > clamp + px(1.));
            let expanded = self.about_expanded;
            let inner = div()
                .relative()
                .w_full()
                .min_w_0()
                .child(measure)
                .child(body);
            let mut clip = div()
                .id("game-about-body")
                .debug_selector(|| "game-about-body".into())
                .relative()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .when(!expanded, |d| d.max_h(rems(max_rem)))
                .child(inner);
            if overflows && !expanded {
                let fade = linear_gradient(
                    180.,
                    linear_color_stop(ink.panel.opacity(0.), 0.),
                    linear_color_stop(ink.panel, 1.),
                );
                clip = clip.child(
                    div()
                        .id("game-about-fade")
                        .debug_selector(|| "game-about-fade".into())
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(rems(2.5))
                        .bg(fade),
                );
            }
            let toggle = overflows.then(|| {
                Button::new("about-read-more")
                    .debug_selector(|| "about-read-more".into())
                    .ghost()
                    .xsmall()
                    .label(if expanded {
                        t("game.about.show_less")
                    } else {
                        t("game.header.read_more")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.about_expanded = !this.about_expanded;
                        cx.notify();
                    }))
            });
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .items_start()
                .child(clip)
                .children(toggle)
                .into_any_element()
        });

        Some(
            super::panel(ink.panel, cx)
                .id("game-about-card")
                .debug_selector(|| "game-about-card".into())
                .p_4()
                .gap_3()
                .child(super::section_title(t("game.info.tab_about"), ink.text))
                .children(meta)
                .children(badges)
                .children(body_section)
                .into_any_element(),
        )
    }

    #[cfg(test)]
    pub(crate) fn clear_about_height_for_test(&self) {
        self.about_height.set(None);
    }
}

//! Fallback Achievements summary view shown when only cached
//! [`GameAchievements`] totals are available (before the full per-achievement
//! list has loaded).

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Styled as _, StyledImage as _, Window, div, relative, rems,
};
use irori_services::{GameAchievements, Unlock};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::super::preview::{card_box, col, trunc};
use crate::text;
use crate::view::{BigPictureView, Colors};

/// Maximum summary unlocks shown in the fallback view when only `GameAchievements` is available.
const MAX_FALLBACK_UNLOCKS: usize = 8;

impl BigPictureView {
    pub(super) fn render_summary_achievements(
        &self,
        cached: Option<&GameAchievements>,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ach) = cached.filter(|a| a.total > 0) else {
            let key = if cached.is_some() {
                "bigpicture.overlay.no_achievements"
            } else {
                "bigpicture.page.tab.achievements"
            };
            return card_box(c)
                .py_8()
                .px_4()
                .items_center()
                .gap_2()
                .text_color(c.muted_foreground)
                .child(
                    Icon::new(IconName::Trophy)
                        .size(rems(2.25))
                        .text_color(c.primary.opacity(0.65)),
                )
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(t(key)),
                )
                .when(cached.is_none(), |d| {
                    d.child(
                        div()
                            .text_sm()
                            .text_center()
                            .child(t("bigpicture.page.achievements_empty_hint")),
                    )
                })
                .into_any_element();
        };
        let fraction = (ach.unlocked as f32 / ach.total as f32).clamp(0.0, 1.0);
        let pct = SharedString::from(format!("{}%", (fraction * 100.0).round() as u32));
        let heading = t_args(
            "bigpicture.overlay.achievements_progress",
            &[
                ("unlocked", &ach.unlocked.to_string()),
                ("total", &ach.total.to_string()),
            ],
        );
        let source = if ach.history.is_empty() {
            &ach.recent
        } else {
            &ach.history
        };
        let unlocks: Vec<Unlock> = source.iter().take(MAX_FALLBACK_UNLOCKS).cloned().collect();
        let summary_card = card_box(c)
            .p_4()
            .gap_2p5()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_baseline()
                    .gap_3()
                    .child(trunc(heading).text_base().font_bold())
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_base()
                            .font_bold()
                            .text_color(c.primary)
                            .child(pct),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(rems(0.5))
                    .rounded_full()
                    .bg(c.foreground.opacity(0.14))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(fraction))
                            .rounded_full()
                            .bg(c.primary),
                    ),
            );
        let list = if unlocks.is_empty() {
            card_box(c)
                .p_4()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.page.achievements_start"))
                .into_any_element()
        } else {
            let n = unlocks.len();
            card_box(c)
                .overflow_hidden()
                .children(unlocks.into_iter().enumerate().map(|(ix, u)| {
                    self.render_fallback_unlock_row(ix, &u, ix + 1 == n, c, window, cx)
                }))
                .into_any_element()
        };
        col()
            .gap_3()
            .child(summary_card)
            .child(list)
            .into_any_element()
    }

    fn render_fallback_unlock_row(
        &self,
        ix: usize,
        unlock: &Unlock,
        last: bool,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon_px = physical_width(rems(2.35), window);
        let image = (!unlock.icon.is_empty())
            .then(|| art_img(&unlock.icon, icon_px, true, cx))
            .flatten();
        let subtitle = text::last_played(&unlock.at);
        let rarity = (unlock.rarity > 0.0).then(|| {
            t_args(
                "bigpicture.overlay.notice.rarity",
                &[("percent", &format!("{:.1}", unlock.rarity))],
            )
        });
        let badge = div()
            .size(rems(2.35))
            .flex_shrink_0()
            .rounded(rems(0.55))
            .overflow_hidden()
            .bg(c.primary.opacity(0.14))
            .border_1()
            .border_color(c.primary.opacity(0.35))
            .map(|d| match image {
                Some(img) => d.child(
                    img.image_cache(&self.image_cache)
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                ),
                None => d
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Trophy).small().text_color(c.primary)),
            });
        h_flex()
            .id(("bp-ach-row", ix))
            .w_full()
            .min_w_0()
            .px_4()
            .py_2p5()
            .gap_3()
            .items_center()
            .when(!last, |d| {
                d.border_b_1().border_color(c.foreground.opacity(0.08))
            })
            .child(badge)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(trunc(unlock.name.clone()).text_sm().font_bold())
                    .when_some(subtitle, |d, when| {
                        d.child(trunc(when).text_xs().text_color(c.muted_foreground))
                    }),
            )
            .when_some(rarity, |d, r| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_semibold()
                        .text_color(c.muted_foreground)
                        .child(r),
                )
            })
            .into_any_element()
    }
}

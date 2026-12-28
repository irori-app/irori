//! Fallback Achievements summary view shown when only cached
//! [`GameAchievements`] totals are available (before the full per-achievement
//! list has loaded).

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_services::{GameAchievements, Unlock};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::super::preview::{AchIconStyle, ach_icon_box, card_box, col, trunc};
use crate::text;
use crate::view::row_helpers::{bp_empty_state, bp_muted, bp_muted_xs, bp_subtext};
use crate::view::tab_rail::bp_progress_bar;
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
                .child(bp_empty_state(IconName::Trophy, t(key), c))
                .when(cached.is_none(), |d| {
                    d.child(bp_muted(t("bigpicture.page.achievements_empty_hint"), c).text_center())
                })
                .into_any_element();
        };
        let fraction = (ach.unlocked as f32 / ach.total as f32).clamp(0.0, 1.0);
        let pct: SharedString = if ach.partial {
            ach.unlocked.to_string()
        } else {
            format!("{}%", (fraction * 100.0).round() as u32)
        }
        .into();
        let heading = if ach.partial {
            t("bigpicture.ach.unlocked")
        } else {
            t_args(
                "bigpicture.overlay.achievements_progress",
                &[
                    ("unlocked", &ach.unlocked.to_string()),
                    ("total", &ach.total.to_string()),
                ],
            )
        };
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
            .when(!ach.partial, |d| {
                d.child(bp_progress_bar(fraction, 0.5, c.primary, c))
            });

        let list = if unlocks.is_empty() {
            card_box(c)
                .p_4()
                .child(bp_muted(t("bigpicture.page.achievements_start"), c))
                .into_any_element()
        } else {
            let n = unlocks.len();
            let icon_px = physical_width(rems(2.35), window);
            card_box(c)
                .overflow_hidden()
                .children(unlocks.into_iter().enumerate().map(|(ix, u)| {
                    let image = (!u.icon.is_empty())
                        .then(|| art_img(&u.icon, icon_px, true, cx))
                        .flatten();
                    let rarity = (u.rarity > 0.0).then(|| {
                        t_args(
                            "bigpicture.overlay.notice.rarity",
                            &[("percent", &format!("{:.1}", u.rarity))],
                        )
                    });
                    h_flex()
                        .id(("bp-ach-row", ix))
                        .w_full()
                        .min_w_0()
                        .px_4()
                        .py_2p5()
                        .gap_3()
                        .items_center()
                        .when(ix + 1 < n, |d| {
                            d.border_b_1().border_color(c.foreground.opacity(0.08))
                        })
                        .child(ach_icon_box(
                            image,
                            &self.image_cache,
                            AchIconStyle::trophy(2.35, Some(0.35), c),
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(trunc(u.name).text_sm().font_bold())
                                .when_some(text::last_played(&u.at), |d, when| {
                                    d.child(bp_subtext(when, c.muted_foreground))
                                }),
                        )
                        .when_some(rarity, |d, r| {
                            d.child(bp_muted_xs(r, c).flex_shrink_0().font_semibold())
                        })
                }))
                .into_any_element()
        };
        col()
            .gap_3()
            .child(summary_card)
            .child(list)
            .into_any_element()
    }
}

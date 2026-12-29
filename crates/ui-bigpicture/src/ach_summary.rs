//! Fallback Achievements summary view shown when only cached
//! [`GameAchievements`] totals are available (before the full per-achievement
//! list has loaded).

use crate::ach_cache::RarityTier;
use crate::row_helpers::bp_h_box;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use gpui_kit::{Role, StatefulInteractiveElement as _};
use irori_core::Achievement;
use irori_services::{GameAchievements, Unlock};
use irori_ui::art::LruImageCache;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use crate::Colors;
use crate::page_helpers::{AchIconStyle, ach_icon_box, card_box, col, trunc};
use crate::row_helpers::{bp_empty_state, bp_muted, bp_muted_xs, bp_subtext};
use crate::tab_rail::bp_progress_bar;
use crate::text;

/// Maximum summary unlocks shown in the fallback view when only `GameAchievements` is available.
const MAX_FALLBACK_UNLOCKS: usize = 8;

/// Rounding near the end of a long list must not imply that the last unlock is done.
pub fn percentage(unlocked: usize, total: usize) -> String {
    let limit = if total > 0 && unlocked == total {
        100
    } else {
        99
    };
    let pct = (100. * unlocked as f64 / total.max(1) as f64).round() as u32;
    format!("{}%", pct.min(limit))
}

/// Explain why a direct visit from the Dock does not have a list yet.
pub fn notice(key: &'static str, c: Colors) -> AnyElement {
    card_box(c)
        .py_8()
        .px_4()
        .items_center()
        .gap_2()
        .child(bp_empty_state(IconName::Trophy, t(key), c))
        .when(
            key == "bigpicture.status.offline"
                || key == "bigpicture.overlay.drawer.no_achievements",
            |d| d.child(bp_muted(t("bigpicture.page.achievements_empty_hint"), c).text_center()),
        )
        .into_any_element()
}

/// Render the fallback Achievements summary view for a game when only cached
/// [`GameAchievements`] totals are available.
pub fn render_summary_achievements(
    cached: Option<&GameAchievements>,
    image_cache: &Entity<LruImageCache>,
    c: Colors,
    window: &mut Window,
    cx: &mut App,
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
        percentage(ach.unlocked, ach.total)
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

    // A store can supply counts without a dated history. Do not tell a
    // player who already has unlocks to start playing.
    if unlocks.is_empty() && ach.unlocked > 0 {
        return col().child(summary_card).into_any_element();
    }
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
                        image_cache,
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

pub fn recent_card(
    image_cache: &Entity<LruImageCache>,
    ach: &Achievement,
    c: Colors,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let icon_px = physical_width(rems(2.3), window);
    let img = (!ach.image_unlocked.is_empty())
        .then(|| art_img(&ach.image_unlocked, icon_px, true, cx))
        .flatten();
    let when = ach.unlock_time().and_then(text::last_played);
    v_flex()
        .w_full()
        .gap_1p5()
        .pt_2()
        .border_t_1()
        .border_color(c.foreground.opacity(0.08))
        .child(bp_muted_xs(t("bigpicture.ach.recently_unlocked"), c).font_bold())
        .child(
            bp_h_box(0.65, c.foreground.opacity(0.05), c.foreground.opacity(0.08))
                .min_w_0()
                .p_2()
                .gap_2()
                .child(ach_icon_box(
                    img,
                    image_cache,
                    AchIconStyle::trophy(2.3, None, c),
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            trunc(ach.name.clone())
                                .text_xs()
                                .font_bold()
                                .text_color(c.foreground),
                        )
                        .when_some(when, |d, w| {
                            d.child(bp_subtext(w, c.muted_foreground).text_size(rems(0.68)))
                        }),
                ),
        )
        .into_any_element()
}

pub fn rarity_rows(
    counts: [(RarityTier, usize, usize); 4],
    partial: bool,
    ach_rarity: Option<RarityTier>,
    (focused_ix, horizontal): (Option<usize>, bool),
    c: Colors,
    mut select: impl FnMut(usize, RarityTier) -> irori_ui::components::RowClickFn,
) -> Vec<AnyElement> {
    counts
        .into_iter()
        .enumerate()
        .map(|(ix, (tier, u, tot))| {
            let selected = ach_rarity == Some(tier);
            let focused = focused_ix == Some(ix);
            let accent = tier.color(c);
            let (bg, bd) = if focused {
                (accent.opacity(0.22), c.primary)
            } else if selected {
                (accent.opacity(0.18), accent.opacity(0.70))
            } else {
                (c.foreground.opacity(0.04), gpui_kit::transparent_black())
            };
            bp_h_box(0.6, bg, bd)
                .id(("bp-ach-rarity", ix))
                .role(Role::Button)
                .aria_selected(selected)
                .aria_label(tier.label())
                .px_2p5()
                .py_1p5()
                .gap_2()
                .when(horizontal, |d| {
                    d.flex_1().w_auto().min_w_0().gap_1().px_2().py_1()
                })
                .justify_between()
                .border_2()
                .cursor_pointer()
                .when(!focused && !selected, |d| {
                    d.hover(|s| s.bg(c.foreground.opacity(0.08)))
                })
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .when(!horizontal, |d| {
                            d.child(Icon::new(IconName::Trophy).xsmall().text_color(accent))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_bold()
                                .text_color(accent)
                                .child(tier.label()),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .font_bold()
                        .text_color(if selected {
                            c.foreground
                        } else {
                            c.muted_foreground
                        })
                        .child(if partial {
                            u.to_string()
                        } else {
                            format!("{u}/{tot}")
                        }),
                )
                .on_click(select(ix, tier))
                .into_any_element()
        })
        .collect()
}

pub fn points(a: &crate::ach_cache::AchCache, c: Colors) -> Option<gpui_kit::Div> {
    let mut parts = Vec::new();
    if a.points_total > 0 {
        parts.push(
            t_args(
                "bigpicture.ach.summary_points",
                &[
                    ("unlocked", &a.points_unlocked.to_string()),
                    ("total", &a.points_total.to_string()),
                ],
            )
            .to_string(),
        );
    }
    if a.hardcore_count > 0 {
        parts.push(
            t_args(
                "bigpicture.ach.summary_hardcore",
                &[("count", &a.hardcore_count.to_string())],
            )
            .to_string(),
        );
    }
    (!parts.is_empty()).then(|| bp_muted_xs(parts.join(" · ").into(), c).truncate())
}

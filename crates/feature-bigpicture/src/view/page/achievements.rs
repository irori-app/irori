//! Full 10-foot Achievements tab for the Big Picture Game Page: rarity tier
//! breakdown (`Ultra rare / Rare / Uncommon / Common`), `All / Unlocked /
//! Locked` filter bar, spoiler-safe hidden achievement reveal, and
//! controller-scrollable full achievement list.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
    div, relative, rems,
};
use irori_core::Achievement;
use irori_core::util::parse_rfc3339;
use irori_services::{GameAchievements, Unlock};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::preview::{card_box, col, trunc};
use crate::text;
use crate::view::{AchievementFilter, BigPictureView, Colors, PageFocus};

/// Maximum summary unlocks shown in the fallback view when only `GameAchievements` is available.
const MAX_FALLBACK_UNLOCKS: usize = 8;
/// Achievement icon side in rem.
const ACH_ICON_REM: f32 = 2.65;

/// Global unlock rarity tier, matching console trophy tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RarityTier {
    UltraRare,
    Rare,
    Uncommon,
    Common,
}

impl RarityTier {
    pub fn classify(rarity_pct: f32) -> Self {
        if rarity_pct > 0.0 && rarity_pct < 10.0 {
            Self::UltraRare
        } else if rarity_pct > 0.0 && rarity_pct < 25.0 {
            Self::Rare
        } else if rarity_pct > 0.0 && rarity_pct < 50.0 {
            Self::Uncommon
        } else {
            Self::Common
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::UltraRare => "bigpicture.ach.rarity_ultra_rare",
            Self::Rare => "bigpicture.ach.rarity_rare",
            Self::Uncommon => "bigpicture.ach.rarity_uncommon",
            Self::Common => "bigpicture.ach.rarity_common",
        })
    }

    pub fn color(self, c: Colors) -> Hsla {
        match self {
            Self::UltraRare => c.yellow,
            Self::Rare => c.primary,
            Self::Uncommon => c.blue,
            Self::Common => c.muted_foreground,
        }
    }
}

/// Compute `(unlocked, total)` counts for each [`RarityTier`].
pub(crate) fn rarity_tier_counts(list: &[Achievement]) -> [(RarityTier, usize, usize); 4] {
    let mut counts = [
        (RarityTier::UltraRare, 0usize, 0usize),
        (RarityTier::Rare, 0usize, 0usize),
        (RarityTier::Uncommon, 0usize, 0usize),
        (RarityTier::Common, 0usize, 0usize),
    ];
    for a in list {
        let ix = match RarityTier::classify(a.rarity) {
            RarityTier::UltraRare => 0,
            RarityTier::Rare => 1,
            RarityTier::Uncommon => 2,
            RarityTier::Common => 3,
        };
        counts[ix].2 += 1;
        if a.is_unlocked() {
            counts[ix].1 += 1;
        }
    }
    counts
}

/// Filter and sort full achievements: unlocked newest-first, then locked by
/// highest global unlock percentage first (most achievable next).
pub(crate) fn filtered_achievements(
    list: Option<&[Achievement]>,
    filter: AchievementFilter,
) -> Vec<Achievement> {
    let Some(list) = list else {
        return Vec::new();
    };
    let mut items: Vec<Achievement> = list
        .iter()
        .filter(|a| match filter {
            AchievementFilter::All => true,
            AchievementFilter::Unlocked => a.is_unlocked(),
            AchievementFilter::Locked => !a.is_unlocked(),
        })
        .cloned()
        .collect();
    items.sort_by(|a, b| {
        b.is_unlocked()
            .cmp(&a.is_unlocked())
            .then_with(|| {
                if a.is_unlocked() {
                    let ta = a.unlock_time().and_then(parse_rfc3339).unwrap_or(i64::MIN);
                    let tb = b.unlock_time().and_then(parse_rfc3339).unwrap_or(i64::MIN);
                    tb.cmp(&ta)
                } else {
                    b.rarity.total_cmp(&a.rarity)
                }
            })
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });
    items
}

impl BigPictureView {
    pub(super) fn render_achievements_tab(
        &self,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = self.page.as_ref() else {
            return div().into_any_element();
        };
        if let Some(full) = page.extras.achievement_list.as_deref()
            && !full.is_empty()
        {
            return self.render_full_achievements(full, c, window, cx);
        }
        self.render_summary_achievements(page.extras.achievements.as_ref(), c, window, cx)
    }

    fn render_full_achievements(
        &self,
        full: &[Achievement],
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = self.page.as_ref() else {
            return div().into_any_element();
        };
        let total = full.len();
        let unlocked_count = full.iter().filter(|a| a.is_unlocked()).count();
        let locked_count = total.saturating_sub(unlocked_count);
        let fraction = (unlocked_count as f32 / total as f32).clamp(0.0, 1.0);
        let pct = SharedString::from(format!("{}%", (fraction * 100.0).round() as u32));
        let counts = rarity_tier_counts(full);
        let is_dark = c.background.l < 0.5;
        let in_pane = page.focus == PageFocus::Pane && self.overlay.is_none();

        let tiers_row = h_flex()
            .gap_2p5()
            .items_center()
            .children(counts.into_iter().map(|(tier, u, tot)| {
                let col_accent = tier.color(c);
                v_flex()
                    .items_center()
                    .gap_0p5()
                    .px_2p5()
                    .py_1p5()
                    .rounded(rems(0.6))
                    .bg(c.foreground.opacity(if is_dark { 0.05 } else { 0.04 }))
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(Icon::new(IconName::Trophy).xsmall().text_color(col_accent))
                            .child(
                                div()
                                    .text_xs()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .child(format!("{u}/{tot}")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(rems(0.68))
                            .text_color(c.muted_foreground)
                            .child(tier.label()),
                    )
            }));

        let summary_card = card_box(c)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_4()
                    .child(
                        v_flex().gap_0p5().child(
                            h_flex()
                                .gap_2p5()
                                .items_baseline()
                                .child(
                                    div()
                                        .text_2xl()
                                        .font_extrabold()
                                        .text_color(c.primary)
                                        .child(pct),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(c.foreground)
                                        .child(t_args(
                                            "bigpicture.overlay.achievements_progress",
                                            &[
                                                ("unlocked", &unlocked_count.to_string()),
                                                ("total", &total.to_string()),
                                            ],
                                        )),
                                ),
                        ),
                    )
                    .child(tiers_row),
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

        let filter_pill = |target: AchievementFilter, label: SharedString| {
            let active = page.ach_filter == target;
            div()
                .id(match target {
                    AchievementFilter::All => "bp-ach-filter-all",
                    AchievementFilter::Unlocked => "bp-ach-filter-unlocked",
                    AchievementFilter::Locked => "bp-ach-filter-locked",
                })
                .px_3()
                .py_1()
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .text_xs()
                .font_bold()
                .map(|d| {
                    if active {
                        d.bg(c.primary)
                            .border_color(c.primary)
                            .text_color(c.primary_foreground)
                    } else {
                        d.bg(c.foreground.opacity(if is_dark { 0.08 } else { 0.06 }))
                            .border_color(gpui_kit::transparent_black())
                            .text_color(c.muted_foreground)
                            .hover(|s| s.bg(c.foreground.opacity(0.14)))
                    }
                })
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(page) = &mut this.page {
                        page.focus = PageFocus::Pane;
                        page.ach_filter = target;
                        page.ach_ix = 0;
                        page.ach_scroll.scroll_to_item(0);
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
        };

        let filters = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(filter_pill(
                AchievementFilter::All,
                t_args(
                    "bigpicture.ach.filter_all",
                    &[("count", &total.to_string())],
                ),
            ))
            .child(filter_pill(
                AchievementFilter::Unlocked,
                t_args(
                    "bigpicture.ach.filter_unlocked",
                    &[("count", &unlocked_count.to_string())],
                ),
            ))
            .child(filter_pill(
                AchievementFilter::Locked,
                t_args(
                    "bigpicture.ach.filter_locked",
                    &[("count", &locked_count.to_string())],
                ),
            ));

        let items = filtered_achievements(Some(full), page.ach_filter);
        let active_ix = page.ach_ix.min(items.len().saturating_sub(1));
        let list_el: AnyElement = if items.is_empty() {
            card_box(c)
                .p_5()
                .items_center()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.page.achievements_start"))
                .into_any_element()
        } else {
            v_flex()
                .id("bp-ach-full-list")
                .track_scroll(&page.ach_scroll)
                .flex_1()
                .min_h_0()
                .w_full()
                .gap_1p5()
                .pr_1()
                .overflow_y_scroll()
                .children(items.into_iter().enumerate().map(|(ix, ach)| {
                    let focused = in_pane && ix == active_ix;
                    let revealed = page.ach_revealed.contains(&ach.id);
                    self.render_full_achievement_row(ix, &ach, focused, revealed, c, window, cx)
                }))
                .into_any_element()
        };

        v_flex()
            .w_full()
            .h_full()
            .min_h_0()
            .gap_3()
            .child(summary_card)
            .child(filters)
            .child(list_el)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_full_achievement_row(
        &self,
        ix: usize,
        ach: &Achievement,
        focused: bool,
        revealed: bool,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unlocked = ach.is_unlocked();
        let hidden_covered = !unlocked && !ach.visible && !revealed;
        let is_dark = c.background.l < 0.5;
        let icon_px = physical_width(rems(ACH_ICON_REM), window);
        let icon_url = if unlocked {
            ach.image_unlocked.as_str()
        } else if !ach.image_locked.is_empty() {
            ach.image_locked.as_str()
        } else {
            ach.image_unlocked.as_str()
        };
        let image = (!icon_url.is_empty() && !hidden_covered)
            .then(|| art_img(icon_url, icon_px, true, cx))
            .flatten();

        let tier = RarityTier::classify(ach.rarity);
        let tier_color = tier.color(c);
        let title: SharedString = if hidden_covered {
            t("bigpicture.ach.hidden_title")
        } else {
            SharedString::from(ach.name.clone())
        };
        let desc: Option<SharedString> = if hidden_covered {
            Some(t("bigpicture.ach.hidden_hint"))
        } else {
            (!ach.description.trim().is_empty())
                .then(|| SharedString::from(ach.description.clone()))
        };
        let status_text: SharedString = if unlocked {
            ach.unlock_time()
                .and_then(text::last_played)
                .unwrap_or_else(|| t("bigpicture.ach.unlocked"))
        } else {
            t("bigpicture.ach.not_unlocked")
        };

        let icon_box = div()
            .size(rems(ACH_ICON_REM))
            .flex_shrink_0()
            .relative()
            .rounded(rems(0.55))
            .overflow_hidden()
            .bg(if unlocked {
                c.primary.opacity(0.16)
            } else {
                c.foreground.opacity(0.08)
            })
            .border_1()
            .border_color(if unlocked {
                c.primary.opacity(0.42)
            } else {
                c.foreground.opacity(0.12)
            })
            .map(|d| match image {
                Some(img) => d.child(
                    img.image_cache(&self.image_cache)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .when(!unlocked, |el| el.opacity(0.45)),
                ),
                None => d.flex().items_center().justify_center().child(
                    Icon::new(if unlocked {
                        IconName::Trophy
                    } else {
                        IconName::Lock
                    })
                    .small()
                    .text_color(if unlocked {
                        c.primary
                    } else {
                        c.muted_foreground
                    }),
                ),
            })
            .when(!unlocked, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0p5()
                        .right_0p5()
                        .p_0p5()
                        .rounded_full()
                        .bg(gpui_kit::black().opacity(0.72))
                        .child(
                            Icon::new(IconName::Lock)
                                .xsmall()
                                .text_color(gpui_kit::white().opacity(0.85)),
                        ),
                )
            });

        let ach_id_click = ach.id.clone();
        h_flex()
            .id(("bp-ach-full-row", ix))
            .role(Role::MenuItem)
            .aria_selected(focused)
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2p5()
            .gap_3()
            .items_center()
            .rounded(rems(0.75))
            .border_1()
            .cursor_pointer()
            .map(|d| {
                if focused {
                    d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.14 }))
                        .border_color(c.primary.opacity(0.85))
                } else {
                    d.bg(c.background.opacity(if is_dark { 0.42 } else { 0.65 }))
                        .border_color(c.foreground.opacity(0.08))
                        .hover(|s| s.bg(c.foreground.opacity(0.08)))
                }
            })
            .child(icon_box)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        trunc(title)
                            .text_sm()
                            .font_bold()
                            .text_color(if unlocked || focused {
                                c.foreground
                            } else {
                                c.foreground.opacity(0.82)
                            }),
                    )
                    .when_some(desc, |d, text| {
                        d.child(
                            div()
                                .min_w_0()
                                .line_clamp(2)
                                .text_xs()
                                .text_color(c.muted_foreground)
                                .child(text),
                        )
                    }),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .items_end()
                    .gap_0p5()
                    .when(ach.rarity > 0.0, |d| {
                        d.child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .font_semibold()
                                .text_color(tier_color)
                                .child(Icon::new(IconName::Trophy).xsmall().text_color(tier_color))
                                .child(format!("{} · {:.1}%", tier.label(), ach.rarity)),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(if unlocked {
                                c.foreground.opacity(0.75)
                            } else {
                                c.muted_foreground
                            })
                            .child(status_text),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(page) = &mut this.page {
                    page.focus = PageFocus::Pane;
                    page.ach_ix = ix;
                    if hidden_covered {
                        page.ach_revealed.insert(ach_id_click.clone());
                    }
                }
                this.focus.focus(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_summary_achievements(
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

//! Full 10-foot Achievements tab for the Big Picture Game Page: rarity tier
//! breakdown (`Ultra rare / Rare / Uncommon / Common`), points and hardcore
//! summary, `All / Unlocked / Locked` filter bar, spoiler-safe hidden
//! achievement reveal, and a virtualized (`v_virtual_list`) controller-driven
//! list with `AchievementGroup` set headings, `AchievementKind` badges,
//! points, hardcore badges, and progress bars.

mod cache;
mod rail;
mod summary;

pub(crate) use cache::{AchCache, RarityTier};

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
    div, relative, rems,
};
use irori_core::achievement_sets::SetProgress;
use irori_core::{Achievement, AchievementKind};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::preview::{card_box, trunc};
use crate::text;
use crate::view::{AchFocus, AchievementFilter, BigPictureView, Colors};
use cache::{ACH_ROW_REMS, ACH_SET_REMS, AchRow};

/// Achievement icon side in rem.
const ACH_ICON_REM: f32 = 2.45;

fn kind_badge(kind: AchievementKind, c: Colors) -> (SharedString, Hsla) {
    match kind {
        AchievementKind::Progression => (t("bigpicture.ach.kind_progression"), c.info),
        AchievementKind::WinCondition => (t("bigpicture.ach.kind_win_condition"), c.green),
        AchievementKind::Missable => (t("bigpicture.ach.kind_missable"), c.danger),
    }
}

fn small_pill(label: SharedString, accent: Hsla, is_dark: bool) -> AnyElement {
    div()
        .flex_shrink_0()
        .px_1p5()
        .py_0p5()
        .rounded_full()
        .border_1()
        .bg(accent.opacity(if is_dark { 0.18 } else { 0.12 }))
        .border_color(accent.opacity(if is_dark { 0.42 } else { 0.30 }))
        .text_size(rems(0.65))
        .font_bold()
        .text_color(accent)
        .child(label)
        .into_any_element()
}

impl BigPictureView {
    pub(super) fn render_achievements_tab(
        &mut self,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_full = self
            .page
            .as_ref()
            .and_then(|p| p.extras.achievement_list.as_deref())
            .is_some_and(|l| !l.is_empty());
        if has_full {
            return self.render_full_achievements(c, window, cx);
        }
        let cached = self
            .page
            .as_ref()
            .and_then(|p| p.extras.achievements.clone());
        self.render_summary_achievements(cached.as_ref(), c, window, cx)
    }

    fn render_full_achievements(
        &mut self,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rem = window.rem_size();
        let (
            total,
            unlocked_count,
            hardcore_count,
            points_unlocked,
            points_total,
            counts,
            active_filter,
            active_sort,
            rows_empty,
            sizes,
            ach_scroll,
        ) = {
            let Some(page) = self.page.as_mut() else {
                return div().into_any_element();
            };
            page.ach_cache.ensure_sizes(rem);
            (
                page.ach_cache.total_count,
                page.ach_cache.unlocked_count,
                page.ach_cache.hardcore_count,
                page.ach_cache.points_unlocked,
                page.ach_cache.points_total,
                page.ach_cache.rarity_counts,
                page.ach_filter,
                page.ach_sort,
                page.ach_cache.rows.is_empty(),
                page.ach_cache.sizes.clone(),
                page.ach_scroll.clone(),
            )
        };
        let locked_count = total.saturating_sub(unlocked_count);
        let fraction = if total == 0 {
            0.0
        } else {
            (unlocked_count as f32 / total as f32).clamp(0.0, 1.0)
        };
        let pct = SharedString::from(format!("{}%", (fraction * 100.0).round() as u32));
        let is_dark = c.background.l < 0.5;

        let tiers_row =
            h_flex()
                .flex_shrink_0()
                .gap_1p5()
                .items_center()
                .children(counts.into_iter().map(|(tier, u, tot)| {
                    let col_accent = tier.color(c);
                    h_flex()
                        .gap_1()
                        .items_center()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .border_1()
                        .border_color(col_accent.opacity(if is_dark { 0.24 } else { 0.18 }))
                        .bg(c.foreground.opacity(if is_dark { 0.05 } else { 0.04 }))
                        .child(Icon::new(IconName::Trophy).xsmall().text_color(col_accent))
                        .child(
                            div()
                                .text_xs()
                                .font_bold()
                                .text_color(c.foreground)
                                .child(format!("{u}/{tot}")),
                        )
                        .child(
                            div()
                                .text_size(rems(0.66))
                                .text_color(c.muted_foreground)
                                .child(tier.label()),
                        )
                }));

        let summary_card = card_box(c)
            .px_3p5()
            .py_2p5()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xl()
                                    .font_extrabold()
                                    .text_color(c.primary)
                                    .child(pct),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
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
                            )
                            .when(points_total > 0, |r| {
                                r.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(c.muted_foreground)
                                        .child(t_args(
                                            "bigpicture.ach.summary_points",
                                            &[
                                                ("unlocked", &points_unlocked.to_string()),
                                                ("total", &points_total.to_string()),
                                            ],
                                        )),
                                )
                            })
                            .when(hardcore_count > 0, |r| {
                                r.child(small_pill(
                                    t_args(
                                        "bigpicture.ach.summary_hardcore",
                                        &[("count", &hardcore_count.to_string())],
                                    ),
                                    c.primary,
                                    is_dark,
                                ))
                            }),
                    )
                    .child(tiers_row),
            )
            .child(
                div()
                    .w_full()
                    .h(rems(0.35))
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
            let active = active_filter == target;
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
                        page.ach_focus = AchFocus::Grid;
                        page.set_ach_filter(target);
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
        };

        let sort_label = t_args(
            "bigpicture.ach.sort_by",
            &[("order", active_sort.label().as_str())],
        );
        let sort_pill = h_flex()
            .id("bp-ach-sort-cycle")
            .flex_shrink_0()
            .px_3()
            .py_1()
            .gap_1p5()
            .items_center()
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .text_xs()
            .font_bold()
            .bg(c.foreground.opacity(if is_dark { 0.08 } else { 0.06 }))
            .border_color(c.foreground.opacity(0.10))
            .text_color(c.foreground.opacity(0.88))
            .hover(|s| s.bg(c.foreground.opacity(0.14)))
            .child(
                Icon::new(IconName::ArrowDownUp)
                    .xsmall()
                    .text_color(c.muted_foreground),
            )
            .child(sort_label)
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(page) = &mut this.page {
                    page.ach_focus = AchFocus::Grid;
                    page.cycle_ach_sort();
                }
                this.focus.focus(window, cx);
                cx.notify();
            }));

        let filters = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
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
                    )),
            )
            .child(sort_pill);

        let list_el: AnyElement = if rows_empty {
            let empty_key = if self.page.as_ref().is_some_and(|p| p.ach_rarity.is_some()) {
                "bigpicture.ach.empty_filtered"
            } else {
                "bigpicture.page.achievements_start"
            };
            card_box(c)
                .p_5()
                .items_center()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t(empty_key))
                .into_any_element()
        } else {
            v_virtual_list(
                cx.entity(),
                "bp-ach-full-list",
                sizes,
                move |this, range, window, cx| this.render_ach_virtual_rows(range, c, window, cx),
            )
            .track_scroll(&ach_scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .pr_1()
            .into_any_element()
        };

        v_flex()
            .w_full()
            .h_full()
            .min_h_0()
            .gap_2()
            .child(summary_card)
            .child(filters)
            .child(list_el)
            .into_any_element()
    }

    fn render_ach_virtual_rows(
        &mut self,
        range: Range<usize>,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(page) = self.page.as_ref() else {
            return Vec::new();
        };
        let Some(list) = page.extras.achievement_list.clone() else {
            return Vec::new();
        };
        let rows = page.ach_cache.rows.clone();
        let sets = page.ach_cache.sets.clone();
        let in_pane = page.ach_focus == AchFocus::Grid && self.overlay.is_none();
        let active_ix = page.ach_ix.min(page.ach_cache.item_len().saturating_sub(1));
        let icon_px = physical_width(rems(ACH_ICON_REM), window);

        range
            .filter_map(|row_ix| match *rows.get(row_ix)? {
                AchRow::Set(set_ix) => {
                    Some(Self::render_set_heading_row(row_ix, sets.get(set_ix)?, c))
                }
                AchRow::Item { item_ix, ach_ix } => {
                    let ach = list.get(ach_ix)?;
                    let focused = in_pane && item_ix == active_ix;
                    let revealed = self
                        .page
                        .as_ref()
                        .is_some_and(|p| p.ach_revealed.contains(&ach.id));
                    Some(self.render_full_achievement_row(
                        row_ix, item_ix, ach, focused, revealed, icon_px, c, cx,
                    ))
                }
            })
            .collect()
    }

    fn render_set_heading_row(row_ix: usize, set: &SetProgress, c: Colors) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let name: SharedString = match &set.group {
            Some(g) if !g.name.trim().is_empty() => SharedString::from(g.name.clone()),
            _ => t("bigpicture.ach.set_other"),
        };
        let is_dlc = set.group.as_ref().is_some_and(|g| g.dlc_app_id.is_some());
        let badge = if set.unearnable() {
            Some((t("bigpicture.ach.set_not_owned"), c.muted_foreground))
        } else if is_dlc {
            Some((t("bigpicture.ach.set_dlc"), c.info))
        } else {
            None
        };
        let fraction = if set.total == 0 {
            0.0
        } else {
            (set.unlocked as f32 / set.total as f32).clamp(0.0, 1.0)
        };
        let bar_color = if set.complete() {
            c.green
        } else if set.unearnable() {
            c.muted_foreground
        } else {
            c.primary
        };

        div()
            .id(("bp-ach-set-row", row_ix))
            .w_full()
            .h(rems(ACH_SET_REMS))
            .pb_1p5()
            .child(
                h_flex()
                    .w_full()
                    .h_full()
                    .px_3p5()
                    .gap_3()
                    .items_center()
                    .rounded(rems(0.65))
                    .bg(c.foreground.opacity(if is_dark { 0.07 } else { 0.05 }))
                    .border_1()
                    .border_color(c.foreground.opacity(0.08))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(trunc(name).text_xs().font_bold().text_color(c.foreground))
                            .when_some(badge, |d, (label, accent)| {
                                d.child(small_pill(label, accent, is_dark))
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(rems(4.5))
                                    .h(rems(0.32))
                                    .rounded_full()
                                    .bg(c.foreground.opacity(0.14))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(fraction))
                                            .rounded_full()
                                            .bg(bar_color),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.muted_foreground)
                                    .child(format!("{}/{}", set.unlocked, set.total)),
                            ),
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_full_achievement_row(
        &self,
        row_ix: usize,
        item_ix: usize,
        ach: &Achievement,
        focused: bool,
        revealed: bool,
        icon_px: u32,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unlocked = ach.is_unlocked();
        let hardcore = ach.hardcore_unlocked_at.is_some();
        let unearnable = ach.is_unearnable();
        let hidden_covered = !unlocked && !ach.visible && !revealed;
        let is_dark = c.background.l < 0.5;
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
        let progress = ach
            .progress
            .filter(|p| p.is_finite() && !unlocked && !hidden_covered && !unearnable)
            .map(|p| p.clamp(0.0, 1.0));
        let points_label: Option<SharedString> = (ach.points > 0).then(|| {
            t_args(
                if ach.points == 1 {
                    "bigpicture.overlay.notice.points_one"
                } else {
                    "bigpicture.overlay.notice.points_other"
                },
                &[("points", &ach.points.to_string())],
            )
        });
        let kind_pill = (!hidden_covered)
            .then_some(ach.kind)
            .flatten()
            .map(|k| kind_badge(k, c));
        let status_text: SharedString = if unlocked {
            ach.unlock_time()
                .and_then(text::last_played)
                .unwrap_or_else(|| t("bigpicture.ach.unlocked"))
        } else if unearnable {
            t("bigpicture.ach.needs_dlc")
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
            .border_color(if hardcore {
                c.primary.opacity(0.80)
            } else if unlocked {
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
        div()
            .w_full()
            .h(rems(ACH_ROW_REMS))
            .pb_1p5()
            .child(
                h_flex()
                    .id(("bp-ach-full-row", row_ix))
                    .role(Role::MenuItem)
                    .aria_selected(focused)
                    .w_full()
                    .h_full()
                    .min_w_0()
                    .px_3p5()
                    .py_2()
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
                                h_flex()
                                    .min_w_0()
                                    .gap_1p5()
                                    .items_center()
                                    .child(trunc(title).text_sm().font_bold().text_color(
                                        if unlocked || focused {
                                            c.foreground
                                        } else {
                                            c.foreground.opacity(0.82)
                                        },
                                    ))
                                    .when(hardcore, |d| {
                                        d.child(small_pill(
                                            t("bigpicture.ach.hardcore"),
                                            c.primary,
                                            is_dark,
                                        ))
                                    })
                                    .when_some(kind_pill, |d, (label, accent)| {
                                        d.child(small_pill(label, accent, is_dark))
                                    }),
                            )
                            .when_some(desc, |d, text| {
                                d.child(trunc(text).text_xs().text_color(c.muted_foreground))
                            })
                            .when_some(progress, |d, p| {
                                d.child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .pt_0p5()
                                        .child(
                                            div()
                                                .w(rems(8.0))
                                                .h(rems(0.32))
                                                .rounded_full()
                                                .bg(c.foreground.opacity(0.14))
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(p))
                                                        .rounded_full()
                                                        .bg(c.primary),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(rems(0.68))
                                                .font_semibold()
                                                .text_color(c.muted_foreground)
                                                .child(format!("{}%", (p * 100.0).round() as u32)),
                                        ),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_shrink_0()
                            .items_end()
                            .gap_0p5()
                            .when_some(points_label, |d, pts| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .font_bold()
                                        .text_color(c.foreground.opacity(0.90))
                                        .child(pts),
                                )
                            })
                            .when(ach.rarity > 0.0, |d| {
                                d.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(tier_color)
                                        .child(
                                            Icon::new(IconName::Trophy)
                                                .xsmall()
                                                .text_color(tier_color),
                                        )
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
                            page.ach_focus = AchFocus::Grid;
                            page.ach_ix = item_ix;
                            if hidden_covered {
                                page.ach_revealed.insert(ach_id_click.clone());
                            }
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

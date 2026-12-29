//! Full 10-foot Achievements tab for the Big Picture Game Page: rarity tier
//! breakdown (`Ultra rare / Rare / Uncommon / Common`), points and hardcore
//! summary, `All / Unlocked / Locked` filter bar, spoiler-safe hidden
//! achievement reveal, and a virtualized (`v_virtual_list`) controller-driven
//! list with `AchievementGroup` set headings, `AchievementKind` badges,
//! points, hardcore badges, and progress bars.

mod rail;
mod summary;

pub(crate) use cache::{AchCache, RarityTier};
use irori_ui_bigpicture::ach_cache as cache;

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::achievement_sets::SetProgress;
use irori_core::{Achievement, AchievementKind};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::preview::{AchIconStyle, ach_icon_box, card_box, trunc};
use crate::text;
use crate::view::chrome::{active_kind, glyph};
use crate::view::row_helpers::{bp_h_box, bp_muted, bp_muted_xs, bp_subtext, bp_trunc};
use crate::view::tab_rail::{
    bp_bordered_pill, bp_filter_pill, bp_header_pill_btn, bp_progress_bar,
};
use crate::view::{AchFocus, AchievementFilter, BigPictureView, Colors, HeroZone};
use cache::{ACH_ROW_REMS, ACH_SET_REMS, AchRow};
use irori_ui::gamepad::GamepadInput;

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
    bp_bordered_pill(
        label,
        accent,
        if is_dark { 0.18 } else { 0.12 },
        if is_dark { 0.42 } else { 0.30 },
    )
    .px_1p5()
    .text_size(rems(0.65))
    .into_any_element()
}

struct AchRowMeta {
    row_ix: usize,
    item_ix: usize,
    focused: bool,
    revealed: bool,
    icon_px: u32,
}

fn rarity_summary(
    counts: [(RarityTier, usize, usize); 4],
    partial: bool,
    c: Colors,
) -> impl IntoElement {
    let is_dark = c.background.l < 0.5;

    h_flex()
        .flex_shrink_0()
        .gap_1p5()
        .items_center()
        .children(counts.into_iter().map(|(tier, u, tot)| {
            let col_accent = tier.color(c);
            bp_h_box(
                999.0,
                c.foreground.opacity(if is_dark { 0.05 } else { 0.04 }),
                col_accent.opacity(if is_dark { 0.24 } else { 0.18 }),
            )
            .w_auto()
            .gap_1()
            .px_2()
            .py_0p5()
            .child(Icon::new(IconName::Trophy).xsmall().text_color(col_accent))
            .child(
                div()
                    .text_xs()
                    .font_bold()
                    .text_color(c.foreground)
                    .child(if partial {
                        u.to_string()
                    } else {
                        format!("{u}/{tot}")
                    }),
            )
            .child(bp_muted_xs(tier.label(), c).text_size(rems(0.66)))
        }))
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
            partial,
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
                page.extras
                    .achievement_list
                    .as_ref()
                    .is_some_and(|list| Achievement::partial_list(list)),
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
        let fraction = (unlocked_count as f32 / total.max(1) as f32).clamp(0.0, 1.0);
        let pct: SharedString = if partial {
            unlocked_count.to_string()
        } else {
            format!("{}%", (fraction * 100.0).round() as u32)
        }
        .into();
        let is_dark = c.background.l < 0.5;

        let tiers_row = rarity_summary(counts, partial, c);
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
                                    .child(if partial {
                                        t("bigpicture.ach.unlocked")
                                    } else {
                                        t_args(
                                            "bigpicture.overlay.achievements_progress",
                                            &[
                                                ("unlocked", &unlocked_count.to_string()),
                                                ("total", &total.to_string()),
                                            ],
                                        )
                                    }),
                            )
                            .when(points_total > 0, |r| {
                                r.child(
                                    bp_muted_xs(
                                        t_args(
                                            "bigpicture.ach.summary_points",
                                            &[
                                                ("unlocked", &points_unlocked.to_string()),
                                                ("total", &points_total.to_string()),
                                            ],
                                        ),
                                        c,
                                    )
                                    .flex_shrink_0()
                                    .font_semibold(),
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
            .when(!partial, |d| {
                d.child(bp_progress_bar(fraction, 0.35, c.primary, c))
            });

        let filters = self.render_ach_filter_bar(
            (total, unlocked_count, locked_count),
            active_filter,
            active_sort,
            c,
            cx,
        );

        let list_el: AnyElement = if rows_empty {
            let empty_key = if self.page.as_ref().is_some_and(|p| p.ach_rarity.is_some()) {
                "bigpicture.ach.empty_filtered"
            } else {
                "bigpicture.page.achievements_start"
            };
            card_box(c)
                .p_5()
                .items_center()
                .child(bp_muted(t(empty_key), c))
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

    fn render_ach_filter_bar(
        &self,
        (total, unlocked_count, locked_count): (usize, usize, usize),
        active_filter: AchievementFilter,
        active_sort: crate::view::AchievementSort,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let make_filter = |target: AchievementFilter, id: &'static str, key: &str, count: usize| {
            bp_filter_pill(
                id,
                t_args(key, &[("count", &count.to_string())]),
                active_filter == target,
                c,
                Box::new(cx.listener(move |this, _, window, cx| {
                    if let Some(page) = &mut this.page {
                        page.ach_focus = AchFocus::Grid;
                        page.set_ach_filter(target);
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                })),
            )
        };

        let sort_pill = bp_header_pill_btn(
            "bp-ach-sort-cycle",
            Some(IconName::ArrowDownUp),
            Some(t_args(
                "bigpicture.ach.sort_by",
                &[("order", active_sort.label().as_str())],
            )),
            None,
            c,
            Box::new(cx.listener(|this, _, window, cx| {
                if let Some(page) = &mut this.page {
                    page.ach_focus = AchFocus::Grid;
                    page.cycle_ach_sort();
                }
                this.focus.focus(window, cx);
                cx.notify();
            })),
        );

        let kind = active_kind(cx);
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(glyph(GamepadInput::PrevTrigger, kind, c, cx))
                    .children(
                        [
                            (
                                AchievementFilter::All,
                                "bp-ach-filter-all",
                                "bigpicture.ach.filter_all",
                                total,
                            ),
                            (
                                AchievementFilter::Unlocked,
                                "bp-ach-filter-unlocked",
                                "bigpicture.ach.filter_unlocked",
                                unlocked_count,
                            ),
                            (
                                AchievementFilter::Locked,
                                "bp-ach-filter-locked",
                                "bigpicture.ach.filter_locked",
                                locked_count,
                            ),
                        ]
                        .into_iter()
                        .map(|(f, id, key, count)| make_filter(f, id, key, count)),
                    )
                    .child(glyph(GamepadInput::NextTrigger, kind, c, cx)),
            )
            .child(sort_pill)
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
        let in_pane = page.zone == HeroZone::TabContent
            && page.ach_focus == AchFocus::Grid
            && self.overlay.is_none();
        let active_ix = page.ach_ix.min(page.ach_cache.item_len().saturating_sub(1));
        let icon_px = physical_width(rems(ACH_ICON_REM), window);

        range
            .filter_map(|row_ix| match *rows.get(row_ix)? {
                AchRow::Set(set_ix) => {
                    Some(Self::render_set_heading_row(row_ix, sets.get(set_ix)?, c))
                }
                AchRow::Item { item_ix, ach_ix } => {
                    let ach = list.get(ach_ix)?;
                    let meta = AchRowMeta {
                        row_ix,
                        item_ix,
                        focused: in_pane && item_ix == active_ix,
                        revealed: self
                            .page
                            .as_ref()
                            .is_some_and(|p| p.ach_revealed.contains(&ach.id)),
                        icon_px,
                    };
                    Some(self.render_full_achievement_row(ach, meta, c, cx))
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
        let badge = if set.unearnable() {
            Some((t("bigpicture.ach.set_not_owned"), c.muted_foreground))
        } else if set.group.as_ref().is_some_and(|g| g.dlc_app_id.is_some()) {
            Some((t("bigpicture.ach.set_dlc"), c.info))
        } else {
            None
        };
        let fraction = (set.unlocked as f32 / set.total.max(1) as f32).clamp(0.0, 1.0);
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
                bp_h_box(
                    0.65,
                    c.foreground.opacity(if is_dark { 0.07 } else { 0.05 }),
                    c.foreground.opacity(0.08),
                )
                .h_full()
                .px_3p5()
                .gap_3()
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
                        .child(bp_progress_bar(fraction, 0.32, bar_color, c).w(rems(4.5)))
                        .child(
                            bp_muted_xs(format!("{}/{}", set.unlocked, set.total).into(), c)
                                .font_semibold(),
                        ),
                ),
            )
            .into_any_element()
    }

    fn render_full_achievement_row(
        &self,
        ach: &Achievement,
        meta: AchRowMeta,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unlocked = ach.is_unlocked();
        let hardcore = ach.hardcore_unlocked_at.is_some();
        let unearnable = ach.is_unearnable();
        let hidden_covered = !unlocked && !ach.visible && !meta.revealed;
        let is_dark = c.background.l < 0.5;
        let icon_url = if unlocked || ach.image_locked.is_empty() {
            ach.image_unlocked.as_str()
        } else {
            ach.image_locked.as_str()
        };
        let image = (!icon_url.is_empty() && !hidden_covered)
            .then(|| art_img(icon_url, meta.icon_px, true, cx))
            .flatten();

        let tier = RarityTier::classify(ach.rarity);
        let tier_color = tier.color(c);
        let title: SharedString = if hidden_covered {
            t("bigpicture.ach.hidden_title")
        } else {
            ach.name.clone().into()
        };
        let desc: Option<SharedString> = if hidden_covered {
            Some(t("bigpicture.ach.hidden_hint"))
        } else {
            (!ach.description.trim().is_empty()).then(|| ach.description.clone().into())
        };
        let progress = ach
            .progress
            .filter(|p| p.is_finite() && !unlocked && !hidden_covered && !unearnable)
            .map(|p| p.clamp(0.0, 1.0));
        let points_label = (ach.points > 0).then(|| {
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

        let (fallback, fallback_color, icon_bg) = if unlocked {
            (IconName::Trophy, c.primary, c.primary.opacity(0.16))
        } else {
            (
                IconName::Lock,
                c.muted_foreground,
                c.foreground.opacity(0.08),
            )
        };
        let icon_box = ach_icon_box(
            image,
            &self.image_cache,
            AchIconStyle {
                size_rem: ACH_ICON_REM,
                fallback,
                fallback_color,
                bg: icon_bg,
                border: Some(if hardcore {
                    c.primary.opacity(0.80)
                } else if unlocked {
                    c.primary.opacity(0.42)
                } else {
                    c.foreground.opacity(0.12)
                }),
                dim_image: !unlocked,
            },
        )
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

        let (ach_id_click, item_ix, focused) = (ach.id.clone(), meta.item_ix, meta.focused);
        let (row_bg, row_bd) = if focused {
            (
                c.primary.opacity(if is_dark { 0.22 } else { 0.14 }),
                c.primary.opacity(0.85),
            )
        } else {
            (
                c.background.opacity(if is_dark { 0.42 } else { 0.65 }),
                c.foreground.opacity(0.08),
            )
        };
        div()
            .w_full()
            .h(rems(ACH_ROW_REMS))
            .pb_1p5()
            .child(
                bp_h_box(0.75, row_bg, row_bd)
                    .id(("bp-ach-full-row", meta.row_ix))
                    .role(Role::MenuItem)
                    .aria_selected(focused)
                    .h_full()
                    .min_w_0()
                    .px_3p5()
                    .py_2()
                    .gap_3()
                    .cursor_pointer()
                    .when(!focused, |d| d.hover(|s| s.bg(c.foreground.opacity(0.08))))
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
                                    .child(
                                        bp_trunc(
                                            title,
                                            if unlocked || focused {
                                                c.foreground
                                            } else {
                                                c.foreground.opacity(0.82)
                                            },
                                        )
                                        .text_sm()
                                        .font_bold(),
                                    )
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
                                d.child(bp_subtext(text, c.muted_foreground))
                            })
                            .when_some(progress, |d, p| {
                                d.child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .pt_0p5()
                                        .child(bp_progress_bar(p, 0.32, c.primary, c).w(rems(8.0)))
                                        .child(
                                            bp_muted_xs(
                                                format!("{}%", (p * 100.0).round() as u32).into(),
                                                c,
                                            )
                                            .text_size(rems(0.68))
                                            .font_semibold(),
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
                                bp_muted_xs(status_text, c)
                                    .when(unlocked, |d| d.text_color(c.foreground.opacity(0.75))),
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

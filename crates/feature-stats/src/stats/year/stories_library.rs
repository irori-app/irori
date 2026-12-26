//! Library-backed stories (Genres + player profile, Yearly goal verdict,
//! Achievements of the year, Screenshots/clips) and the final Summary + share
//! card story.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_ui::UiColors;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, CapsuleTab, CapsuleTabs, RowClickFn, art_img, physical_width,
};
use irori_ui::i18n::{t, t_args};

use super::analytics::PlayerProfile;
use super::card::CardLayout;
use super::motion::{RingAnim, count_up, grow_ring, stagger};
use super::primitives::{
    StoryCtx, bar_row, cover_strip, glass_card, glass_pill, hours, lede, summary_poster, tile,
    tinted_pill,
};
use super::view::YearReviewView;
use crate::stats::album_view::{dark_scrim_pill, shot_picture};
use crate::stats::backlog::Verdict;
use crate::stats::hero::{col_grow, flex_center, row_mid, sm, stop_left, trunc, wrap_row, xs};
use crate::stats::text;

pub(super) fn profile_title(profile: PlayerProfile) -> SharedString {
    t(match profile {
        PlayerProfile::Roleplayer => "library.year.genres.profile.roleplayer",
        PlayerProfile::Strategist => "library.year.genres.profile.strategist",
        PlayerProfile::ActionHero => "library.year.genres.profile.action_hero",
        PlayerProfile::Explorer => "library.year.genres.profile.explorer",
        PlayerProfile::Architect => "library.year.genres.profile.architect",
        PlayerProfile::Challenger => "library.year.genres.profile.challenger",
        PlayerProfile::Competitor => "library.year.genres.profile.competitor",
        PlayerProfile::AllRounder => "library.year.genres.profile.all_rounder",
    })
}

fn profile_icon(profile: PlayerProfile) -> IconName {
    match profile {
        PlayerProfile::Roleplayer => IconName::ScrollText,
        PlayerProfile::Strategist => IconName::Brain,
        PlayerProfile::ActionHero => IconName::Swords,
        PlayerProfile::Explorer => IconName::Compass,
        PlayerProfile::Architect => IconName::Hammer,
        PlayerProfile::Challenger => IconName::Skull,
        PlayerProfile::Competitor => IconName::Trophy,
        PlayerProfile::AllRounder => IconName::Sparkles,
    }
}

impl YearReviewView {
    pub(super) fn story_genres(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let top = c.r.extras.genres.first().map_or(1, |g| g.seconds).max(1);
        let profile = c.r.extras.profile.unwrap_or(PlayerProfile::AllRounder);
        let headline = Some((profile_title(profile), 3.75));
        let subtitle = c.r.extras.genres.first().map(|g| {
            t_args(
                "library.year.genres.top_detail",
                &[("genre", &g.name), ("hours", &hours(g.seconds))],
            )
        });
        let rows = c.r.extras.genres.iter().enumerate().map(|(ix, g)| {
            let meta: SharedString = format!(
                "{} · {}",
                hours(g.seconds),
                text::count(
                    "library.year.genres.games_one",
                    "library.year.genres.games_other",
                    u64::from(g.games),
                )
            )
            .into();
            bar_row(
                SharedString::from(format!("yr-genre-{}-{ix}", c.slide_key)),
                g.name.clone().into(),
                meta,
                g.seconds as f32 / top as f32,
                110 + ix as u64 * 65,
                (c.primary, c.ink),
                cx,
            )
        });
        c.col("library.year.genres.eyebrow", headline, cx)
            .child(stagger(
                c.slide_key,
                2,
                row_mid(0.5)
                    .child(
                        tinted_pill(
                            Some(profile_icon(profile)),
                            t("library.year.genres.profile_label"),
                            c.primary,
                        )
                        .px_2p5()
                        .py_0p5()
                        .text_xs()
                        .font_bold(),
                    )
                    .children(subtitle.map(|s| sm(s, c.ink.muted))),
                cx,
            ))
            .child(stagger(
                c.slide_key,
                3,
                glass_card(c.ink)
                    .w_full()
                    .max_w(rems(46.))
                    .p(rems(if c.compact { 0.9 } else { 1.25 }))
                    .gap_3p5()
                    .children(rows),
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn story_goal(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let Some(goal) = &c.r.extras.goal else {
            return div().into_any_element();
        };
        let ui = UiColors::of(cx);
        let pct_raw = (goal.beaten as f32 / goal.goal.max(1) as f32) * 100.;
        let (verdict_icon, verdict_key, raw_color) = match goal.verdict {
            Some(Verdict::Reached) => (IconName::Trophy, "library.stats.goal.reached", ui.success),
            Some(Verdict::Ahead) => (IconName::TrendingUp, "library.stats.goal.ahead", ui.success),
            Some(Verdict::OnPace) => (
                IconName::CircleCheck,
                "library.stats.goal.on_pace",
                ui.success,
            ),
            Some(Verdict::SlightlyBehind) => (
                IconName::TrendingDown,
                "library.stats.goal.slightly_behind",
                ui.warning,
            ),
            Some(Verdict::Behind) => (
                IconName::TrendingDown,
                "library.stats.goal.behind",
                ui.danger,
            ),
            Some(Verdict::Missed) => (IconName::CircleX, "library.stats.goal.missed", ui.danger),
            None => (IconName::Target, "library.year.goal.eyebrow", c.primary),
        };
        let ring_color = irori_ui::style::legible(
            raw_color,
            &c.ink.surfaces,
            irori_ui::style::TEXT_CONTRAST,
            cx,
        );
        let ring_size = if c.compact { 8.5 } else { 11.0 };
        let ring = grow_ring(
            RingAnim {
                id: "year-goal-ring",
                anim_key: SharedString::from(format!("yr-goal-ring-{}", c.slide_key)),
                size_rem: ring_size,
                color: ring_color,
                percent: pct_raw.min(100.),
                a11y: t_args(
                    "library.stats.goal.progress",
                    &[
                        ("beaten", &goal.beaten.to_string()),
                        ("goal", &goal.goal.to_string()),
                    ],
                ),
            },
            v_flex()
                .items_center()
                .child(
                    h_flex()
                        .items_baseline()
                        .child(
                            div()
                                .text_size(rems(if c.compact { 1.75 } else { 2.25 }))
                                .font_extrabold()
                                .child(goal.beaten.to_string()),
                        )
                        .child(sm(format!("/{}", goal.goal), c.ink.panel_muted)),
                )
                .child(xs(
                    format!("{}%", pct_raw.round() as u32),
                    c.ink.panel_muted,
                ))
                .into_any_element(),
            cx,
        );
        let headline = t_args(
            "library.year.goal.headline",
            &[
                ("beaten", &goal.beaten.to_string()),
                ("goal", &goal.goal.to_string()),
            ],
        );
        let covers = cover_strip(
            goal.games.iter(),
            if c.compact { 3.5 } else { 4.25 },
            6,
            c.snapshot,
        );
        row_mid(if c.compact { 1.5 } else { 2.5 })
            .w_full()
            .flex_wrap()
            .child(
                c.col("library.year.goal.eyebrow", Some((headline, 3.5)), cx)
                    .flex_1()
                    .min_w(rems(16.))
                    .child(stagger(
                        c.slide_key,
                        2,
                        h_flex().child(
                            tinted_pill(Some(verdict_icon), t(verdict_key), ring_color)
                                .px_3()
                                .py_1()
                                .text_sm()
                                .font_bold(),
                        ),
                        cx,
                    ))
                    .when(!covers.is_empty(), |col| {
                        col.child(stagger(
                            c.slide_key,
                            3,
                            h_flex().pt_2().gap_2().flex_wrap().children(covers),
                            cx,
                        ))
                    }),
            )
            .child(stagger(
                c.slide_key,
                4,
                glass_card(c.ink).p_6().items_center().child(ring),
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn story_achievements(
        &self,
        c: StoryCtx<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ach) = &c.r.extras.achievements else {
            return div().into_any_element();
        };
        let count_el = count_up(
            SharedString::from(format!("yr-ach-count-{}", c.slide_key)),
            ach.unlocked as u64,
            80,
            c.sz(6.5),
            |n| irori_ui::i18n::format_int(n).into(),
            cx,
        );
        let mut tiles = vec![tile(
            ach.games.to_string(),
            text::count_word(
                "library.year.word.games_one",
                "library.year.word.games_other",
                ach.games as u64,
            ),
            c.ink,
            c.compact,
        )];
        if ach.points > 0 {
            tiles.push(tile(
                irori_ui::i18n::format_int(ach.points),
                t("library.year.achievements.points"),
                c.ink,
                c.compact,
            ));
        }
        if ach.perfect_games > 0 {
            tiles.push(tile(
                ach.perfect_games.to_string(),
                text::count_word(
                    "library.year.achievements.perfect_one",
                    "library.year.achievements.perfect_other",
                    ach.perfect_games as u64,
                ),
                c.ink,
                c.compact,
            ));
        }

        let icon_px = physical_width(rems(3.), window);
        let rarest = ach.rarest.as_ref().map(|r| {
            let art = (!r.icon.is_empty())
                .then(|| art_img(&r.icon, icon_px, false, cx))
                .flatten();
            let icon_box = flex_center()
                .size(rems(3.25))
                .flex_shrink_0()
                .rounded_lg()
                .overflow_hidden()
                .bg(c.primary.opacity(0.16))
                .border_1()
                .border_color(c.primary.opacity(0.32))
                .child(match art {
                    Some(img) => img
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => Icon::new(IconName::Trophy)
                        .large()
                        .text_color(c.primary)
                        .into_any_element(),
                });
            glass_card(c.ink).w_full().max_w(rems(42.)).p_4().child(
                row_mid(0.875).w_full().child(icon_box).child(
                    col_grow(0.2)
                        .child(xs(t("library.year.achievements.rarest"), c.primary).font_bold())
                        .child(trunc(r.name.clone()).text_base().font_bold())
                        .child(sm(
                            format!("{} · {:.1}%", c.title(&r.game), r.rarity),
                            c.ink.panel_muted,
                        )),
                ),
            )
        });

        c.col("library.year.achievements.eyebrow", None, cx)
            .child(count_el)
            .child(stagger(
                c.slide_key,
                2,
                lede(
                    text::count_word(
                        "library.year.achievements.unlocked_one",
                        "library.year.achievements.unlocked_other",
                        ach.unlocked as u64,
                    ),
                    c.ink,
                ),
                cx,
            ))
            .child(stagger(
                c.slide_key,
                3,
                h_flex().gap_3().flex_wrap().items_stretch().children(tiles),
                cx,
            ))
            .children(rarest.map(|r| stagger(c.slide_key, 4, r, cx)))
            .into_any_element()
    }

    pub(super) fn story_captures(
        &self,
        c: StoryCtx<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(cap) = &c.r.extras.captures else {
            return div().into_any_element();
        };
        let two_by_two = cap.highlights.len() == 4;
        let thumb_w = match (two_by_two, c.compact) {
            (true, true) => 15.0,
            (true, false) => 19.5,
            (false, true) => 12.5,
            (false, false) => 16.5,
        };
        let grid_max_w = if two_by_two {
            thumb_w * 2. + 1.2
        } else {
            thumb_w * 3. + 2.4
        };
        let thumb_px = physical_width(rems(thumb_w), window);
        let captures_label = text::count(
            "library.year.captures.count_one",
            "library.year.captures.count_other",
            cap.total as u64,
        );
        let subtitle = if cap.clips > 0 {
            let clips_label = text::count(
                "library.year.captures.clips_one",
                "library.year.captures.clips_other",
                cap.clips as u64,
            );
            t_args(
                "library.year.captures.with_clips",
                &[("captures", &captures_label), ("clips", &clips_label)],
            )
        } else {
            captures_label
        };
        let top_pill = cap.top_game.as_ref().map(|(id, n)| {
            glass_pill(c.ink)
                .text_sm()
                .child(Icon::new(IconName::Camera).xsmall().text_color(c.primary))
                .child(t_args(
                    "library.year.captures.most_captured",
                    &[("title", &c.title(id)), ("count", &n.to_string())],
                ))
        });

        let tiles: Vec<AnyElement> = cap
            .highlights
            .iter()
            .enumerate()
            .map(|(ix, shot)| {
                let pic = shot_picture(shot, c.snapshot, thumb_px, ObjectFit::Cover, true, cx);
                let card = div()
                    .relative()
                    .w(rems(thumb_w))
                    .h(rems(thumb_w * 9. / 16.))
                    .rounded_xl()
                    .overflow_hidden()
                    .border_1()
                    .border_color(c.ink.text.opacity(0.16))
                    .bg(c.ink.panel)
                    .child(pic)
                    .when(shot.video, |d| {
                        d.child(
                            dark_scrim_pill(0.7, 0.2)
                                .absolute()
                                .top_2()
                                .right_2()
                                .px_2()
                                .py_0p5()
                                .text_xs()
                                .child(Icon::new(IconName::Video).xsmall()),
                        )
                    })
                    .child(
                        dark_scrim_pill(0.66, 0.16)
                            .absolute()
                            .bottom_2()
                            .left_2()
                            .max_w(rems(thumb_w - 1.))
                            .px_2()
                            .py_0p5()
                            .text_xs()
                            .child(trunc(c.title(&shot.id))),
                    );
                stagger(c.slide_key, 3 + ix, card, cx)
            })
            .collect();

        c.col("library.year.captures.eyebrow", Some((subtitle, 3.25)), cx)
            .children(top_pill.map(|p| stagger(c.slide_key, 2, h_flex().child(p), cx)))
            .child(
                h_flex()
                    .w_full()
                    .max_w(rems(grid_max_w))
                    .pt_2()
                    .gap_3()
                    .flex_wrap()
                    .children(tiles),
            )
            .into_any_element()
    }

    pub(super) fn story_summary(&self, c: StoryCtx<'_>, cx: &mut Context<Self>) -> AnyElement {
        let med_btn = |id: &'static str, variant, icon, key, busy, on_click: RowClickFn| {
            let mut btn = CapsuleBtn::new(id.into(), variant);
            btn.icon = Some(icon);
            btn.label = Some(t(key));
            btn.size = gpui_kit::component::Size::Medium;
            btn.debug_id = Some(id.into());
            btn.loading = busy;
            btn.disabled = busy;
            btn.on_click = Some(on_click);
            btn
        };
        let save_btn = med_btn(
            "year-save-card",
            CapsuleBtnVariant::Primary,
            IconName::ImageDown,
            "library.year.card.save",
            self.saving,
            Box::new(cx.listener(|this, _, window, cx| this.save_card(window, cx))),
        );
        let copy_btn = med_btn(
            "year-copy-card",
            CapsuleBtnVariant::Outline,
            IconName::Copy,
            "library.year.card.copy",
            self.copying,
            Box::new(cx.listener(|this, _, window, cx| this.copy_card(window, cx))),
        );
        let again_btn = med_btn(
            "year-again",
            CapsuleBtnVariant::Outline,
            IconName::RotateCcw,
            "library.year.summary.again",
            false,
            Box::new(cx.listener(|this, _, _, cx| this.go_to(0, cx))),
        );
        let selected_layout = match self.card_layout {
            CardLayout::Portrait4x5 => 0,
            CardLayout::Story9x16 => 1,
        };
        let layout_tabs = CapsuleTabs::new("year-card-layout")
            .selected_index(selected_layout)
            .translucent()
            .children([
                CapsuleTab::new(t("library.year.card.layout_4x5")),
                CapsuleTab::new(t("library.year.card.layout_9x16")),
            ])
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                let next = if *ix == 1 {
                    CardLayout::Story9x16
                } else {
                    CardLayout::Portrait4x5
                };
                this.set_card_layout(next, cx);
            }));

        let title = t_args(
            "library.year.summary.title",
            &[("year", &c.r.year.to_string())],
        );
        let profile_label = c.r.extras.profile.map(profile_title);
        wrap_row(if c.compact { 1.5 } else { 2.5 })
            .w_full()
            .child(
                c.col("library.year.summary.eyebrow", Some((title, 4.)), cx)
                    .flex_1()
                    .min_w(rems(17.))
                    .child(stagger(
                        c.slide_key,
                        2,
                        lede(t("library.year.summary.description"), c.ink),
                        cx,
                    ))
                    .child(stop_left(
                        h_flex()
                            .id("year-summary-layout")
                            .occlude()
                            .pt_1()
                            .child(layout_tabs),
                    ))
                    .child(stop_left(
                        wrap_row(0.625)
                            .id("year-summary-actions")
                            .occlude()
                            .pt_1()
                            .child(save_btn)
                            .child(copy_btn)
                            .child(again_btn),
                    )),
            )
            .child(stagger(
                c.slide_key,
                3,
                div().child(summary_poster(
                    c.r,
                    c.snapshot,
                    self.card_layout,
                    profile_label,
                    c.primary,
                    c.ink,
                    c.compact,
                )),
                cx,
            ))
            .into_any_element()
    }
}

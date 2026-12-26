//! Stories of the Year in review, laid out over the backdrop in [`BackdropInk`].

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, relative, rems,
};
use irori_core::GameId;
use irori_services::LibrarySnapshot;
use irori_ui::UiColors;
use irori_ui::components::{BackdropInk, CapsuleBtn, CapsuleBtnVariant, RowClickFn};
use irori_ui::i18n::{t, t_args};

use super::hero::{col_grow, flex_center, game_title, pct_delta, row_mid, sm, trunc, wrap_row};
use super::text;
use super::year::{Daypart, Story, YearReview};
use super::year_primitives::{
    accent, bar_row, columns, cover, cover_strip, delta_pill, display, eyebrow, glass_card,
    glass_pill, lede, percent, rank_badge, record, story_col, summary_poster, tile, year_facts,
};
use super::year_view::YearReviewView;

const COVER_ROW: usize = 6;
const TOP_GAMES: usize = 5;

const WEEKDAYS: [&str; 7] = [
    "library.year.weekday.monday",
    "library.year.weekday.tuesday",
    "library.year.weekday.wednesday",
    "library.year.weekday.thursday",
    "library.year.weekday.friday",
    "library.year.weekday.saturday",
    "library.year.weekday.sunday",
];

#[derive(Clone, Copy)]
struct StoryCtx<'a> {
    r: &'a YearReview,
    snapshot: &'a LibrarySnapshot,
    primary: Hsla,
    ink: BackdropInk,
}

impl<'a> StoryCtx<'a> {
    fn col(&self, eyebrow_key: &str, headline: Option<(SharedString, f32)>) -> Div {
        story_col(t(eyebrow_key), headline, self.primary, self.ink)
    }

    fn titled(&self, eyebrow_key: &str, title_key: &str) -> Div {
        self.col(eyebrow_key, Some((t(title_key), 3.5)))
    }

    fn title(&self, id: &GameId) -> SharedString {
        game_title(id, self.snapshot)
    }

    fn cover(&self, id: &GameId, width: f32) -> Option<AnyElement> {
        cover(self.snapshot.get(id), width)
    }
}

fn hours(seconds: u64) -> SharedString {
    text::hours(seconds / 60)
}

impl YearReviewView {
    pub(super) fn render_story(
        &mut self,
        story: Story,
        review: &YearReview,
        snapshot: &LibrarySnapshot,
        ink: BackdropInk,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = StoryCtx {
            r: review,
            snapshot,
            primary: accent(ink, cx),
            ink,
        };
        let content = match story {
            Story::Intro => self.story_intro(c),
            Story::Numbers => self.story_numbers(c, cx),
            Story::TopGame => self.story_top_game(c),
            Story::TopGames => self.story_top_games(c),
            Story::Months => self.story_months(c),
            Story::Records => self.story_records(c),
            Story::Rhythm => self.story_rhythm(c),
            Story::Comebacks => self.story_comebacks(c),
            Story::NewAndBeaten => self.story_new_and_beaten(c),
            Story::Stores => self.story_stores(c),
            Story::Summary => self.story_summary(c, cx),
        };
        flex_center()
            .size_full()
            .child(div().w_full().max_w(rems(60.)).child(content))
            .into_any_element()
    }

    fn story_intro(&self, c: StoryCtx<'_>) -> AnyElement {
        let covers = cover_strip(c.r.games.iter().map(|g| &g.id), 7., COVER_ROW, c.snapshot);
        c.col(
            "library.year.intro.eyebrow",
            Some((c.r.year.to_string().into(), 10.)),
        )
        .child(lede(t("library.year.intro.title"), c.ink))
        .child(h_flex().pt_4().gap_3().items_end().children(covers))
        .child(sm(t("library.year.intro.hint"), c.ink.muted).pt_2())
        .into_any_element()
    }

    fn story_numbers(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let change = c.r.change_percent().map(|pct| {
            let (raw, icon, change_str) = pct_delta(pct, UiColors::of(cx));
            let color = irori_ui::style::legible(
                if pct == 0 { c.ink.muted } else { raw },
                &c.ink.surfaces,
                irori_ui::style::TEXT_CONTRAST,
                cx,
            );
            delta_pill(
                icon,
                t_args(
                    "library.year.numbers.versus",
                    &[
                        ("change", &change_str),
                        ("year", &(c.r.year - 1).to_string()),
                    ],
                ),
                color,
            )
        });
        let avg_tile = (c.r.sessions > 0).then(|| {
            let average = c.r.tracked_seconds / u64::from(c.r.sessions);
            tile(
                text::duration(average),
                t("library.year.word.average_session"),
                c.ink,
            )
        });
        c.col(
            "library.year.numbers.eyebrow",
            Some((hours(c.r.seconds), 8.)),
        )
        .child(lede(t("library.year.numbers.played"), c.ink))
        .children(change)
        .child(
            h_flex()
                .pt_4()
                .gap_3()
                .flex_wrap()
                .children(
                    year_facts(c.r)
                        .into_iter()
                        .map(|(v, cap)| tile(v, cap, c.ink)),
                )
                .children(avg_tile),
        )
        .into_any_element()
    }

    fn story_top_game(&self, c: StoryCtx<'_>) -> AnyElement {
        let Some(top) = c.r.games.first() else {
            return div().into_any_element();
        };
        let facts = [
            (
                IconName::Trophy,
                t_args(
                    "library.year.top.share",
                    &[("percent", &percent(c.r.share(top)))],
                ),
            ),
            (
                IconName::CalendarDays,
                text::count(
                    "library.year.top.days_one",
                    "library.year.top.days_other",
                    top.days,
                ),
            ),
            (
                IconName::Timer,
                text::count(
                    "library.stats.sessions_one",
                    "library.stats.sessions_other",
                    top.sessions,
                ),
            ),
        ];
        row_mid(2.5)
            .w_full()
            .child(
                col_grow(1.25)
                    .child(eyebrow(t("library.year.top.eyebrow"), c.primary, c.ink))
                    .child(div().line_clamp(2).child(display(c.title(&top.id), 4.5)))
                    .child(display(hours(top.seconds), 3.))
                    .child(wrap_row(0.5).pt_1().children(facts.into_iter().map(
                        |(icon, label)| {
                            glass_pill(c.ink)
                                .text_sm()
                                .font_medium()
                                .text_color(c.ink.text)
                                .child(Icon::new(icon).xsmall().text_color(c.primary))
                                .child(label)
                        },
                    ))),
            )
            .children(c.cover(&top.id, 15.))
            .into_any_element()
    }

    fn story_top_games(&self, c: StoryCtx<'_>) -> AnyElement {
        let top =
            c.r.games
                .first()
                .map_or(0., |g| c.r.share(g))
                .max(f32::EPSILON);
        let rows = c.r.games.iter().take(TOP_GAMES).enumerate().map(|(ix, g)| {
            let meta = format!("{} · {}", hours(g.seconds), percent(c.r.share(g))).into();
            glass_card(c.ink).w_full().px_3p5().py_2p5().child(
                row_mid(0.875)
                    .w_full()
                    .child(rank_badge(ix + 1, c.primary, c.ink))
                    .children(c.cover(&g.id, 3.25))
                    .child(bar_row(
                        c.title(&g.id),
                        meta,
                        c.r.share(g) / top,
                        c.primary,
                        c.ink,
                    )),
            )
        });
        c.titled(
            "library.year.top_games.eyebrow",
            "library.year.top_games.title",
        )
        .child(v_flex().pt_2().gap_2p5().children(rows))
        .into_any_element()
    }

    fn story_months(&self, c: StoryCtx<'_>) -> AnyElement {
        let busiest = c.r.busiest_month();
        let month_day = |m: usize| NaiveDate::from_ymd_opt(c.r.year, m as u32 + 1, 1);
        let headline = busiest.map(|m| {
            let day = month_day(m).unwrap_or_default();
            (
                t_args(
                    "library.year.months.busiest",
                    &[
                        ("month", &text::month(day)),
                        ("hours", &hours(c.r.months[m])),
                    ],
                ),
                3.5,
            )
        });
        c.col("library.year.months.eyebrow", headline)
            .child(div().pt_3().child(columns(
                "year-month",
                &c.r.months,
                None,
                busiest.map(|m| hours(c.r.months[m])),
                |m| month_day(m).map(text::month_short),
                |m, s| {
                    format!(
                        "{} · {}",
                        text::month(month_day(m).unwrap_or_default()),
                        hours(s)
                    )
                    .into()
                },
                (c.primary, c.ink),
            )))
            .into_any_element()
    }

    fn story_records(&self, c: StoryCtx<'_>) -> AnyElement {
        let mut specs = Vec::new();
        if let Some(s) = &c.r.longest_session {
            specs.push((
                IconName::Timer,
                t("library.year.records.session"),
                text::duration(s.seconds),
                t_args(
                    "library.year.records.session_detail",
                    &[
                        ("title", &c.title(&s.game)),
                        ("date", &text::long_date(s.start.date())),
                    ],
                ),
            ));
        }
        if let Some(run) = c.r.longest_streak.filter(|run| run.days > 1) {
            let end = run.start + chrono::Days::new(u64::from(run.days - 1));
            specs.push((
                IconName::Flame,
                t("library.year.records.streak"),
                text::count(
                    "library.year.records.streak_days_one",
                    "library.year.records.streak_days_other",
                    run.days,
                ),
                t_args(
                    "library.year.records.streak_detail",
                    &[
                        ("from", &text::long_date(run.start)),
                        ("to", &text::long_date(end)),
                    ],
                ),
            ));
        }
        if let Some((day, seconds)) = c.r.busiest_day {
            specs.push((
                IconName::CalendarDays,
                t("library.year.records.day"),
                text::duration(seconds),
                text::long_date(day),
            ));
        }
        let cards = specs
            .into_iter()
            .map(|(icon, cap, val, detail)| record(icon, cap, val, detail, c.primary, c.ink));
        c.titled("library.year.records.eyebrow", "library.year.records.title")
            .child(h_flex().pt_2().gap_4().flex_wrap().children(cards))
            .into_any_element()
    }

    fn story_rhythm(&self, c: StoryCtx<'_>) -> AnyElement {
        let headline = c.r.daypart().map(|part| {
            let key = match part {
                Daypart::Morning => "library.year.rhythm.morning",
                Daypart::Afternoon => "library.year.rhythm.afternoon",
                Daypart::Evening => "library.year.rhythm.evening",
                Daypart::Night => "library.year.rhythm.night",
            };
            (t(key), 3.5)
        });
        let busiest_day = c.r.busiest_weekday();
        let weekday = busiest_day.map(|d| {
            t_args(
                "library.year.rhythm.weekday",
                &[("weekday", &t(WEEKDAYS[d]))],
            )
        });
        let peak_hour =
            c.r.hours
                .iter()
                .enumerate()
                .max_by_key(|(_, s)| **s)
                .filter(|(_, s)| **s > 0)
                .map(|(h, &s)| SharedString::from(format!("{h:02}:00 · {}", hours(s))));
        // 5 January 2026 is a Monday.
        let weekday_labels: Vec<SharedString> = (0..7)
            .map(|d| {
                text::weekday_short(NaiveDate::from_ymd_opt(2026, 1, 5 + d).unwrap_or_default())
            })
            .collect();
        let peak_weekday = busiest_day.map(|d| {
            let short = weekday_labels
                .get(d)
                .cloned()
                .unwrap_or_else(|| t(WEEKDAYS[d]));
            SharedString::from(format!("{short} · {}", hours(c.r.weekdays[d])))
        });
        let slot = |grow, el| {
            div()
                .flex_grow(grow)
                .flex_basis(relative(0.))
                .min_w_0()
                .child(el)
        };
        c.col("library.year.rhythm.eyebrow", headline)
            .children(weekday.map(|w| lede(w, c.ink)))
            .child(
                h_flex()
                    .pt_3()
                    .gap_4()
                    .items_stretch()
                    .child(slot(
                        3.,
                        columns(
                            "year-hour",
                            &c.r.hours,
                            Some((t("library.year.rhythm.hours"), peak_hour)),
                            None,
                            |h| (h % 6 == 0).then(|| SharedString::from(format!("{h:02}"))),
                            |h, s| format!("{h:02}:00 · {}", hours(s)).into(),
                            (c.primary, c.ink),
                        ),
                    ))
                    .child(slot(
                        1.,
                        columns(
                            "year-weekday",
                            &c.r.weekdays,
                            Some((t("library.year.rhythm.days"), peak_weekday)),
                            None,
                            |d| weekday_labels.get(d).cloned(),
                            |d, s| format!("{} · {}", t(WEEKDAYS[d]), hours(s)).into(),
                            (c.primary, c.ink),
                        ),
                    )),
            )
            .into_any_element()
    }

    fn story_comebacks(&self, c: StoryCtx<'_>) -> AnyElement {
        let rows = c.r.comebacks.iter().map(|cb| {
            let key = if cb.rested == 1 {
                "library.year.comebacks.after_one"
            } else {
                "library.year.comebacks.after_other"
            };
            let detail = t_args(
                key,
                &[
                    ("count", &cb.rested.to_string()),
                    ("date", &text::long_date(cb.back)),
                ],
            );
            glass_card(c.ink).w_full().px_3p5().py_2p5().child(
                row_mid(1.).w_full().children(c.cover(&cb.id, 3.75)).child(
                    col_grow(0.25)
                        .child(trunc(c.title(&cb.id)).text_lg().font_semibold())
                        .child(sm(detail, c.ink.panel_muted)),
                ),
            )
        });
        c.titled(
            "library.year.comebacks.eyebrow",
            "library.year.comebacks.title",
        )
        .child(v_flex().pt_2().gap_2p5().children(rows))
        .into_any_element()
    }

    fn story_new_and_beaten(&self, c: StoryCtx<'_>) -> AnyElement {
        let groups: [(&str, &str, IconName, Vec<&GameId>); 2] = [
            (
                "library.year.word.new_games_one",
                "library.year.word.new_games_other",
                IconName::Sparkles,
                c.r.new_games.iter().collect(),
            ),
            (
                "library.year.word.beaten_one",
                "library.year.word.beaten_other",
                IconName::Trophy,
                c.r.beaten.iter().map(|(id, _)| id).collect(),
            ),
        ];
        let cols = groups
            .into_iter()
            .filter(|g| !g.3.is_empty())
            .map(|(one, other, icon, ids)| {
                let count = ids.len();
                glass_card(c.ink)
                    .flex_1()
                    .min_w(rems(16.))
                    .p_5()
                    .gap_3()
                    .child(
                        row_mid(0.75)
                            .child(Icon::new(icon).large().text_color(c.primary))
                            .child(display(count.to_string(), 3.75)),
                    )
                    .child(
                        div()
                            .text_base()
                            .text_color(c.ink.panel_muted)
                            .child(text::count_word(one, other, count as u64)),
                    )
                    .child(
                        h_flex()
                            .pt_2()
                            .gap_2()
                            .flex_wrap()
                            .children(cover_strip(ids, 4.25, COVER_ROW, c.snapshot)),
                    )
            });
        c.titled("library.year.new.eyebrow", "library.year.new.title")
            .child(
                h_flex()
                    .pt_2()
                    .gap_4()
                    .flex_wrap()
                    .items_stretch()
                    .children(cols),
            )
            .into_any_element()
    }

    fn story_stores(&self, c: StoryCtx<'_>) -> AnyElement {
        let top = c.r.stores.first().map_or(1, |(_, s)| *s).max(1);
        let rows = c.r.stores.iter().map(|(runner, s)| {
            bar_row(
                runner.store_name().to_string().into(),
                hours(*s),
                *s as f32 / top as f32,
                c.primary,
                c.ink,
            )
        });
        let systems = c.r.systems.iter().map(|(id, s)| {
            let name = irori_engines::systems::get(id).map_or(id.clone(), |sys| sys.name.clone());
            glass_pill(c.ink)
                .text_sm()
                .child(div().font_semibold().child(name))
                .child(div().text_color(c.ink.panel_muted).child(hours(*s)))
        });
        c.titled("library.year.stores.eyebrow", "library.year.stores.title")
            .child(
                glass_card(c.ink)
                    .w_full()
                    .max_w(rems(44.))
                    .p_5()
                    .gap_4()
                    .children(rows),
            )
            .when(!c.r.systems.is_empty(), |d| {
                d.child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("library.year.stores.systems")),
                        )
                        .child(h_flex().gap_2().flex_wrap().children(systems)),
                )
            })
            .into_any_element()
    }

    fn story_summary(&self, c: StoryCtx<'_>, cx: &mut Context<Self>) -> AnyElement {
        let med_btn = |id: &'static str, variant, icon, key, busy, on_click: RowClickFn| {
            let mut btn = CapsuleBtn::new(id.into(), variant);
            btn.icon = Some(icon);
            btn.label = Some(t(key));
            btn.size = gpui_kit::component::Size::Medium;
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
        let again_btn = med_btn(
            "year-again",
            CapsuleBtnVariant::Outline,
            IconName::RotateCcw,
            "library.year.summary.again",
            false,
            Box::new(cx.listener(|this, _, _, cx| this.go_to(0, cx))),
        );
        let title = t_args(
            "library.year.summary.title",
            &[("year", &c.r.year.to_string())],
        );
        wrap_row(2.5)
            .w_full()
            .child(
                c.col("library.year.summary.eyebrow", Some((title, 4.)))
                    .flex_1()
                    .min_w(rems(18.))
                    .child(lede(t("library.year.summary.description"), c.ink))
                    .child(
                        // Clicks on the buttons stay off the zones behind.
                        wrap_row(0.625)
                            .id("year-summary-actions")
                            .occlude()
                            .pt_2()
                            .child(save_btn)
                            .child(again_btn),
                    ),
            )
            .child(summary_poster(c.r, c.snapshot, c.primary, c.ink))
            .into_any_element()
    }
}

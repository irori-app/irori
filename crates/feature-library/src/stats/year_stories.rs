//! What each story of the Year in review shows: a caption, a headline in
//! display type and the figures or games behind it, laid out over the
//! backdrop in the colours [`BackdropInk`] holds legible there.

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, relative, rems,
};
use irori_core::GameId;
use irori_services::LibrarySnapshot;
use irori_ui::components::BackdropInk;
use irori_ui::i18n::{t, t_args};

use super::text;
use super::year::{Daypart, Story, YearReview};
use super::year_primitives::{
    ChartHeader, ColumnColors, accent, bar, columns, cover, delta_pill, display, eyebrow,
    glass_card, glass_pill, lede, percent, rank_badge, record, summary_poster, tile, title,
};
use super::year_view::YearReviewView;

/// Most covers a row of covers shows.
const COVER_ROW: usize = 6;
/// Most games the ranking shows.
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

impl YearReviewView {
    pub(super) fn render_story(
        &mut self,
        story: Story,
        review: &YearReview,
        snapshot: &LibrarySnapshot,
        ink: BackdropInk,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let primary = accent(ink, cx);
        let content = match story {
            Story::Intro => self.story_intro(review, snapshot, primary, ink),
            Story::Numbers => self.story_numbers(review, primary, ink, cx),
            Story::TopGame => self.story_top_game(review, snapshot, primary, ink),
            Story::TopGames => self.story_top_games(review, snapshot, primary, ink),
            Story::Months => self.story_months(review, primary, ink),
            Story::Records => self.story_records(review, snapshot, primary, ink),
            Story::Rhythm => self.story_rhythm(review, primary, ink),
            Story::Comebacks => self.story_comebacks(review, snapshot, primary, ink),
            Story::NewAndBeaten => self.story_new_and_beaten(review, snapshot, primary, ink),
            Story::Stores => self.story_stores(review, primary, ink),
            Story::Summary => self.story_summary(review, snapshot, primary, ink, cx),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(div().w_full().max_w(rems(60.)).child(content))
            .into_any_element()
    }

    fn story_intro(
        &self,
        r: &YearReview,
        snapshot: &LibrarySnapshot,
        primary: Hsla,
        ink: BackdropInk,
    ) -> AnyElement {
        let covers = r
            .games
            .iter()
            .filter_map(|g| cover(snapshot.get(&g.id), 7.))
            .take(COVER_ROW);
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.intro.eyebrow"), primary, ink))
            .child(display(r.year.to_string(), 10.))
            .child(lede(t("library.year.intro.title"), ink))
            .child(h_flex().pt_4().gap_3().items_end().children(covers))
            .child(
                div()
                    .pt_2()
                    .text_sm()
                    .text_color(ink.muted)
                    .child(t("library.year.intro.hint")),
            )
            .into_any_element()
    }

    fn story_numbers(
        &self,
        r: &YearReview,
        primary: Hsla,
        ink: BackdropInk,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let change = r.change_percent().map(|pct| {
            let (color, icon, sign) = match pct.signum() {
                1 => (theme.success, IconName::TrendingUp, "+"),
                -1 => (theme.danger, IconName::TrendingDown, "−"),
                _ => (ink.muted, IconName::Minus, ""),
            };
            let color =
                irori_ui::style::legible(color, &ink.surfaces, irori_ui::style::TEXT_CONTRAST, cx);
            delta_pill(
                icon,
                t_args(
                    "library.year.numbers.versus",
                    &[
                        ("change", &format!("{sign}{}%", pct.unsigned_abs())),
                        ("year", &(r.year - 1).to_string()),
                    ],
                ),
                color,
            )
        });
        let average = r.seconds / u64::from(r.sessions.max(1));
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.numbers.eyebrow"), primary, ink))
            .child(display(text::hours(r.seconds / 60), 8.))
            .child(lede(t("library.year.numbers.played"), ink))
            .children(change)
            .child(
                h_flex()
                    .pt_4()
                    .gap_3()
                    .flex_wrap()
                    .child(tile(
                        r.days_played.to_string(),
                        text::count_word(
                            "library.year.word.days_played_one",
                            "library.year.word.days_played_other",
                            r.days_played.into(),
                        ),
                        ink,
                    ))
                    .child(tile(
                        r.games.len().to_string(),
                        text::count_word(
                            "library.year.word.games_one",
                            "library.year.word.games_other",
                            r.games.len() as u64,
                        ),
                        ink,
                    ))
                    .child(tile(
                        r.sessions.to_string(),
                        text::count_word(
                            "library.year.word.sessions_one",
                            "library.year.word.sessions_other",
                            r.sessions.into(),
                        ),
                        ink,
                    ))
                    .child(tile(
                        text::duration(average),
                        t("library.year.word.average_session"),
                        ink,
                    )),
            )
            .into_any_element()
    }

    fn story_top_game(
        &self,
        r: &YearReview,
        snapshot: &LibrarySnapshot,
        primary: Hsla,
        ink: BackdropInk,
    ) -> AnyElement {
        let Some(top) = r.games.first() else {
            return div().into_any_element();
        };
        let facts = [
            (
                IconName::Trophy,
                t_args(
                    "library.year.top.share",
                    &[("percent", &percent(r.share(top)))],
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
        h_flex()
            .w_full()
            .gap_10()
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_5()
                    .child(eyebrow(t("library.year.top.eyebrow"), primary, ink))
                    .child(
                        div()
                            .line_clamp(2)
                            .child(display(title(&top.id, snapshot), 4.5)),
                    )
                    .child(display(text::hours(top.seconds / 60), 3.))
                    .child(
                        h_flex()
                            .pt_1()
                            .gap_2()
                            .flex_wrap()
                            .children(facts.into_iter().map(|(icon, label)| {
                                glass_pill(ink)
                                    .text_sm()
                                    .font_medium()
                                    .text_color(ink.text)
                                    .child(Icon::new(icon).xsmall().text_color(primary))
                                    .child(label)
                            })),
                    ),
            )
            .children(cover(snapshot.get(&top.id), 15.))
            .into_any_element()
    }

    fn story_top_games(
        &self,
        r: &YearReview,
        snapshot: &LibrarySnapshot,
        primary: Hsla,
        ink: BackdropInk,
    ) -> AnyElement {
        let track = ink.text.opacity(0.14);
        let top = r.games.first().map_or(0., |g| r.share(g)).max(f32::EPSILON);
        let rows = r.games.iter().take(TOP_GAMES).enumerate().map(|(ix, g)| {
            let game = snapshot.get(&g.id);
            glass_card(ink).w_full().px_3p5().py_2p5().child(
                h_flex()
                    .w_full()
                    .gap_3p5()
                    .items_center()
                    .child(rank_badge(ix + 1, primary, ink))
                    .children(cover(game, 3.25))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_3()
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_base()
                                            .font_semibold()
                                            .child(title(&g.id, snapshot)),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_sm()
                                            .text_color(ink.panel_muted)
                                            .child(format!(
                                                "{} · {}",
                                                text::hours(g.seconds / 60),
                                                percent(r.share(g))
                                            )),
                                    ),
                            )
                            .child(bar(r.share(g) / top, primary, track)),
                    ),
            )
        });
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.top_games.eyebrow"), primary, ink))
            .child(display(t("library.year.top_games.title"), 3.5))
            .child(v_flex().pt_2().gap_2p5().children(rows))
            .into_any_element()
    }

    fn story_months(&self, r: &YearReview, primary: Hsla, ink: BackdropInk) -> AnyElement {
        let busiest = r.busiest_month();
        let headline = busiest.map(|m| {
            let day = NaiveDate::from_ymd_opt(r.year, m as u32 + 1, 1).unwrap_or_default();
            t_args(
                "library.year.months.busiest",
                &[
                    ("month", &text::month(day)),
                    ("hours", &text::hours(r.months[m] / 60)),
                ],
            )
        });
        let peak_label = busiest.map(|m| text::hours(r.months[m] / 60));
        let year = r.year;
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.months.eyebrow"), primary, ink))
            .children(headline.map(|h| display(h, 3.5)))
            .child(div().pt_3().child(columns(
                "year-month",
                &r.months,
                None,
                peak_label,
                |m| NaiveDate::from_ymd_opt(year, m as u32 + 1, 1).map(text::month_short),
                |m, seconds| {
                    let day = NaiveDate::from_ymd_opt(year, m as u32 + 1, 1).unwrap_or_default();
                    SharedString::from(format!(
                        "{} · {}",
                        text::month(day),
                        text::hours(seconds / 60)
                    ))
                },
                ColumnColors {
                    strong: primary,
                    quiet: ink.text.opacity(0.28),
                    ink,
                },
            )))
            .into_any_element()
    }

    fn story_records(
        &self,
        r: &YearReview,
        snapshot: &LibrarySnapshot,
        primary: Hsla,
        ink: BackdropInk,
    ) -> AnyElement {
        let mut cards: Vec<AnyElement> = Vec::new();
        if let Some(s) = &r.longest_session {
            cards.push(record(
                IconName::Timer,
                t("library.year.records.session"),
                text::duration(s.seconds),
                t_args(
                    "library.year.records.session_detail",
                    &[
                        ("title", &title(&s.game, snapshot)),
                        ("date", &text::long_date(s.start.date())),
                    ],
                ),
                primary,
                ink,
            ));
        }
        if let Some(run) = r.longest_streak.filter(|run| run.days > 1) {
            let end = run.start + chrono::Days::new(u64::from(run.days - 1));
            cards.push(record(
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
                primary,
                ink,
            ));
        }
        if let Some((day, seconds)) = r.busiest_day {
            cards.push(record(
                IconName::CalendarDays,
                t("library.year.records.day"),
                text::duration(seconds),
                text::long_date(day),
                primary,
                ink,
            ));
        }
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.records.eyebrow"), primary, ink))
            .child(display(t("library.year.records.title"), 3.5))
            .child(h_flex().pt_2().gap_4().flex_wrap().children(cards))
            .into_any_element()
    }

    fn story_rhythm(&self, r: &YearReview, primary: Hsla, ink: BackdropInk) -> AnyElement {
        let headline = r.daypart().map(|part| {
            t(match part {
                Daypart::Morning => "library.year.rhythm.morning",
                Daypart::Afternoon => "library.year.rhythm.afternoon",
                Daypart::Evening => "library.year.rhythm.evening",
                Daypart::Night => "library.year.rhythm.night",
            })
        });
        let busiest_day = r.busiest_weekday();
        let weekday = busiest_day.map(|d| {
            t_args(
                "library.year.rhythm.weekday",
                &[("weekday", &t(WEEKDAYS[d]))],
            )
        });
        let peak_hour = r
            .hours
            .iter()
            .enumerate()
            .max_by_key(|(_, s)| **s)
            .filter(|(_, s)| **s > 0)
            .map(|(h, s)| SharedString::from(format!("{h:02}:00 · {}", text::hours(s / 60))));
        let weekday_labels: Vec<SharedString> = (0..7)
            .map(|d| {
                // 5 January 2026 is a Monday.
                let day = NaiveDate::from_ymd_opt(2026, 1, 5 + d as u32).unwrap_or_default();
                text::weekday_short(day)
            })
            .collect();
        let peak_weekday = busiest_day.map(|d| {
            let short = weekday_labels
                .get(d)
                .cloned()
                .unwrap_or_else(|| t(WEEKDAYS[d]));
            SharedString::from(format!("{short} · {}", text::hours(r.weekdays[d] / 60)))
        });
        let colors = ColumnColors {
            strong: primary,
            quiet: ink.text.opacity(0.28),
            ink,
        };
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.rhythm.eyebrow"), primary, ink))
            .children(headline.map(|h| display(h, 3.5)))
            .children(weekday.map(|w| lede(w, ink)))
            .child(
                h_flex()
                    .pt_3()
                    .gap_4()
                    .items_stretch()
                    .child(
                        div()
                            .flex_grow(3.)
                            .flex_basis(relative(0.))
                            .min_w_0()
                            .child(columns(
                                "year-hour",
                                &r.hours,
                                Some(ChartHeader {
                                    title: t("library.year.rhythm.hours"),
                                    badge: peak_hour,
                                }),
                                None,
                                |h| (h % 6 == 0).then(|| SharedString::from(format!("{h:02}"))),
                                |h, seconds| {
                                    SharedString::from(format!(
                                        "{h:02}:00 · {}",
                                        text::hours(seconds / 60)
                                    ))
                                },
                                colors,
                            )),
                    )
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(relative(0.))
                            .min_w_0()
                            .child(columns(
                                "year-weekday",
                                &r.weekdays,
                                Some(ChartHeader {
                                    title: t("library.year.rhythm.days"),
                                    badge: peak_weekday,
                                }),
                                None,
                                |d| weekday_labels.get(d).cloned(),
                                |d, seconds| {
                                    SharedString::from(format!(
                                        "{} · {}",
                                        t(WEEKDAYS[d]),
                                        text::hours(seconds / 60)
                                    ))
                                },
                                colors,
                            )),
                    ),
            )
            .into_any_element()
    }

    fn story_comebacks(
        &self,
        r: &YearReview,
        snapshot: &LibrarySnapshot,
        primary: Hsla,
        ink: BackdropInk,
    ) -> AnyElement {
        let rows = r.comebacks.iter().map(|c| {
            glass_card(ink).w_full().px_3p5().py_2p5().child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_center()
                    .children(cover(snapshot.get(&c.id), 3.75))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_lg()
                                    .font_semibold()
                                    .child(title(&c.id, snapshot)),
                            )
                            .child(div().text_sm().text_color(ink.panel_muted).child(t_args(
                                if c.rested == 1 {
                                    "library.year.comebacks.after_one"
                                } else {
                                    "library.year.comebacks.after_other"
                                },
                                &[
                                    ("count", &c.rested.to_string()),
                                    ("date", &text::long_date(c.back)),
                                ],
                            ))),
                    ),
            )
        });
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.comebacks.eyebrow"), primary, ink))
            .child(display(t("library.year.comebacks.title"), 3.5))
            .child(v_flex().pt_2().gap_2p5().children(rows))
            .into_any_element()
    }

    fn story_new_and_beaten(
        &self,
        r: &YearReview,
        snapshot: &LibrarySnapshot,
        primary: Hsla,
        ink: BackdropInk,
    ) -> AnyElement {
        let column = |count: usize, one: &str, other: &str, icon: IconName, ids: Vec<&GameId>| {
            glass_card(ink)
                .flex_1()
                .min_w(rems(16.))
                .p_5()
                .gap_3()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(Icon::new(icon).large().text_color(primary))
                        .child(display(count.to_string(), 3.75)),
                )
                .child(
                    div()
                        .text_base()
                        .text_color(ink.panel_muted)
                        .child(text::count_word(one, other, count as u64)),
                )
                .child(
                    h_flex().pt_2().gap_2().flex_wrap().children(
                        ids.into_iter()
                            .filter_map(|id| cover(snapshot.get(id), 4.25))
                            .take(COVER_ROW),
                    ),
                )
                .into_any_element()
        };
        let mut columns_row: Vec<AnyElement> = Vec::new();
        if !r.new_games.is_empty() {
            columns_row.push(column(
                r.new_games.len(),
                "library.year.word.new_games_one",
                "library.year.word.new_games_other",
                IconName::Sparkles,
                r.new_games.iter().collect(),
            ));
        }
        if !r.beaten.is_empty() {
            columns_row.push(column(
                r.beaten.len(),
                "library.year.word.beaten_one",
                "library.year.word.beaten_other",
                IconName::Trophy,
                r.beaten.iter().map(|(id, _)| id).collect(),
            ));
        }
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.new.eyebrow"), primary, ink))
            .child(display(t("library.year.new.title"), 3.5))
            .child(
                h_flex()
                    .pt_2()
                    .gap_4()
                    .flex_wrap()
                    .items_stretch()
                    .children(columns_row),
            )
            .into_any_element()
    }

    fn story_stores(&self, r: &YearReview, primary: Hsla, ink: BackdropInk) -> AnyElement {
        let track = ink.text.opacity(0.14);
        let top = r.stores.first().map_or(1, |(_, s)| *s).max(1);
        let rows = r.stores.iter().map(|(runner, seconds)| {
            v_flex()
                .w_full()
                .gap_1p5()
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_base()
                                .font_semibold()
                                .child(runner.store_name()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(ink.panel_muted)
                                .child(text::hours(seconds / 60)),
                        ),
                )
                .child(bar(*seconds as f32 / top as f32, primary, track))
        });
        let systems = r.systems.iter().map(|(id, seconds)| {
            let name = irori_engines::systems::get(id).map_or(id.clone(), |s| s.name.clone());
            glass_pill(ink)
                .text_sm()
                .child(div().font_semibold().child(name))
                .child(
                    div()
                        .text_color(ink.panel_muted)
                        .child(text::hours(seconds / 60)),
                )
        });
        v_flex()
            .gap_5()
            .child(eyebrow(t("library.year.stores.eyebrow"), primary, ink))
            .child(display(t("library.year.stores.title"), 3.5))
            .child(
                glass_card(ink)
                    .w_full()
                    .max_w(rems(44.))
                    .p_5()
                    .gap_4()
                    .children(rows),
            )
            .when(!r.systems.is_empty(), |d| {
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

    fn story_summary(
        &self,
        r: &YearReview,
        snapshot: &LibrarySnapshot,
        primary: Hsla,
        ink: BackdropInk,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let poster = summary_poster(r, snapshot, primary, ink);
        let saving = self.saving;
        h_flex()
            .w_full()
            .gap_10()
            .items_center()
            .flex_wrap()
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(18.))
                    .gap_5()
                    .child(eyebrow(t("library.year.summary.eyebrow"), primary, ink))
                    .child(display(
                        t_args(
                            "library.year.summary.title",
                            &[("year", &r.year.to_string())],
                        ),
                        4.,
                    ))
                    .child(lede(t("library.year.summary.description"), ink))
                    .child(
                        // Clicks on the buttons stay off the zones behind.
                        h_flex()
                            .id("year-summary-actions")
                            .occlude()
                            .pt_2()
                            .gap_2p5()
                            .flex_wrap()
                            .child(
                                Button::new("year-save-card")
                                    .primary()
                                    .rounded_full()
                                    .icon(IconName::ImageDown)
                                    .label(t("library.year.card.save"))
                                    .loading(saving)
                                    .disabled(saving)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_card(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("year-again")
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::RotateCcw)
                                    .label(t("library.year.summary.again"))
                                    .on_click(cx.listener(|this, _, _, cx| this.go_to(0, cx))),
                            ),
                    ),
            )
            .child(poster)
            .into_any_element()
    }
}

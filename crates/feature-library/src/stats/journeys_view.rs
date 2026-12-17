//! Journeys tab: atmospheric hero strip, 1-row filter/sort bar, and virtualized journey board.

use std::ops::Range;
use std::rc::Rc;

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, Size, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, relative, rems, size,
};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleTab, EmptyState};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible_towards};
use irori_ui::surface::{hairline, hairline_strong, surface_inset};

use super::hero::{
    HERO_REM, between, big_number, capsule_tabs, centered, chip, cover_thumb, dot, flex_center,
    game_title, glow_shadow, h_line, hero_headline, kpi_strip, label_stack, mono_xs, muted_xs,
    row_mid, sm, text_tip, trunc, wrap_row, xs,
};
use super::journeys::{Journeys, Lane, LaneFilter, LaneSort, axis_ticks, position};
use super::{StatsView, text};

const PAD_REM: f32 = 1.5;
const HERO_GAP_REM: f32 = 1.25;
const CONTROLS_REM: f32 = 3.5;
const BOARD_HEADER_REM: f32 = 6.25;
const LANE_REM: f32 = 4.4;
const EMPTY_FILTER_REM: f32 = 5.0;
const BOARD_FOOTER_REM: f32 = 3.1;
const LEFT_REM: f32 = 13.5;
const RIGHT_REM: f32 = 8.5;
const MAX_CONCURRENCY_PIPS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JourneyItem {
    Hero,
    Controls,
    BoardHeader,
    Lane(usize),
    EmptyFilter,
    BoardFooter,
    End,
}

impl JourneyItem {
    fn height_rem(self) -> f32 {
        match self {
            Self::Hero => PAD_REM + HERO_REM + HERO_GAP_REM,
            Self::Controls => CONTROLS_REM,
            Self::BoardHeader => BOARD_HEADER_REM,
            Self::Lane(_) => LANE_REM,
            Self::EmptyFilter => EMPTY_FILTER_REM,
            Self::BoardFooter => BOARD_FOOTER_REM,
            Self::End => PAD_REM,
        }
    }
}

fn filter_label(f: LaneFilter) -> SharedString {
    t(match f {
        LaneFilter::All => "library.stats.journeys.filter.all",
        LaneFilter::Beaten => "library.stats.journeys.filter.beaten",
        LaneFilter::Ongoing => "library.stats.journeys.filter.ongoing",
        LaneFilter::Abandoned => "library.stats.journeys.filter.abandoned",
        LaneFilter::StartedHere => "library.stats.journeys.filter.started",
    })
}

fn filter_count(j: &Journeys, f: LaneFilter) -> usize {
    match f {
        LaneFilter::All => j.lanes.len(),
        LaneFilter::Beaten => j.lanes.iter().filter(|l| l.beaten.is_some()).count(),
        LaneFilter::Ongoing => j.lanes.iter().filter(|l| l.ongoing).count(),
        LaneFilter::Abandoned => j.lanes.iter().filter(|l| l.abandoned.is_some()).count(),
        LaneFilter::StartedHere => j.lanes.iter().filter(|l| l.started_here).count(),
    }
}

fn sort_label(s: LaneSort) -> SharedString {
    t(match s {
        LaneSort::Started => "library.stats.journeys.sort.started",
        LaneSort::Time => "library.stats.journeys.sort.time",
        LaneSort::Recent => "library.stats.journeys.sort.recent",
    })
}

fn board_slice(cx: &App) -> Div {
    let c = UiColors::of(cx);
    div()
        .w_full()
        .h_full()
        .px_4()
        .border_l_1()
        .border_r_1()
        .border_color(c.hairline)
        .bg(c.secondary)
}

fn tick_guides(ticks_list: &[(f32, SharedString)], color: Hsla) -> impl Iterator<Item = Div> + '_ {
    ticks_list.iter().map(move |(pos, _)| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(*pos))
            .w(px(1.))
            .bg(color)
    })
}

fn status_dot(icon: IconName, fill: Hsla, diameter_rem: f32) -> Div {
    let ink = legible_towards(gpui_kit::white(), &[fill], ICON_CONTRAST, gpui_kit::black());
    flex_center()
        .size(rems(diameter_rem))
        .rounded_full()
        .bg(fill)
        .child(
            Icon::new(icon)
                .size(rems(diameter_rem * 0.56))
                .text_color(ink),
        )
}

impl StatsView {
    fn journey_lanes(&self) -> Vec<usize> {
        self.journeys
            .as_ref()
            .map(|j| j.shown(self.lane_filter, self.lane_sort))
            .unwrap_or_default()
    }

    fn journey_items(&self, lane_count: usize) -> Vec<JourneyItem> {
        let mut items = Vec::with_capacity(lane_count + 5);
        items.extend([
            JourneyItem::Hero,
            JourneyItem::Controls,
            JourneyItem::BoardHeader,
        ]);
        if lane_count == 0 {
            items.push(JourneyItem::EmptyFilter);
        } else {
            items.extend((0..lane_count).map(JourneyItem::Lane));
        }
        items.extend([JourneyItem::BoardFooter, JourneyItem::End]);
        items
    }

    pub(super) fn render_journeys(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(journeys) = self.journeys.clone() else {
            return div().into_any_element();
        };
        if journeys.lanes.is_empty() {
            return v_flex()
                .size_full()
                .p(rems(PAD_REM))
                .gap_5()
                .child(self.render_journeys_hero(&journeys, window, cx))
                .child(centered(EmptyState::new(
                    IconName::Route,
                    t("library.stats.journeys.empty.title"),
                )))
                .into_any_element();
        }
        let items = self.journey_items(self.journey_lanes().len());
        let rem = window.rem_size();
        let sizes: Vec<Size<Pixels>> = items
            .iter()
            .map(|i| size(px(0.), rem * i.height_rem()))
            .collect();
        if *self.journey_sizes != sizes {
            self.journey_sizes = Rc::new(sizes);
        }
        v_virtual_list(
            cx.entity(),
            "stats-journeys",
            self.journey_sizes.clone(),
            |this, range, window, cx| this.render_journey_items(range, window, cx),
        )
        .track_scroll(&self.journey_scroll)
        .size_full()
        .into_any_element()
    }

    fn render_journey_items(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(journeys) = self.journeys.clone() else {
            return Vec::new();
        };
        let lanes = self.journey_lanes();
        let items = self.journey_items(lanes.len());
        let today = Self::today();
        let ticks_list = axis_ticks(&journeys.period, today);
        range
            .filter_map(|ix| {
                let item = *items.get(ix)?;
                let content = match item {
                    JourneyItem::Hero => self.render_journeys_hero(&journeys, window, cx),
                    JourneyItem::Controls => self.render_journey_controls(&journeys, cx),
                    JourneyItem::BoardHeader => {
                        render_board_header(&journeys, &ticks_list, today, cx)
                    }
                    JourneyItem::Lane(n) => {
                        let lane = journeys.lanes.get(*lanes.get(n)?)?;
                        self.render_journey_lane(n, lane, &journeys, &ticks_list, today, cx)
                    }
                    JourneyItem::EmptyFilter => render_empty_filter(cx),
                    JourneyItem::BoardFooter => render_board_footer(cx),
                    JourneyItem::End => div().into_any_element(),
                };
                Some(
                    div()
                        .w_full()
                        .h(rems(item.height_rem()))
                        .px(rems(PAD_REM))
                        .when(item == JourneyItem::Hero, |d| {
                            d.pt(rems(PAD_REM)).pb(rems(HERO_GAP_REM))
                        })
                        .child(content)
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn render_journeys_hero(
        &self,
        j: &Journeys,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let library = irori_ui::models(cx).library.read(cx).snapshot.clone();
        let art = j
            .lanes
            .iter()
            .max_by_key(|l| (l.seconds, l.last()))
            .or_else(|| j.lanes.first())
            .and_then(|l| library.get(&l.id))
            .and_then(|g| g.hero_art().map(str::to_owned));
        let c = UiColors::of(cx);
        let beaten = j.lanes.iter().filter(|l| l.beaten.is_some()).count();
        let word = text::count_word(
            "library.stats.journeys.word_one",
            "library.stats.journeys.word_other",
            j.lanes.len() as u64,
        );
        let headline = hero_headline(
            t_args(
                "library.stats.journeys.eyebrow",
                &[("period", &text::period(&j.period))],
            ),
            wrap_row(0.625)
                .child(big_number(j.lanes.len().to_string().into()))
                .child(sm(word, c.muted).font_medium())
                .when(beaten > 0, |row| {
                    row.child(chip(
                        Some(IconName::Check),
                        t_args(
                            "library.stats.journeys.beaten",
                            &[("count", &beaten.to_string())],
                        ),
                        c.success,
                    ))
                })
                .into_any_element(),
            None,
            cx,
        );
        let avg_pace = if j.lanes.is_empty() {
            0.0
        } else {
            j.lanes.iter().map(|l| l.hours_per_week).sum::<f32>() / j.lanes.len() as f32
        };
        let kpis = kpi_strip(
            &[
                (
                    IconName::Layers,
                    c.primary,
                    t("library.stats.journeys.kpi.peak_at_once"),
                    j.most_at_once.to_string().into(),
                ),
                (
                    IconName::Gauge,
                    c.muted,
                    t("library.stats.journeys.kpi.avg_pace"),
                    t_args(
                        "library.stats.journeys.pace_short",
                        &[("hours", &format!("{avg_pace:.1}"))],
                    ),
                ),
            ],
            None,
            cx,
        );
        self.render_hero(art, headline, Some(kpis), window, cx)
    }

    fn render_journey_controls(&self, j: &Journeys, cx: &mut Context<Self>) -> AnyElement {
        let filters = capsule_tabs(
            "journeys-filter",
            LaneFilter::ALL
                .into_iter()
                .map(|f| {
                    (
                        CapsuleTab::new(filter_label(f)).badge(filter_count(j, f).to_string()),
                        f,
                    )
                })
                .collect(),
            self.lane_filter,
            false,
            cx,
            |this, f, cx| {
                this.lane_filter = f;
                cx.notify();
            },
        );
        let sorts = capsule_tabs(
            "journeys-sort",
            LaneSort::ALL
                .into_iter()
                .map(|s| (CapsuleTab::new(sort_label(s)), s))
                .collect(),
            self.lane_sort,
            false,
            cx,
            |this, s, cx| {
                this.lane_sort = s;
                cx.notify();
            },
        );
        between(filters, sorts)
            .h_full()
            .pb_3()
            .flex_wrap()
            .gap_3()
            .into_any_element()
    }
}

fn board_row(height_rem: f32, left: Div, center: Div, right: Div) -> Div {
    row_mid(0.75)
        .w_full()
        .px_3()
        .h(rems(height_rem))
        .child(left.w(rems(LEFT_REM)).flex_shrink_0())
        .child(div().flex_1().min_w_0().px_2().child(center))
        .child(right.w(rems(RIGHT_REM)).flex_shrink_0())
}

fn render_board_header(
    j: &Journeys,
    ticks_list: &[(f32, SharedString)],
    today: NaiveDate,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let pip_glow = glow_shadow(c.primary.opacity(0.45), 4.);
    let concurrency_track = div()
        .relative()
        .w_full()
        .h(rems(2.4))
        .child(h_line(c.hairline).bottom_0())
        .children(tick_guides(ticks_list, c.hairline.opacity(0.5)))
        .children(j.at_once.iter().enumerate().map(|(ix, (day, count))| {
            let shown_pips = (*count).min(MAX_CONCURRENCY_PIPS);
            let tip: SharedString = format!(
                "{} · {}",
                text::long_date(*day),
                text::count(
                    "library.stats.library.games_one",
                    "library.stats.library.games_other",
                    *count as u64
                )
            )
            .into();
            let glow = pip_glow.clone();
            v_flex()
                .id(("journey-at-once", ix))
                .absolute()
                .bottom_0()
                .left(relative(position(&j.period, *day, today)))
                .ml(rems(-0.22))
                .w(rems(0.44))
                .h_full()
                .pb(rems(0.17))
                .justify_end()
                .items_center()
                .gap(rems(0.11))
                .tooltip(text_tip(tip))
                .children((0..shown_pips).rev().map(move |level| {
                    let alpha = if shown_pips <= 1 {
                        1.0
                    } else {
                        0.55 + 0.45 * (level as f32 / (shown_pips - 1) as f32)
                    };
                    dot(0.22, c.primary.opacity(alpha))
                        .when(level + 1 == shown_pips, |p| p.shadow(glow.clone()))
                }))
        }));

    let concurrency_row = board_row(
        2.6,
        trunc(t("library.stats.journeys.games_at_once"))
            .text_xs()
            .font_semibold(),
        concurrency_track,
        muted_xs(t("library.stats.journeys.col_outcome"), cx)
            .font_medium()
            .text_right(),
    );
    let ticks_track = div()
        .relative()
        .w_full()
        .h(rems(1.1))
        .children(ticks_list.iter().map(|(pos, label)| {
            let el = mono_xs(label.clone(), c.muted, cx).absolute().top_0();
            if *pos <= 0.04 {
                el.left_0()
            } else if *pos >= 0.92 {
                el.right_0()
            } else {
                el.left(relative(*pos)).ml(rems(-1.1))
            }
        }));

    board_slice(cx)
        .flex()
        .flex_col()
        .rounded_t(cx.theme().radius_lg)
        .border_t_1()
        .pt_3()
        .pb_2()
        .justify_between()
        .child(
            v_flex()
                .w_full()
                .gap_1()
                .child(concurrency_row)
                .child(board_row(1.25, div(), ticks_track, div())),
        )
        .child(hairline(cx))
        .into_any_element()
}

fn render_empty_filter(cx: &App) -> AnyElement {
    board_slice(cx)
        .flex()
        .items_center()
        .justify_center()
        .child(sm(
            t("library.stats.journeys.filter_empty"),
            UiColors::of(cx).muted,
        ))
        .into_any_element()
}

fn render_board_footer(cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let item = |glyph: AnyElement, key: &str| row_mid(0.375).child(glyph).child(t(key));
    board_slice(cx)
        .flex()
        .flex_col()
        .rounded_b(cx.theme().radius_lg)
        .border_b_1()
        .pt_2()
        .pb_3()
        .gap_2()
        .child(hairline(cx))
        .child(
            wrap_row(0.25)
                .gap_x_4()
                .px_3()
                .text_xs()
                .text_color(c.muted)
                .child(item(
                    row_mid(0.25)
                        .child(dot(0.28, c.primary.opacity(0.65)))
                        .child(dot(0.5, c.primary))
                        .into_any_element(),
                    "library.stats.journeys.legend.dot_size",
                ))
                .child(item(
                    status_dot(IconName::Check, c.success, 0.8).into_any_element(),
                    "library.stats.journeys.filter.beaten",
                ))
                .child(item(
                    status_dot(IconName::X, c.danger, 0.8).into_any_element(),
                    "library.stats.journeys.filter.abandoned",
                ))
                .child(item(
                    Icon::new(IconName::ArrowLeft)
                        .xsmall()
                        .text_color(c.muted)
                        .into_any_element(),
                    "library.stats.journeys.legend.started_before",
                )),
        )
        .into_any_element()
}

impl StatsView {
    fn render_journey_lane(
        &self,
        n: usize,
        lane: &Lane,
        j: &Journeys,
        ticks_list: &[(f32, SharedString)],
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let library = irori_ui::models(cx).library.read(cx).snapshot.clone();
        let title = game_title(&lane.id, &library);
        let (c, theme) = (UiColors::of(cx), cx.theme());
        let mono = theme.mono_font_family.clone();
        let border_hover = hairline_strong(cx);
        let row_hover = c
            .muted_bg
            .opacity(if theme.mode.is_dark() { 0.80 } else { 0.90 });
        let accent = if lane.beaten.is_some() {
            c.success
        } else if lane.abandoned.is_some() {
            c.danger
        } else {
            c.primary
        };
        let sessions_text = text::count(
            "library.stats.journeys.sessions_one",
            "library.stats.journeys.sessions_other",
            lane.sessions as u64,
        );
        let (origin_text, origin_color) = if lane.started_here {
            (t("library.stats.journeys.filter.started"), c.success_fg)
        } else {
            (t("library.stats.journeys.origin.before"), c.muted)
        };
        let cover = match library.get(&lane.id) {
            Some(g) => cover_thumb(g, 2.0, 4.).into_any_element(),
            None => div()
                .w(rems(2.0))
                .h(rems(3.0))
                .flex_shrink_0()
                .rounded(px(4.))
                .bg(c.muted_bg)
                .into_any_element(),
        };
        let left_rail = row_mid(0.625)
            .w(rems(LEFT_REM))
            .flex_shrink_0()
            .min_w_0()
            .child(cover)
            .child(label_stack(
                trunc(title.clone()).text_sm().font_semibold(),
                Some(
                    row_mid(0.25)
                        .min_w_0()
                        .text_xs()
                        .child(
                            trunc(origin_text)
                                .when(lane.started_here, |d| d.font_medium())
                                .text_color(origin_color),
                        )
                        .child(xs("·", c.muted))
                        .child(trunc(sessions_text).text_color(c.muted))
                        .into_any_element(),
                ),
            ));

        let most = lane
            .days
            .iter()
            .map(|(_, s)| *s)
            .max()
            .unwrap_or(1)
            .max(1800);
        let pos_of = |d: NaiveDate| position(&j.period, d, today);
        let (first, last) = (lane.first(), lane.last());
        let ribbon_end = last.map(|l| {
            l.max(lane.beaten.unwrap_or(l))
                .max(lane.abandoned.unwrap_or(l))
        });
        let end_markers = [
            (
                lane.beaten,
                "journey-beaten",
                IconName::Check,
                c.success,
                "library.stats.journeys.filter.beaten",
            ),
            (
                lane.abandoned,
                "journey-abandoned",
                IconName::X,
                c.danger,
                "library.stats.journeys.filter.abandoned",
            ),
        ]
        .into_iter()
        .filter_map(|(day, prefix, icon, fill, key)| {
            let d = day?;
            let tip: SharedString = format!("{title} · {} · {}", t(key), text::long_date(d)).into();
            Some(
                status_dot(icon, fill, 1.0)
                    .id(ElementId::Name(format!("{prefix}-{n}").into()))
                    .absolute()
                    .left(relative(pos_of(d)))
                    .top(rems(1.0))
                    .ml(rems(-0.5))
                    .mt(rems(-0.5))
                    .border_2()
                    .border_color(c.bg)
                    .tooltip(text_tip(tip)),
            )
        });
        let track_inner = div()
            .relative()
            .w_full()
            .h(rems(2.0))
            .child(h_line(c.hairline.opacity(0.65)).top(rems(1.0)))
            .children(tick_guides(ticks_list, c.hairline.opacity(0.45)))
            .when(!lane.started_here, |track| {
                let first_pos = first.map_or(0.0, pos_of);
                track
                    .when(first_pos > 0.005, |t| {
                        t.child(
                            div()
                                .absolute()
                                .top(rems(0.94))
                                .left_0()
                                .w(relative(first_pos))
                                .h(rems(0.12))
                                .bg(c.muted.opacity(0.28)),
                        )
                    })
                    .child(
                        div().absolute().left(rems(-0.35)).top(rems(0.65)).child(
                            Icon::new(IconName::ArrowLeft)
                                .size(rems(0.7))
                                .text_color(c.muted),
                        ),
                    )
            })
            .when_some(first.zip(ribbon_end), |track, (a, b)| {
                let (from, to) = (pos_of(a), pos_of(b));
                track.child(
                    div()
                        .absolute()
                        .top(rems(0.83))
                        .left(relative(from))
                        .w(relative((to - from).max(0.004)))
                        .h(rems(0.34))
                        .rounded_full()
                        .bg(accent.opacity(0.22))
                        .border_1()
                        .border_color(accent.opacity(0.32)),
                )
            })
            .children(lane.days.iter().enumerate().map(|(day_ix, (d, s))| {
                let diameter = 0.28 + 0.4 * (*s as f32 / most as f32).clamp(0., 1.).sqrt();
                let tip: SharedString =
                    format!("{title}\n{} · {}", text::long_date(*d), text::duration(*s)).into();
                dot(diameter, c.primary)
                    .id(ElementId::Name(format!("journey-dot-{n}-{day_ix}").into()))
                    .absolute()
                    .left(relative(pos_of(*d)))
                    .top(rems(1.0 - diameter / 2.))
                    .ml(rems(-diameter / 2.))
                    .border_1()
                    .border_color(c.bg.opacity(0.75))
                    .tooltip(text_tip(tip))
            }))
            .children(end_markers);

        let (outcome_text, outcome_color, outcome_mono) = if lane.beaten.is_some() {
            let label = lane.days_to_beat.map_or_else(
                || t("library.stats.journeys.filter.beaten"),
                |days| {
                    t_args(
                        "library.stats.journeys.days_to_beat_short",
                        &[("days", &days.to_string())],
                    )
                },
            );
            (label, c.success_fg, false)
        } else if lane.abandoned.is_some() {
            (
                t("library.stats.journeys.filter.abandoned"),
                c.danger_fg,
                false,
            )
        } else {
            (
                t_args(
                    "library.stats.journeys.pace_short",
                    &[("hours", &format!("{:.1}", lane.hours_per_week))],
                ),
                c.muted,
                true,
            )
        };
        let right_rail = v_flex()
            .w(rems(RIGHT_REM))
            .flex_shrink_0()
            .items_end()
            .gap_0p5()
            .min_w_0()
            .child(
                trunc(text::duration(lane.seconds))
                    .font_family(mono.clone())
                    .text_sm()
                    .font_semibold()
                    .text_right(),
            )
            .child(
                trunc(outcome_text)
                    .text_xs()
                    .text_color(outcome_color)
                    .when(!outcome_mono, |d| d.font_medium())
                    .when(outcome_mono, |d| d.font_family(mono)),
            );

        let lane_id = lane.id.clone();
        board_slice(cx)
            .py(rems(0.25))
            .child(
                surface_inset(cx)
                    .id(("journey-lane", n))
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(rems(LANE_REM - 0.5))
                    .px_3()
                    .gap_3()
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(row_hover).border_color(border_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_game_sheet(lane_id.clone(), window, cx)
                    }))
                    .child(left_rail)
                    .child(div().flex_1().min_w_0().px_2().child(track_inner))
                    .child(right_rail),
            )
            .into_any_element()
    }
}

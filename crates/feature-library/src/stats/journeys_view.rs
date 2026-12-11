//! The Journeys tab (Less is More Obsidian Tactile UI):
//! compact atmospheric hero strip with two KPI chips, 1-row capsule filter/sort
//! bar, and a unified virtualized tactile journey board (aligned concurrency
//! pip strip, date ticks, recessed clickable game lanes, and legend footer).

use std::ops::Range;
use std::rc::Rc;

use chrono::{Datelike as _, Days, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BoxShadow, Context, Div, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, Size, StatefulInteractiveElement as _, Styled as _,
    Window, div, point, px, relative, rems, size,
};
use irori_ui::components::{CapsuleTab, CapsuleTabs, EmptyState};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible, legible_towards};
use irori_ui::surface::{hairline, hairline_color};

use super::hero::{HERO_REM, big_number, chip, dotted, eyebrow, kpi_chip};
use super::journeys::{Journeys, LaneFilter, LaneSort, position, ticks};
use super::period::{Period, Span};
use super::{StatsView, text};

const PAD_REM: f32 = 1.5;
const HERO_GAP_REM: f32 = 1.25;
const CONTROLS_REM: f32 = 3.5;
const BOARD_HEADER_REM: f32 = 6.25;
pub(super) const LANE_REM: f32 = 4.4;
const EMPTY_FILTER_REM: f32 = 5.0;
const BOARD_FOOTER_REM: f32 = 3.1;
pub(super) const LEFT_REM: f32 = 13.5;
pub(super) const RIGHT_REM: f32 = 8.5;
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

/// Start, midpoint, and end date ticks along the normalized `[0, 1]` day axis.
fn axis_ticks(period: &Period, today: NaiveDate) -> Vec<(f32, SharedString)> {
    let end = period.end(today);
    let total_days = (end - period.start).num_days().max(1);
    if total_days <= 45 {
        let last_day = (end - Days::new(1)).max(period.start);
        let span = (last_day - period.start).num_days().max(0);
        let fracs: &[f32] = match span {
            0 => &[0.0],
            1..=3 => &[0.0, 1.0],
            4..=10 => &[0.0, 0.5, 1.0],
            _ => &[0.0, 0.25, 0.5, 0.75, 1.0],
        };
        let mut out = Vec::with_capacity(fracs.len());
        let mut prev_day = None;
        for &frac in fracs {
            let offset = (span as f32 * frac).round().max(0.) as u64;
            let day = (period.start + Days::new(offset)).min(last_day);
            if prev_day == Some(day) {
                continue;
            }
            prev_day = Some(day);
            let pos = if frac >= 1.0 {
                1.0
            } else {
                position(period, day, today)
            };
            out.push((pos, text::short_date(day)));
        }
        return out;
    }
    let raw = ticks(period, today);
    let years = end.year() - period.start.year();
    let step = if raw.len() > 12 {
        raw.len().div_ceil(10)
    } else {
        1
    };
    raw.into_iter()
        .enumerate()
        .filter(|(ix, _)| ix % step == 0)
        .map(|(_, d)| {
            let label = if years > 2 {
                d.year().to_string().into()
            } else {
                text::month_short(d)
            };
            (position(period, d, today), label)
        })
        .collect()
}

/// Seamless outer panel frame slice spanning virtualized board rows.
pub(super) fn board_slice(cx: &App) -> Div {
    div()
        .w_full()
        .h_full()
        .px_4()
        .border_l_1()
        .border_r_1()
        .border_color(hairline_color(cx))
        .bg(cx.theme().secondary)
}

/// Faint vertical tick guide lines shared by the concurrency strip and every lane.
pub(super) fn tick_guides(
    ticks_list: &[(f32, SharedString)],
    color: Hsla,
) -> impl Iterator<Item = Div> + '_ {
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

    /// The Journeys tab beneath the pinned Activity hub header.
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
                .child(div().flex_1().flex().items_center().justify_center().child(
                    EmptyState::new(IconName::Route, t("library.stats.journeys.empty.title")),
                ))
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

        let theme = cx.theme();
        let (primary, muted, secondary) = (theme.primary, theme.muted_foreground, theme.secondary);
        let success = legible(theme.success, &[secondary], TEXT_CONTRAST, cx);

        let beaten = j.lanes.iter().filter(|l| l.beaten.is_some()).count();
        let ongoing = j.lanes.iter().filter(|l| l.ongoing).count();
        let abandoned = j.lanes.iter().filter(|l| l.abandoned.is_some()).count();
        let started = j.lanes.iter().filter(|l| l.started_here).count();

        let eyebrow_row = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(eyebrow(
                t_args(
                    "library.stats.journeys.eyebrow",
                    &[("period", &text::period(&j.period))],
                ),
                cx,
            ))
            .when(self.period().span == Span::Week, |row| {
                row.child(chip(
                    Some((IconName::CalendarDays, muted)),
                    t("library.stats.journeys.week_as_month"),
                    muted,
                ))
            });

        let mut facts = Vec::new();
        if !j.lanes.is_empty() {
            facts.push(t_args(
                "library.stats.journeys.ongoing",
                &[("count", &ongoing.to_string())],
            ));
            if abandoned > 0 {
                facts.push(text::count(
                    "library.stats.backlog.abandoned_one",
                    "library.stats.backlog.abandoned_other",
                    abandoned as u64,
                ));
            }
            facts.push(t_args(
                "library.stats.journeys.started",
                &[("count", &started.to_string())],
            ));
        }

        let word = text::count_word(
            "library.stats.journeys.word_one",
            "library.stats.journeys.word_other",
            j.lanes.len() as u64,
        );
        let headline = v_flex()
            .gap_1p5()
            .min_w_0()
            .child(eyebrow_row)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2p5()
                    .child(big_number(j.lanes.len().to_string().into()))
                    .child(div().text_sm().font_medium().text_color(muted).child(word))
                    .when(beaten > 0, |row| {
                        row.child(chip(
                            Some((IconName::Check, success)),
                            t_args(
                                "library.stats.journeys.beaten",
                                &[("count", &beaten.to_string())],
                            ),
                            success,
                        ))
                    }),
            )
            .when(!facts.is_empty(), |col| {
                col.child(
                    h_flex()
                        .flex_wrap()
                        .gap_x_2()
                        .gap_y_1()
                        .items_center()
                        .text_xs()
                        .text_color(muted)
                        .children(dotted(facts, muted)),
                )
            })
            .into_any_element();

        let avg_pace = if j.lanes.is_empty() {
            0.0
        } else {
            j.lanes.iter().map(|l| l.hours_per_week).sum::<f32>() / j.lanes.len() as f32
        };
        let pace_val = t_args(
            "library.stats.journeys.pace_short",
            &[("hours", &format!("{avg_pace:.1}"))],
        );
        let kpis = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(kpi_chip(
                Some((IconName::Layers, primary)),
                t("library.stats.journeys.kpi.peak_at_once"),
                j.most_at_once.to_string().into(),
                cx,
            ))
            .child(kpi_chip(
                Some((IconName::Gauge, muted)),
                t("library.stats.journeys.kpi.avg_pace"),
                pace_val,
                cx,
            ))
            .into_any_element();

        self.render_hero(art, headline, Some(kpis), window, cx)
    }

    fn render_journey_controls(&self, j: &Journeys, cx: &mut Context<Self>) -> AnyElement {
        let filter_ix = LaneFilter::ALL
            .iter()
            .position(|f| *f == self.lane_filter)
            .unwrap_or(0);
        let filters =
            CapsuleTabs::new("journeys-filter")
                .selected_index(filter_ix)
                .children(LaneFilter::ALL.into_iter().map(|f| {
                    CapsuleTab::new(filter_label(f)).badge(filter_count(j, f).to_string())
                }))
                .on_click(cx.listener(|this, ix: &usize, _, cx| {
                    if let Some(&f) = LaneFilter::ALL.get(*ix) {
                        this.lane_filter = f;
                        cx.notify();
                    }
                }));

        let sort_ix = LaneSort::ALL
            .iter()
            .position(|s| *s == self.lane_sort)
            .unwrap_or(0);
        let sorts = CapsuleTabs::new("journeys-sort")
            .selected_index(sort_ix)
            .children(
                LaneSort::ALL
                    .into_iter()
                    .map(|s| CapsuleTab::new(sort_label(s))),
            )
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                if let Some(&s) = LaneSort::ALL.get(*ix) {
                    this.lane_sort = s;
                    cx.notify();
                }
            }));

        h_flex()
            .w_full()
            .h_full()
            .pb_3()
            .flex_wrap()
            .justify_between()
            .items_center()
            .gap_3()
            .child(filters)
            .child(sorts)
            .into_any_element()
    }
}

/// Top of the unified Tactile Journey Board: aligned concurrency pip strip,
/// start/midpoint/end date ticks, and hairline divider.
fn render_board_header(
    j: &Journeys,
    ticks_list: &[(f32, SharedString)],
    today: NaiveDate,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (primary, muted, border) = (theme.primary, theme.muted_foreground, hairline_color(cx));
    let mono = theme.mono_font_family.clone();
    let pip_glow = vec![BoxShadow {
        color: primary.opacity(0.45),
        offset: point(px(0.), px(0.)),
        blur_radius: px(4.),
        spread_radius: px(0.),
        inset: false,
    }];

    let concurrency_grid = div().flex_1().min_w_0().px_2().child(
        div()
            .relative()
            .w_full()
            .h(rems(2.4))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(1.))
                    .bg(border),
            )
            .children(tick_guides(ticks_list, border.opacity(0.5)))
            .children(j.at_once.iter().enumerate().map(|(ix, (day, count))| {
                let shown_pips = (*count).min(MAX_CONCURRENCY_PIPS);
                let tip: SharedString = format!(
                    "{} · {}",
                    text::long_date(*day),
                    text::count(
                        "library.stats.library.games_one",
                        "library.stats.library.games_other",
                        *count as u64,
                    )
                )
                .into();
                let glow = pip_glow.clone();
                v_flex()
                    .id(("journey-at-once", ix))
                    .absolute()
                    .bottom_0()
                    .left(relative(position(&j.period, *day, today)))
                    .ml(px(-4.))
                    .w(px(8.))
                    .h_full()
                    .pb(px(3.))
                    .justify_end()
                    .items_center()
                    .gap(px(2.))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .children((0..shown_pips).rev().map(move |level| {
                        let alpha = if shown_pips <= 1 {
                            1.0
                        } else {
                            0.55 + 0.45 * (level as f32 / (shown_pips - 1) as f32)
                        };
                        div()
                            .size(px(4.))
                            .rounded_full()
                            .bg(primary.opacity(alpha))
                            .when(level + 1 == shown_pips, |p| p.shadow(glow.clone()))
                    }))
            })),
    );

    let concurrency_row = h_flex()
        .w_full()
        .px_3()
        .gap_3()
        .items_center()
        .h(rems(2.6))
        .child(
            v_flex()
                .w(rems(LEFT_REM))
                .flex_shrink_0()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .child(t("library.stats.journeys.games_at_once")),
                )
                .child(div().text_xs().text_color(muted).truncate().child(t_args(
                    "library.stats.journeys.most_at_once",
                    &[("count", &j.most_at_once.to_string())],
                ))),
        )
        .child(concurrency_grid)
        .child(
            div()
                .w(rems(RIGHT_REM))
                .flex_shrink_0()
                .text_xs()
                .font_medium()
                .text_color(muted)
                .text_right()
                .truncate()
                .child(t("library.stats.journeys.col_outcome")),
        );

    let ticks_row =
        h_flex()
            .w_full()
            .px_3()
            .gap_3()
            .items_center()
            .h(rems(1.25))
            .child(div().w(rems(LEFT_REM)).flex_shrink_0())
            .child(
                div().flex_1().min_w_0().px_2().child(
                    div()
                        .relative()
                        .w_full()
                        .h(rems(1.1))
                        .children(ticks_list.iter().map(|(pos, label)| {
                            let el = div()
                                .absolute()
                                .top_0()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(muted)
                                .child(label.clone());
                            if *pos <= 0.04 {
                                el.left_0()
                            } else if *pos >= 0.92 {
                                el.right_0()
                            } else {
                                el.left(relative(*pos)).ml(rems(-1.1))
                            }
                        })),
                ),
            )
            .child(div().w(rems(RIGHT_REM)).flex_shrink_0());

    board_slice(cx)
        .flex()
        .flex_col()
        .rounded_t(theme.radius_lg)
        .border_t_1()
        .pt_3()
        .pb_2()
        .justify_between()
        .child(
            v_flex()
                .w_full()
                .gap_1()
                .child(concurrency_row)
                .child(ticks_row),
        )
        .child(hairline(cx))
        .into_any_element()
}

/// Shown inside the board when the active filter matches zero lanes.
fn render_empty_filter(cx: &App) -> AnyElement {
    board_slice(cx)
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(t("library.stats.journeys.filter_empty"))
        .into_any_element()
}

/// Bottom of the unified Tactile Journey Board: hairline + compact legend.
fn render_board_footer(cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (primary, success, danger, muted) = (
        theme.primary,
        theme.success,
        theme.danger,
        theme.muted_foreground,
    );
    let mini_badge = |fill: Hsla, icon: IconName| {
        let ink = legible_towards(gpui_kit::white(), &[fill], ICON_CONTRAST, gpui_kit::black());
        div()
            .size(px(14.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(fill)
            .child(Icon::new(icon).size(px(8.)).text_color(ink))
            .into_any_element()
    };
    let legend_item = |glyph: AnyElement, label: SharedString| {
        h_flex().items_center().gap_1p5().child(glyph).child(label)
    };

    board_slice(cx)
        .flex()
        .flex_col()
        .rounded_b(theme.radius_lg)
        .border_b_1()
        .pt_2()
        .pb_3()
        .gap_2()
        .child(hairline(cx))
        .child(
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_x_4()
                .gap_y_1()
                .px_3()
                .text_xs()
                .text_color(muted)
                .child(legend_item(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(div().size(px(5.)).rounded_full().bg(primary.opacity(0.65)))
                        .child(div().size(px(9.)).rounded_full().bg(primary))
                        .into_any_element(),
                    t("library.stats.journeys.legend.dot_size"),
                ))
                .child(legend_item(
                    mini_badge(success, IconName::Check),
                    t("library.stats.journeys.filter.beaten"),
                ))
                .child(legend_item(
                    mini_badge(danger, IconName::X),
                    t("library.stats.journeys.filter.abandoned"),
                ))
                .child(legend_item(
                    Icon::new(IconName::ArrowLeft)
                        .xsmall()
                        .text_color(muted)
                        .into_any_element(),
                    t("library.stats.journeys.legend.started_before"),
                )),
        )
        .into_any_element()
}

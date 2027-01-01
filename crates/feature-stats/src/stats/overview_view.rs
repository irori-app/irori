//! Overview tab: compact hero strip, Playtime rhythm / 365-day Hearth Heatmap,
//! Pulse & milestones, Most played podium, and Achievements showcase.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    linear_color_stop, linear_gradient, relative, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::LibrarySnapshot;
use irori_ui::UiColors;
use irori_ui::components::{CapsuleTab, Pill, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, caption, panel};
use irori_ui::surface::{hairline, hover_wash};

use super::discoveries::Discoveries;
use super::hero::{
    abs_fill, between, capsule_tabs, chip, col_grow, cover_backdrop, cover_thumb, dot, flex_center,
    game_title, h_line, hairline_btn, inset_row, label_stack, mono_xs, progress_bar, row_mid,
    section_header, sm, text_tip, trunc, wrap_row, xs,
};
use super::overview::{Chart, Overview, PeriodGame};
use super::overview_pulse::finding_sentence;
use super::period::{Period, Span, Unit};
use super::{StatsView, text};

const CHART_REM: f32 = 11.5;
const TOP_GAMES: usize = 12;
const TOP_COLLAPSED: usize = 6;

impl StatsView {
    pub(super) fn render_overview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(o) = self.overview.clone() else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let library = models(cx).library.read(cx).snapshot.clone();
        let top = o.games.iter().find_map(|g| library.get(&g.id).cloned());
        let headline = self.render_overview_headline(
            top.as_ref().map(|g| g.title.as_str()),
            self.cached_period_achievements_summary(),
            cx,
        );
        let copy_btn = hairline_btn(
            "stats-copy-summary",
            IconName::Copy,
            t("library.stats.discoveries.copy"),
            Some(c.bg.opacity(0.68)),
            cx,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            let Some(o) = this.overview.as_ref() else {
                return;
            };
            let library = models(cx).library.read(cx).snapshot.clone();
            let summary_text = period_summary(o, this.discoveries.as_deref(), &library);
            cx.write_to_clipboard(ClipboardItem::new_string(summary_text));
            window.push_notification(
                Notification::success(t("library.stats.discoveries.copied")),
                cx,
            );
        }))
        .into_any_element();
        let art = top.as_ref().and_then(|g| g.hero_art()).map(str::to_owned);
        let hero = self.render_hero(
            art,
            headline,
            Some(self.render_overview_kpis(Some(copy_btn), cx)),
            window,
            cx,
        );
        let bento_row_1 = h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap_4()
            .child(self.render_rhythm_card(&o, &library, cx))
            .child(self.render_pulse_card(&o, &library, cx));
        use irori_ui::pack_theme::{scene, scenes::Dashboard};
        let plan = Dashboard::resolve(
            scene::desktop("desktop.stats", cx),
            scene::facts(window),
            scene::safety(window, cx),
            false,
            1.25,
        );
        let accent = cx.theme().primary;
        let hero = scene::animate(
            hero.into_any_element(),
            "stats-overview",
            plan.summary,
            accent,
            true,
        );
        let bento_row_1 = scene::animate(
            bento_row_1.into_any_element(),
            "stats-rhythm",
            plan.rows,
            accent,
            true,
        );
        let pair = irori_ui::components::panels::panel_pair(
            plan.rows_first,
            plan.gap,
            plan.split.unwrap_or(false),
            hero,
            bento_row_1,
        );
        v_flex()
            .gap(rems(plan.gap))
            .child(pair)
            .when(!o.games.is_empty(), |d| {
                d.child(self.render_top_games(&o, &library, window, cx))
            })
            .child(self.render_achievements_section(&library, window, cx))
            .into_any_element()
    }

    fn render_rhythm_card(
        &self,
        o: &Overview,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let colors = series_colors(&o.chart, cx);
        let names: Vec<SharedString> = o
            .chart
            .series
            .iter()
            .map(|id| {
                id.as_ref().map_or_else(
                    || t("library.stats.chart.other_games"),
                    |id| game_title(id, library),
                )
            })
            .collect();
        let heatmap_data = self
            .overview_heatmap
            .then_some(self.overview_heatmap_data.as_deref())
            .flatten();
        let peak = if let Some(hm) = &heatmap_data {
            hm.busiest_day
                .map(|(day, s)| ("library.stats.chart.busiest_day", text::short_date(day), s))
        } else {
            o.busiest().map(|(start, s)| {
                let key = match o.chart.unit {
                    Unit::Day => "library.stats.chart.busiest_day",
                    Unit::Month => "library.stats.chart.busiest_month",
                    Unit::Year => "library.stats.chart.busiest_year",
                };
                (key, text::bar_name(o.chart.unit, start), s)
            })
        };
        let peak_badge = peak.map(|(key, when, seconds)| {
            chip(
                Some(IconName::Flame),
                t_args(
                    key,
                    &[("when", &when), ("duration", &text::duration(seconds))],
                ),
                c.primary,
            )
        });
        let month_manual_badge = (heatmap_data.is_none() && o.month_only_seconds > 0).then(|| {
            chip(
                Some(IconName::CalendarDays),
                t_args(
                    "library.stats.chart.month_manual_note",
                    &[("duration", &text::duration(o.month_only_seconds))],
                ),
                c.muted,
            )
        });
        let body =
            if let Some(hm) = &heatmap_data {
                self.render_year_heatmap_body(hm, library, cx)
            } else {
                let highlight = self
                    .overview_highlight
                    .filter(|ix| *ix < o.chart.series.len());
                let plot_el = if o.chart.bars.iter().any(|b| b.total() > 0) {
                    self.render_overview_plot(o, &colors, &names, highlight, cx)
                } else {
                    flex_center()
                        .h(rems(CHART_REM))
                        .w_full()
                        .child(sm(t("library.stats.chart.empty"), c.muted))
                        .into_any_element()
                };
                let hover = hover_wash(cx);
                let legend = h_flex().flex_wrap().gap_1p5().children(
                    names
                        .iter()
                        .zip(&colors)
                        .enumerate()
                        .map(|(ix, (n, &color))| {
                            let selected = highlight == Some(ix);
                            row_mid(0.375)
                                .id(ElementId::Name(format!("stats-legend-{ix}").into()))
                                .keyboard_focusable(cx)
                                .cursor_pointer()
                                .min_w_0()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .border_1()
                                .text_xs()
                                .map(|d| {
                                    if selected {
                                        d.bg(color.opacity(0.16))
                                            .border_color(color.opacity(0.38))
                                            .text_color(c.fg)
                                            .font_semibold()
                                    } else {
                                        d.border_color(c.hairline)
                                            .text_color(c.muted)
                                            .hover(move |s| s.bg(hover).text_color(c.fg))
                                    }
                                })
                                .when(highlight.is_some() && !selected, |d| d.opacity(0.45))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.overview_highlight =
                                        (this.overview_highlight != Some(ix)).then_some(ix);
                                    cx.notify();
                                }))
                                .child(dot(0.5, color))
                                .child(trunc(n.clone()).max_w(rems(11.)))
                        }),
                );
                let since = self
                    .history
                    .as_ref()
                    .and_then(|h| h.first_day())
                    .filter(|f| o.period.span == Span::All || *f > o.period.start);
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(plot_el)
                    .when(!o.chart.series.is_empty(), |d| d.child(legend))
                    .when_some(since, |d, first| {
                        d.child(xs(
                            t_args(
                                "library.stats.recorded_since",
                                &[("date", &text::month_year(first))],
                            ),
                            c.muted,
                        ))
                    })
                    .into_any_element()
            };
        let toggle = capsule_tabs(
            "stats-rhythm",
            vec![
                (
                    CapsuleTab::new(t("library.stats.overview.view_bars"))
                        .icon(IconName::ChartColumn)
                        .debug_selector("stats-rhythm-bars"),
                    false,
                ),
                (
                    CapsuleTab::new(t("library.stats.overview.view_heatmap"))
                        .icon(IconName::Grid3x3)
                        .debug_selector("stats-rhythm-heatmap"),
                    true,
                ),
            ],
            self.overview_heatmap,
            false,
            cx,
            |this, to_hm, cx| {
                if this.overview_heatmap != to_hm {
                    this.overview_heatmap = to_hm;
                    let snapshot = models(cx).library.read(cx).snapshot.clone();
                    this.recompute_overview_heatmap(&snapshot, Self::today());
                    cx.notify();
                }
            },
        );
        panel(cx)
            .flex_grow(7.)
            .flex_basis(relative(0.))
            .min_w(rems(22.))
            .gap_4()
            .child(
                between(
                    wrap_row(0.5)
                        .child(caption(t("library.stats.overview.rhythm"), cx))
                        .children(peak_badge)
                        .children(month_manual_badge),
                    toggle,
                )
                .flex_wrap(),
            )
            .child(body)
            .into_any_element()
    }
}

fn series_colors(chart: &Chart, cx: &App) -> Vec<Hsla> {
    let t = cx.theme();
    let palette = [t.chart_1, t.chart_2, t.chart_3, t.chart_4, t.chart_5];
    chart
        .series
        .iter()
        .enumerate()
        .map(|(ix, id)| {
            id.as_ref().map_or_else(
                || t.muted_foreground.opacity(0.35),
                |_| palette[ix % palette.len()],
            )
        })
        .collect()
}

fn game_bar_color(chart: &Chart, colors: &[Hsla], id: &GameId, fallback: Hsla) -> Hsla {
    chart
        .series
        .iter()
        .position(|s| s.as_ref() == Some(id))
        .and_then(|ix| colors.get(ix).copied())
        .unwrap_or(fallback)
}

fn axis_top(hours: f64) -> f64 {
    let steps = [0.5, 1., 2., 3., 4., 6., 8., 10., 12., 16., 20., 24.];
    if let Some(&step) = steps.iter().find(|s| **s >= hours) {
        return step;
    }
    let magnitude = 10f64.powf(hours.log10().floor());
    (hours / magnitude).ceil() * magnitude
}

impl StatsView {
    fn render_overview_plot(
        &self,
        o: &Overview,
        colors: &[Hsla],
        names: &[SharedString],
        highlight: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let max = o.chart.bars.iter().map(|b| b.total()).max().unwrap_or(0);
        let top = axis_top(max as f64 / 3600.);
        let today = chrono::Local::now().date_naive();
        let unit = o.chart.unit;
        let ticks = [1.0f32, 0.5, 0.];
        let axis = div()
            .relative()
            .w(rems(2.75))
            .h(rems(CHART_REM))
            .flex_shrink_0()
            .children(ticks.iter().map(|f| {
                xs(text::hours_tick(top * f64::from(*f)), c.muted)
                    .absolute()
                    .right_2()
                    .top(relative(1. - f))
                    .mt(rems(-0.45))
            }));
        let bars = o.chart.bars.iter().enumerate().map(|(ix, bar)| {
            let total = bar.total();
            let height = (total as f64 / 3600. / top).clamp(0., 1.) as f32;
            let mut tip = vec![format!(
                "{} · {}",
                text::bar_name(unit, bar.start),
                text::duration(total)
            )];
            for (&part, name) in bar.parts.iter().zip(names).filter(|(p, _)| **p > 0) {
                tip.push(format!("{name}: {}", text::duration(part)));
            }
            let drill_target = (total > 0)
                .then_some(match unit {
                    Unit::Month => Some(Span::Month),
                    Unit::Year => Some(Span::Year),
                    Unit::Day => None,
                })
                .flatten()
                .map(|span| (span, Period::containing(span, bar.start, None)));
            let stack = v_flex()
                .w_full()
                .max_w(rems(2.25))
                .h(relative(height))
                .when(total > 0, |d| d.min_h(rems(0.125)))
                .rounded_t(rems(0.17))
                .overflow_hidden()
                .children(
                    bar.parts
                        .iter()
                        .zip(colors)
                        .enumerate()
                        .rev()
                        .filter(|(_, (p, _))| **p > 0)
                        .map(|(series_ix, (&part, &color))| {
                            let fill = if highlight.is_some_and(|sel| sel != series_ix) {
                                color.opacity(0.18)
                            } else {
                                color
                            };
                            div()
                                .w_full()
                                .h(relative(part as f32 / total.max(1) as f32))
                                .bg(fill)
                        }),
                );
            v_flex()
                .id(ElementId::Name(format!("stats-bar-{ix}").into()))
                .flex_1()
                .min_w_0()
                .h_full()
                .justify_end()
                .items_center()
                .when_some(drill_target, |d, (span, period)| {
                    d.cursor_pointer().on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.focus_period(span, period, false, cx)
                        }),
                    )
                })
                .when(total > 0, |d| d.tooltip(text_tip(tip.join("\n").into())))
                .child(stack)
        });
        let labels = o.chart.bars.iter().map(|bar| {
            let is_today = unit == Unit::Day && bar.start == today;
            xs(
                text::bar_label(unit, bar.start, o.period.span),
                if is_today { c.fg } else { c.muted },
            )
            .flex_1()
            .min_w_0()
            .text_center()
            .overflow_hidden()
            .when(is_today, |d| d.font_bold())
        });
        let gridlines = ticks
            .iter()
            .map(|f| h_line(c.hairline).top(relative(1. - f)));
        h_flex()
            .w_full()
            .items_start()
            .child(axis)
            .child(
                col_grow(0.375)
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(rems(CHART_REM))
                            .children(gridlines)
                            .child(h_flex().size_full().gap(rems(0.17)).children(bars)),
                    )
                    .child(h_flex().w_full().gap(rems(0.17)).children(labels)),
            )
            .into_any_element()
    }
}

fn period_summary(
    o: &Overview,
    discoveries: Option<&Discoveries>,
    library: &LibrarySnapshot,
) -> String {
    let mut lines = vec![
        t_args(
            "library.stats.discoveries.summary",
            &[
                ("period", &text::period(&o.period)),
                ("time", &text::duration(o.seconds)),
                ("days", &o.days_played.to_string()),
                ("games", &o.games.len().to_string()),
            ],
        )
        .to_string(),
    ];
    if let Some(top) = o.games.first() {
        lines.push(
            t_args(
                "library.stats.discoveries.summary_top",
                &[
                    ("title", &game_title(&top.id, library)),
                    ("time", &text::duration(top.seconds)),
                ],
            )
            .to_string(),
        );
    }
    if let Some(d) = discoveries {
        for scored in d.findings.iter().take(3) {
            lines.push(format!("• {}", finding_sentence(&scored.finding, library)));
        }
    }
    lines.join("\n")
}

impl StatsView {
    fn render_top_games(
        &self,
        o: &Overview,
        library: &LibrarySnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let top_games: Vec<(&PeriodGame, Arc<GameInfo>)> = o
            .games
            .iter()
            .filter_map(|g| Some((g, library.get(&g.id).cloned()?)))
            .take(TOP_GAMES)
            .collect();
        if top_games.is_empty() {
            return div().into_any_element();
        }
        let (colors, total_seconds) = (series_colors(&o.chart, cx), o.seconds.max(1));
        let (extra, expanded) = (
            top_games.len().saturating_sub(TOP_COLLAPSED),
            self.overview_show_all_top,
        );
        let (g0, info0) = &top_games[0];
        let c0 = game_bar_color(&o.chart, &colors, &g0.id, cx.theme().primary);
        let spotlight = self.render_spotlight_card(g0, info0, total_seconds, c0, window, cx);
        let shelf: Vec<AnyElement> = top_games
            .iter()
            .enumerate()
            .skip(1)
            .take(TOP_COLLAPSED - 1)
            .map(|(ix, (g, info))| {
                let col = game_bar_color(&o.chart, &colors, &g.id, cx.theme().chart_2);
                self.render_ranked_tile(ix + 1, g, info, total_seconds, col, cx)
            })
            .collect();
        let more_tiles: Vec<AnyElement> = if expanded && extra > 0 {
            top_games
                .iter()
                .enumerate()
                .skip(TOP_COLLAPSED)
                .map(|(ix, (g, info))| self.render_compact_rank_tile(ix + 1, g, info, cx))
                .collect()
        } else {
            Vec::new()
        };
        let toggle = (extra > 0).then(|| {
            let (icon, label) = if expanded {
                (IconName::ChevronUp, t("library.stats.top.show_less"))
            } else {
                (
                    IconName::ChevronDown,
                    t_args(
                        "library.stats.top.show_more",
                        &[("count", &extra.to_string())],
                    ),
                )
            };
            hairline_btn("stats-top-toggle", icon, label, None, cx)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.overview_show_all_top = !this.overview_show_all_top;
                    cx.notify();
                }))
                .into_any_element()
        });
        panel(cx)
            .gap_4()
            .child(section_header(t("library.stats.top.title"), toggle))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_3()
                    .child(spotlight)
                    .when(!shelf.is_empty(), |row| {
                        row.child(
                            h_flex()
                                .flex_grow(3.)
                                .flex_basis(rems(32.))
                                .flex_wrap()
                                .items_stretch()
                                .gap_3()
                                .children(shelf),
                        )
                    }),
            )
            .when(!more_tiles.is_empty(), |col| {
                col.child(hairline(cx))
                    .child(h_flex().w_full().flex_wrap().gap_2p5().children(more_tiles))
            })
            .into_any_element()
    }

    fn render_spotlight_card(
        &self,
        g: &PeriodGame,
        info: &Arc<GameInfo>,
        total_seconds: u64,
        bar_color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art_url = info.hero_art().or_else(|| info.cover_art());
        let ambient = art_url.and_then(|url| irori_ui::art::ambient(url, cx));
        let wash = ambient
            .is_none()
            .then(|| art_url.and_then(|u| art_img(u, physical_width(rems(18.), window), false, cx)))
            .flatten();
        let (theme, c, hover) = (cx.theme(), UiColors::of(cx), hover_wash(cx));
        let share = (g.seconds as f32 / total_seconds as f32).clamp(0., 1.);
        let share_pct = format!("{}%", (share * 100.).round() as u32);
        let detail = if g.sessions > 0 {
            format!(
                "{} · {}",
                text::duration(g.seconds),
                text::count(
                    "library.stats.sessions_one",
                    "library.stats.sessions_other",
                    g.sessions as u64
                )
            )
        } else {
            text::duration(g.seconds).to_string()
        };
        let scrim = linear_gradient(
            90.,
            linear_color_stop(c.secondary.opacity(0.88), 0.),
            linear_color_stop(c.secondary.opacity(0.68), 1.),
        );
        let id = g.id.clone();
        div()
            .id(ElementId::Name(format!("stats-top:{}", g.id.key()).into()))
            .keyboard_focusable(cx)
            .relative()
            .flex_grow(1.5)
            .flex_basis(rems(18.))
            .min_w(rems(16.))
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .bg(c
                .muted_bg
                .opacity(if theme.mode.is_dark() { 0.45 } else { 0.6 }))
            .border_1()
            .border_color(c.warning.opacity(0.32))
            .cursor_pointer()
            .hover(move |s| s.border_color(c.warning.opacity(0.55)).bg(hover))
            .on_click(
                cx.listener(move |this, _, window, cx| {
                    this.open_game_sheet(id.clone(), window, cx)
                }),
            )
            .when_some(ambient, |d, a| {
                d.child(cover_backdrop(gpui_kit::img(a.backdrop), 0.32))
            })
            .when_some(wash, |d, img| d.child(cover_backdrop(img, 0.20)))
            .child(abs_fill().bg(scrim))
            .child(
                row_mid(0.875)
                    .relative()
                    .size_full()
                    .p_3p5()
                    .child(cover_thumb(info, 5.5, 6.))
                    .child(
                        col_grow(0.5)
                            .child(
                                wrap_row(0.375)
                                    .child(chip(Some(IconName::Crown), "#1".into(), c.warning))
                                    .child(Pill::neutral(share_pct.into()).mono())
                                    .when(g.new, |r| {
                                        r.child(chip(None, t("library.stats.top.new"), c.info))
                                    }),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_bold()
                                    .line_clamp(2)
                                    .child(info.title.clone()),
                            )
                            .child(mono_xs(detail, c.muted, cx).truncate())
                            .child(progress_bar(
                                share,
                                0.28,
                                0.03,
                                bar_color,
                                c.bg.opacity(0.6),
                            )),
                    ),
            )
            .into_any_element()
    }

    fn render_ranked_tile(
        &self,
        rank: usize,
        g: &PeriodGame,
        info: &Arc<GameInfo>,
        total_seconds: u64,
        bar_color: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let share = (g.seconds as f32 / total_seconds as f32).clamp(0., 1.);
        inset_row(
            ElementId::Name(format!("stats-top:{}", g.id.key()).into()),
            g.id.clone(),
            None,
            cx,
        )
        .flex_1()
        .min_w(rems(14.))
        .p_2p5()
        .gap_3()
        .child(cover_thumb(info, 3.25, 5.))
        .child(
            col_grow(0.375)
                .child(between(
                    row_mid(0.375)
                        .child(Pill::neutral(format!("#{rank}").into()).mono())
                        .when(g.new, |r| {
                            r.child(chip(None, t("library.stats.top.new"), c.info))
                        }),
                    mono_xs(format!("{}%", (share * 100.).round() as u32), c.muted, cx)
                        .flex_shrink_0(),
                ))
                .child(trunc(info.title.clone()).text_sm().font_semibold())
                .child(mono_xs(text::duration(g.seconds), c.muted, cx).truncate())
                .child(progress_bar(
                    share,
                    0.22,
                    0.03,
                    bar_color,
                    c.bg.opacity(0.6),
                )),
        )
        .into_any_element()
    }

    fn render_compact_rank_tile(
        &self,
        rank: usize,
        g: &PeriodGame,
        info: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        inset_row(
            ElementId::Name(format!("stats-top:{}", g.id.key()).into()),
            g.id.clone(),
            None,
            cx,
        )
        .flex_1()
        .min_w(rems(12.5))
        .px_2p5()
        .py_2()
        .gap_2p5()
        .child(
            mono_xs(format!("#{rank}"), c.muted, cx)
                .w(rems(1.6))
                .flex_shrink_0()
                .font_bold(),
        )
        .child(cover_thumb(info, 1.9, 4.))
        .child(label_stack(
            trunc(info.title.clone()).text_xs().font_semibold(),
            Some(
                mono_xs(text::duration(g.seconds), c.muted, cx)
                    .truncate()
                    .into_any_element(),
            ),
        ))
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::axis_top;

    #[test]
    fn axis_tops_are_round() {
        assert_eq!(axis_top(0.2), 0.5);
        assert_eq!(axis_top(4.7), 6.);
        assert_eq!(axis_top(30.), 30.);
        assert_eq!(axis_top(31.), 40.);
        assert_eq!(axis_top(490.), 500.);
    }
}

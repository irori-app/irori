//! The Overview tab of the Activity page: compact atmospheric hero strip with
//! KPIs & clipboard summary, Bento Row 1 (Playtime rhythm stacked bars / 365-day
//! Hearth Heatmap + Pulse & next milestones), Bento Row 2 (Most played podium +
//! ranked cover shelf with `#7..#12` expansion), and Bento Row 3 (Achievements
//! Showcase).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px, relative, rems,
};
use irori_core::GameId;
use irori_services::LibrarySnapshot;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, caption, legible, panel};
use irori_ui::surface::{hairline_color, hover_wash};

use super::discoveries::Discoveries;
use super::heatmap_view;
use super::hero::chip;
use super::overview::{Chart, Overview};
use super::overview_pulse::{finding_sentence, game_title};
use super::period::{Period, Span, Unit};
use super::{StatsView, text};

const CHART_REM: f32 = 11.5;

impl StatsView {
    pub(super) fn render_overview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(o) = self.overview.clone() else {
            return div().into_any_element();
        };
        let library = models(cx).library.read(cx).snapshot.clone();
        let top = o.games.iter().find_map(|g| library.get(&g.id).cloned());
        let headline = self.render_overview_headline(
            top.as_ref().map(|g| g.title.as_str()),
            self.period_achievements_summary(o.period, &library),
            cx,
        );
        let summary_text = period_summary(&o, self.discoveries.as_deref(), &library);
        let copy_btn = Button::new("stats-copy-summary")
            .ghost()
            .small()
            .rounded_full()
            .bg(cx.theme().background.opacity(0.68))
            .border_1()
            .border_color(hairline_color(cx))
            .icon(Icon::new(IconName::Copy))
            .label(t("library.stats.discoveries.copy"))
            .on_click(move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(summary_text.clone()));
                window.push_notification(
                    Notification::success(t("library.stats.discoveries.copied")),
                    cx,
                );
            })
            .into_any_element();
        let aside = self.render_overview_kpis(Some(copy_btn), cx);
        let art = top.as_ref().and_then(|g| g.hero_art()).map(str::to_owned);
        let hero = self.render_hero(art, headline, Some(aside), window, cx);
        let bento_row_1 = h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap_4()
            .child(self.render_rhythm_card(&o, &library, cx))
            .child(self.render_pulse_card(&o, &library, cx));
        v_flex()
            .gap_5()
            .child(hero)
            .child(bento_row_1)
            .when(!o.games.is_empty(), |d| {
                d.child(self.render_top_games(&o, &library, window, cx))
            })
            .child(self.render_achievements_section(&library, window, cx))
            .into_any_element()
    }

    /// Bento Row 1 Left: Playtime rhythm (stacked bars or 365-day hearth heatmap).
    fn render_rhythm_card(
        &self,
        o: &Overview,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, fg, primary) = (theme.muted_foreground, theme.foreground, theme.primary);
        let colors = series_colors(&o.chart, cx);
        let names: Vec<SharedString> = o
            .chart
            .series
            .iter()
            .map(|id| match id {
                Some(id) => game_title(id, library).into(),
                None => t("library.stats.chart.other_games"),
            })
            .collect();
        let heatmap_data = if self.overview_heatmap {
            self.history.as_ref().map(|h| {
                heatmap_view::compute(h, self.heatmap_year(), Self::today(), |id| {
                    library.get(id).is_some()
                })
            })
        } else {
            None
        };
        let peak_badge = if let Some(hm) = &heatmap_data {
            hm.busiest_day.map(|(day, seconds)| {
                let label = t_args(
                    "library.stats.chart.busiest_day",
                    &[
                        ("when", &text::short_date(day)),
                        ("duration", &text::duration(seconds)),
                    ],
                );
                chip(Some(IconName::Flame), label, primary, cx)
            })
        } else {
            o.busiest().map(|(start, seconds)| {
                let key = match o.chart.unit {
                    Unit::Day => "library.stats.chart.busiest_day",
                    Unit::Month => "library.stats.chart.busiest_month",
                    Unit::Year => "library.stats.chart.busiest_year",
                };
                let label = t_args(
                    key,
                    &[
                        ("when", &text::bar_name(o.chart.unit, start)),
                        ("duration", &text::duration(seconds)),
                    ],
                );
                chip(Some(IconName::Flame), label, primary, cx)
            })
        };
        let body: AnyElement =
            if let Some(hm) = &heatmap_data {
                self.render_year_heatmap_body(hm, library, cx)
            } else {
                let highlight = self
                    .overview_highlight
                    .filter(|ix| *ix < o.chart.series.len());
                let plot_el = if o.chart.bars.iter().any(|b| b.total() > 0) {
                    self.render_overview_plot(o, &colors, &names, highlight, cx)
                } else {
                    div()
                        .h(rems(CHART_REM))
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(muted)
                        .child(t("library.stats.chart.empty"))
                        .into_any_element()
                };
                let (hover, idle_border) = (hover_wash(cx), hairline_color(cx));
                let legend = h_flex().flex_wrap().gap_1p5().children(
                    names.iter().zip(&colors).enumerate().map(|(ix, (n, c))| {
                        let (selected, dimmed, color) = (
                            highlight == Some(ix),
                            highlight.is_some() && highlight != Some(ix),
                            *c,
                        );
                        h_flex()
                            .id(ElementId::Name(format!("stats-legend-{ix}").into()))
                            .keyboard_focusable(cx)
                            .cursor_pointer()
                            .gap_1p5()
                            .items_center()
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
                                        .text_color(fg)
                                        .font_semibold()
                                } else {
                                    d.border_color(idle_border)
                                        .text_color(muted)
                                        .hover(move |s| s.bg(hover).text_color(fg))
                                }
                            })
                            .when(dimmed, |d| d.opacity(0.45))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.overview_highlight =
                                    (this.overview_highlight != Some(ix)).then_some(ix);
                                cx.notify();
                            }))
                            .child(div().size_2().flex_shrink_0().rounded_full().bg(color))
                            .child(div().max_w(rems(11.)).truncate().child(n.clone()))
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
                        d.child(div().text_xs().text_color(muted).child(t_args(
                            "library.stats.recorded_since",
                            &[("date", &text::month_year(first))],
                        )))
                    })
                    .into_any_element()
            };
        panel(cx)
            .flex_grow(7.)
            .flex_basis(relative(0.))
            .min_w(rems(22.))
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(caption(t("library.stats.overview.rhythm"), cx))
                            .children(peak_badge),
                    )
                    .child(self.render_rhythm_toggle(cx)),
            )
            .child(body)
            .into_any_element()
    }

    fn render_rhythm_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let active_fg = legible(primary, &[theme.secondary, theme.muted], TEXT_CONTRAST, cx);
        let (muted, fg, hover) = (theme.muted_foreground, theme.foreground, hover_wash(cx));
        let track_bg = theme
            .muted
            .opacity(if theme.mode.is_dark() { 0.45 } else { 0.65 });
        let heatmap = self.overview_heatmap;
        let pill = |id: &'static str,
                    icon: IconName,
                    label: SharedString,
                    to_hm: bool,
                    cx: &mut Context<Self>| {
            let active = heatmap == to_hm;
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .keyboard_focusable(cx)
                .cursor_pointer()
                .items_center()
                .gap_1()
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .border_1()
                .text_xs()
                .map(|d| {
                    if active {
                        d.bg(primary.opacity(0.14))
                            .border_color(primary.opacity(0.36))
                            .text_color(active_fg)
                            .font_semibold()
                    } else {
                        d.border_color(gpui_kit::transparent_black())
                            .text_color(muted)
                            .font_medium()
                            .hover(move |s| s.bg(hover).text_color(fg))
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.overview_heatmap != to_hm {
                        this.overview_heatmap = to_hm;
                        cx.notify();
                    }
                }))
                .child(Icon::new(icon).xsmall())
                .child(label)
        };
        h_flex()
            .items_center()
            .gap_0p5()
            .p_0p5()
            .rounded_full()
            .bg(track_bg)
            .border_1()
            .border_color(hairline_color(cx))
            .child(pill(
                "stats-rhythm-bars",
                IconName::ChartColumn,
                t("library.stats.overview.view_bars"),
                false,
                cx,
            ))
            .child(pill(
                "stats-rhythm-heatmap",
                IconName::Grid3x3,
                t("library.stats.overview.view_heatmap"),
                true,
                cx,
            ))
            .into_any_element()
    }
}

pub(super) fn series_colors(chart: &Chart, cx: &App) -> Vec<Hsla> {
    let theme = cx.theme();
    let palette = [
        theme.chart_1,
        theme.chart_2,
        theme.chart_3,
        theme.chart_4,
        theme.chart_5,
    ];
    chart
        .series
        .iter()
        .enumerate()
        .map(|(ix, id)| match id {
            Some(_) => palette[ix % palette.len()],
            None => theme.muted_foreground.opacity(0.35),
        })
        .collect()
}

pub(super) fn game_bar_color(chart: &Chart, colors: &[Hsla], id: &GameId, fallback: Hsla) -> Hsla {
    chart
        .series
        .iter()
        .position(|s| s.as_ref() == Some(id))
        .and_then(|ix| colors.get(ix).copied())
        .unwrap_or(fallback)
}

fn axis_top(hours: f64) -> f64 {
    let steps = [0.5, 1., 2., 3., 4., 6., 8., 10., 12., 16., 20., 24.];
    if let Some(step) = steps.iter().find(|s| **s >= hours) {
        return *step;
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
        let theme = cx.theme();
        let (muted, grid, radius) = (theme.muted_foreground, hairline_color(cx), rems(0.17));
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
                div()
                    .absolute()
                    .right_2()
                    .top(relative(1. - f))
                    .mt(rems(-0.45))
                    .text_xs()
                    .text_color(muted)
                    .child(text::hours_tick(top * f64::from(*f)))
            }));
        let bars = o.chart.bars.iter().enumerate().map(|(ix, bar)| {
            let total = bar.total();
            let height = (total as f64 / 3600. / top).clamp(0., 1.) as f32;
            let mut tip = vec![format!(
                "{} · {}",
                text::bar_name(unit, bar.start),
                text::duration(total)
            )];
            for (part, name) in bar.parts.iter().zip(names) {
                if *part > 0 {
                    tip.push(format!("{name}: {}", text::duration(*part)));
                }
            }
            let tip: SharedString = tip.join("\n").into();
            let drill_target = (total > 0)
                .then(|| match unit {
                    Unit::Month => Some((
                        Span::Month,
                        Period::containing(Span::Month, bar.start, None),
                    )),
                    Unit::Year => {
                        Some((Span::Year, Period::containing(Span::Year, bar.start, None)))
                    }
                    Unit::Day => None,
                })
                .flatten();
            let stack = v_flex()
                .w_full()
                .max_w(rems(2.25))
                .h(relative(height))
                .when(total > 0, |d| d.min_h(rems(0.125)))
                .rounded_t(radius)
                .overflow_hidden()
                .children(
                    bar.parts
                        .iter()
                        .zip(colors)
                        .enumerate()
                        .rev()
                        .filter(|(_, (p, _))| **p > 0)
                        .map(|(series_ix, (part, color))| {
                            let fill = match highlight {
                                Some(sel) if sel != series_ix => color.opacity(0.18),
                                _ => *color,
                            };
                            div()
                                .w_full()
                                .h(relative(*part as f32 / total.max(1) as f32))
                                .bg(fill)
                        }),
                );
            div()
                .id(ElementId::Name(format!("stats-bar-{ix}").into()))
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .items_center()
                .when_some(drill_target, |d, (target_span, target_period)| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.focus_period(target_span, target_period, false, cx);
                        }))
                })
                .when(total > 0, |d| {
                    d.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                })
                .child(stack)
        });
        let labels = o.chart.bars.iter().map(|bar| {
            let is_today = unit == Unit::Day && bar.start == today;
            div()
                .flex_1()
                .min_w_0()
                .text_center()
                .text_xs()
                .overflow_hidden()
                .text_color(if is_today { theme.foreground } else { muted })
                .when(is_today, |d| d.font_bold())
                .child(text::bar_label(unit, bar.start, o.period.span))
        });
        let gridlines = ticks.iter().map(|f| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(relative(1. - f))
                .h(px(1.))
                .bg(grid)
        });
        h_flex()
            .w_full()
            .items_start()
            .child(axis)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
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

//! The game sheet: a drawer opened from any cover or game on the stats page
//! with that game's numbers over the period shown (see [`super::sheet`]): its
//! time in the period and in all, a bar per day, week or month, its sessions,
//! their average and longest, the usual hour, the weekend share, first and
//! last play and its status changes. "Open game page" leaves for the game;
//! Escape or the scrim closes it.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, img, linear_color_stop, linear_gradient, px, relative, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::PlayStatus;
use irori_ui::components::GameCover;
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, art_tint, legible};
use irori_ui::surface::{hairline_color, surface_inset};
use irori_ui::{Route, models, navigate, play_status};

use super::sheet::{self, GameSheet, SheetUnit};
use super::{StatsView, text};

/// Height of the sheet's bars, in rem.
const BARS_REM: f32 = 6.;

impl StatsView {
    /// Open the sheet of `id` over the period shown.
    pub(super) fn open_game_sheet(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = self.history.clone() else {
            return;
        };
        let (game, user) = {
            let library = models(cx).library.read(cx);
            (library.snapshot.get(&id).cloned(), library.user.clone())
        };
        let Some(game) = game else {
            return;
        };
        let changes = user
            .status_history
            .get(&id.key())
            .map_or(&[][..], Vec::as_slice);
        let data = Arc::new(sheet::compute(
            &history,
            &id,
            self.period(),
            &user.playtime,
            changes,
            Self::today(),
        ));
        let title = SharedString::from(game.title.clone());
        let images = self.images.clone();
        window.open_sheet(cx, move |sheet, _, cx| {
            sheet.title(title.clone()).size(rems(30.)).child(
                div()
                    .image_cache(images.clone())
                    .child(body(&data, &game, cx)),
            )
        });
    }
}

/// What a bar's start is called under the chart and in its tooltip.
fn bar_name(unit: SheetUnit, start: chrono::NaiveDate) -> SharedString {
    match unit {
        SheetUnit::Day | SheetUnit::Week => text::short_date(start),
        SheetUnit::Month => text::month_year(start),
    }
}

/// Section title above the sheet's activity bar chart.
fn chart_title(unit: SheetUnit) -> SharedString {
    t(match unit {
        SheetUnit::Day => "library.stats.chart.days",
        SheetUnit::Week => "library.stats.chart.weeks",
        SheetUnit::Month => "library.stats.chart.months",
    })
}

/// A status badge capsule (or neutral cleared capsule when `None`).
fn status_pill(status: Option<PlayStatus>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    match status {
        Some(status) => {
            let tone = play_status::color(status, cx);
            let fg = legible(
                tone,
                &[theme.secondary, theme.background],
                TEXT_CONTRAST,
                cx,
            );
            h_flex()
                .gap_1()
                .items_center()
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .bg(tone.opacity(0.15))
                .border_1()
                .border_color(tone.opacity(0.32))
                .text_xs()
                .font_semibold()
                .text_color(fg)
                .child(Icon::new(play_status::icon(status)).xsmall().text_color(fg))
                .child(play_status::label(status))
                .into_any_element()
        }
        None => h_flex()
            .gap_1()
            .items_center()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(theme.muted.opacity(0.55))
            .border_1()
            .border_color(hairline_color(cx))
            .text_xs()
            .font_medium()
            .text_color(theme.muted_foreground)
            .child(Icon::new(IconName::X).xsmall())
            .child(t("library.stats.sheet.status_cleared"))
            .into_any_element(),
    }
}

/// Recessed KPI tile in the sheet's 2x2 grid.
fn kpi_tile(
    caption: SharedString,
    value: SharedString,
    subline: Option<SharedString>,
    accent: Option<Hsla>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    surface_inset(cx)
        .flex_1()
        .min_w_0()
        .p_3p5()
        .child(
            v_flex()
                .gap_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .min_w_0()
                        .when_some(accent, |d, color| {
                            d.child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(color))
                        })
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(muted)
                                .truncate()
                                .child(caption),
                        ),
                )
                .child(
                    div()
                        .text_xl()
                        .font_bold()
                        .font_family(mono)
                        .truncate()
                        .child(value),
                )
                .when_some(subline, |d, sub| {
                    d.child(div().text_xs().text_color(muted).truncate().child(sub))
                }),
        )
        .into_any_element()
}

/// Atmospheric compact top card: blurred/tinted backdrop + cover, title,
/// current status and first played date.
fn top_card(s: &GameSheet, game: &Arc<GameInfo>, cx: &mut App) -> AnyElement {
    let art_url = game
        .hero_art()
        .or_else(|| game.cover_art())
        .map(str::to_owned);
    let ambient = art_url
        .as_deref()
        .and_then(|url| irori_ui::art::ambient(url, cx));
    let tint = ambient.as_ref().map(|a| art_tint(a.rgb, cx));
    let current_status = play_status::of(&s.id, cx);
    let theme = cx.theme();
    let bg = theme.secondary;
    let muted = theme.muted_foreground;
    let primary = theme.primary;
    let across = linear_gradient(
        90.,
        linear_color_stop(bg.opacity(0.94), 0.),
        linear_color_stop(bg.opacity(0.62), 0.72),
    );
    let top_sheen = if theme.mode.is_dark() {
        gpui_kit::white().opacity(0.08)
    } else {
        gpui_kit::white().opacity(0.55)
    };
    let first_label = s.first_played.map(|day| {
        SharedString::from(format!(
            "{} · {}",
            t("library.stats.sheet.first"),
            text::long_date(day)
        ))
    });

    div()
        .relative()
        .w_full()
        .rounded(theme.radius_lg)
        .overflow_hidden()
        .bg(tint.map_or(bg, |c| c.opacity(0.20)))
        .border_1()
        .border_color(hairline_color(cx))
        .when_some(ambient, |d, a| {
            d.child(
                img(a.backdrop.clone())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(0.48),
            )
        })
        .child(div().absolute().top_0().left_0().size_full().bg(across))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(1.))
                .bg(top_sheen),
        )
        .child(
            h_flex()
                .relative()
                .w_full()
                .p_3p5()
                .gap_3p5()
                .items_center()
                .child(GameCover::new(game.clone()).width(rems(4.5)).radius(px(8.)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(div().w(rems(1.)).h(px(2.)).rounded_full().bg(primary))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_bold()
                                        .text_color(muted)
                                        .truncate()
                                        .child(SharedString::from(
                                            text::period(&s.period).to_uppercase(),
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .text_base()
                                .font_bold()
                                .line_clamp(2)
                                .child(game.title.clone()),
                        )
                        .when(current_status.is_some() || first_label.is_some(), |d| {
                            d.child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .items_center()
                                    .when_some(current_status, |row, status| {
                                        row.child(status_pill(Some(status), cx))
                                    })
                                    .when_some(first_label, |row, label| {
                                        row.child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .truncate()
                                                .child(label),
                                        )
                                    }),
                            )
                        }),
                ),
        )
        .into_any_element()
}

/// Recessed bar chart card with per-bar native tooltips.
fn bars_card(s: &GameSheet, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let primary = theme.primary;
    let stub = muted.opacity(0.24);
    let mono = theme.mono_font_family.clone();
    let max = s.bars.iter().map(|(_, v)| *v).max().unwrap_or(0).max(1);
    let gap = rems(if s.bars.len() > 40 { 0.06 } else { 0.16 });
    let sessions_text = text::count(
        "library.stats.sessions_one",
        "library.stats.sessions_other",
        s.sessions as u64,
    );
    let days_word = text::count_word(
        "library.year.word.days_played_one",
        "library.year.word.days_played_other",
        s.days as u64,
    );
    let meta = SharedString::from(format!("{sessions_text} · {} {days_word}", s.days));

    let bars = h_flex()
        .w_full()
        .h(rems(BARS_REM))
        .items_end()
        .gap(gap)
        .children(s.bars.iter().enumerate().map(|(ix, (start, seconds))| {
            let tip = SharedString::from(format!(
                "{} · {}",
                bar_name(s.unit, *start),
                text::duration(*seconds)
            ));
            let fill = if *seconds > 0 {
                div()
                    .w_full()
                    .rounded_t(px(3.))
                    .bg(primary)
                    .h(relative((*seconds as f32 / max as f32).max(0.06)))
                    .min_h(px(3.))
            } else {
                div().w_full().h(px(2.)).rounded_full().bg(stub)
            };
            div()
                .id(("stats-sheet-bar", ix))
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(fill)
        }));

    surface_inset(cx)
        .w_full()
        .p_3p5()
        .child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .truncate()
                                .child(chart_title(s.unit)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(muted)
                                .flex_shrink_0()
                                .child(meta),
                        ),
                )
                .child(v_flex().w_full().gap_1p5().child(bars).when_some(
                    s.bars.first().zip(s.bars.last()),
                    |c, (a, b)| {
                        c.child(
                            h_flex()
                                .justify_between()
                                .text_xs()
                                .font_family(mono)
                                .text_color(muted)
                                .child(bar_name(s.unit, a.0))
                                .child(bar_name(s.unit, b.0)),
                        )
                    },
                )),
        )
        .into_any_element()
}

fn body(s: &GameSheet, game: &Arc<GameInfo>, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let primary = theme.primary;
    let mono = theme.mono_font_family.clone();
    let none = || SharedString::from("-");

    let avg = if s.sessions > 0 {
        text::duration(s.average_seconds)
    } else {
        none()
    };
    let longest = if s.sessions > 0 {
        text::duration(s.longest_seconds)
    } else {
        none()
    };
    let usual_hour = s
        .usual_hour
        .map(|h| SharedString::from(format!("{h:02}:00")))
        .unwrap_or_else(none);
    let weekends = s
        .weekend_share
        .map(|w| SharedString::from(format!("{:.0}%", w * 100.)))
        .unwrap_or_else(none);
    let last_played = s.last_played.map(|day| {
        SharedString::from(format!(
            "{} · {}",
            t("library.stats.sheet.last"),
            text::long_date(day)
        ))
    });

    let kpi_grid = v_flex()
        .w_full()
        .gap_2p5()
        .child(
            h_flex()
                .w_full()
                .gap_2p5()
                .child(kpi_tile(
                    t("library.stats.sheet.in_period"),
                    text::duration(s.seconds),
                    None,
                    Some(primary),
                    cx,
                ))
                .child(kpi_tile(
                    t("library.stats.span.all"),
                    text::duration(s.total_seconds),
                    last_played,
                    None,
                    cx,
                )),
        )
        .child(
            h_flex()
                .w_full()
                .gap_2p5()
                .child(kpi_tile(
                    t("library.stats.sheet.average"),
                    avg,
                    Some(SharedString::from(format!(
                        "{} · {longest}",
                        t("library.stats.sheet.longest")
                    ))),
                    None,
                    cx,
                ))
                .child(kpi_tile(
                    t("library.stats.sheet.usual_hour"),
                    usual_hour,
                    Some(SharedString::from(format!(
                        "{} · {weekends}",
                        t("library.stats.sheet.weekends")
                    ))),
                    None,
                    cx,
                )),
        );

    let changes: Vec<AnyElement> = s
        .changes
        .iter()
        .rev()
        .take(6)
        .map(|(day, status)| {
            surface_inset(cx)
                .w_full()
                .px_3()
                .py_2()
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(muted)
                                .flex_shrink_0()
                                .child(text::long_date(*day)),
                        )
                        .child(status_pill(*status, cx)),
                )
                .into_any_element()
        })
        .collect();

    let id = s.id.clone();
    v_flex()
        .w_full()
        .gap_4()
        .child(top_card(s, game, cx))
        .child(kpi_grid)
        .child(bars_card(s, cx))
        .when(!changes.is_empty(), |c| {
            c.child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(Icon::new(IconName::Flag).xsmall())
                            .child(t("library.stats.sheet.status_changes")),
                    )
                    .child(v_flex().w_full().gap_1p5().children(changes)),
            )
        })
        .child(
            div().w_full().pt_1().child(
                Button::new("stats-sheet-open-game")
                    .primary()
                    .rounded_full()
                    .w_full()
                    .icon(IconName::Gamepad2)
                    .label(t("library.stats.sheet.open_game"))
                    .on_click(move |_, window, cx| {
                        window.close_sheet(cx);
                        navigate(Route::Game(id.clone()), cx)
                    }),
            ),
        )
        .into_any_element()
}

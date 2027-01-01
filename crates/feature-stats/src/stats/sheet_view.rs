//! Game breakdown sheet drawer opened from any game card on the Activity page.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, relative, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::PlayStatus;
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::t;
use irori_ui::surface::surface_inset;
use irori_ui::{Route, models, navigate, play_status};

use super::hero::{
    atmospheric_box, between, col_grow, cover_thumb, dot, eyebrow, mono_xs, muted_xs, pair_rows,
    row_mid, text_tip, trunc, wrap_row,
};
use super::sheet::{self, GameSheet, SheetUnit};
use super::{StatsView, text};

const BARS_REM: f32 = 6.;

impl StatsView {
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
            let l = models(cx).library.read(cx);
            (l.snapshot.get(&id).cloned(), l.user.clone())
        };
        let Some(game) = game else { return };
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
        let (title, images) = (SharedString::from(game.title.clone()), self.images.clone());
        irori_ui::native::sheet(window, cx, move |sheet, _, cx| {
            sheet.title(title.clone()).size(rems(30.)).child(
                div()
                    .image_cache(images.clone())
                    .child(body(&data, &game, cx)),
            )
        });
    }
}

fn bar_name(unit: SheetUnit, start: chrono::NaiveDate) -> SharedString {
    match unit {
        SheetUnit::Day | SheetUnit::Week => text::short_date(start),
        SheetUnit::Month => text::month_year(start),
    }
}

fn chart_title(unit: SheetUnit) -> SharedString {
    t(match unit {
        SheetUnit::Day => "library.stats.chart.days",
        SheetUnit::Week => "library.stats.chart.weeks",
        SheetUnit::Month => "library.stats.chart.months",
    })
}

fn status_pill(status: Option<PlayStatus>, cx: &App) -> AnyElement {
    match status {
        Some(s) => Pill::tonal(
            play_status::label(s),
            PillTone::Custom(play_status::color(s, cx)),
        )
        .icon(play_status::icon(s))
        .into_any_element(),
        None => Pill::neutral(t("library.stats.sheet.status_cleared"))
            .icon(IconName::X)
            .into_any_element(),
    }
}

fn kpi_grid(
    tiles: Vec<(
        SharedString,
        SharedString,
        Option<SharedString>,
        Option<Hsla>,
    )>,
    cx: &App,
) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let items: Vec<AnyElement> = tiles
        .into_iter()
        .map(|(caption, value, subline, accent)| {
            surface_inset(cx)
                .flex_1()
                .min_w_0()
                .p_3p5()
                .child(
                    v_flex()
                        .gap_1()
                        .min_w_0()
                        .child(
                            row_mid(0.375)
                                .min_w_0()
                                .children(accent.map(|c| dot(0.35, c)))
                                .child(muted_xs(caption, cx).font_medium()),
                        )
                        .child(trunc(value).text_xl().font_bold().font_family(mono.clone()))
                        .children(subline.map(|sub| muted_xs(sub, cx))),
                )
                .into_any_element()
        })
        .collect();
    v_flex()
        .w_full()
        .gap_2p5()
        .children(pair_rows(items, 0.625, false))
        .into_any_element()
}

fn top_card(s: &GameSheet, game: &Arc<GameInfo>, cx: &mut App) -> AnyElement {
    let art_url = game.hero_art().or_else(|| game.cover_art());
    let first_label = s.first_played.map(|d| {
        format!(
            "{} · {}",
            t("library.stats.sheet.first"),
            text::long_date(d)
        )
    });
    atmospheric_box(art_url, None, false, cx)
        .child(
            row_mid(0.875)
                .relative()
                .w_full()
                .p_3p5()
                .child(cover_thumb(game, 4.5, 8.))
                .child(
                    col_grow(0.5)
                        .child(eyebrow(text::period(&s.period), cx))
                        .child(
                            wrap_row(0.5)
                                .child(play_status::button("stats-sheet-status", &s.id, cx))
                                .children(first_label.map(|l| muted_xs(l, cx))),
                        ),
                ),
        )
        .into_any_element()
}

fn bars_card(s: &GameSheet, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let stub = c.muted.opacity(0.24);
    let max = s.bars.iter().map(|(_, v)| *v).max().unwrap_or(0).max(1);
    let gap = rems(if s.bars.len() > 40 { 0.06 } else { 0.16 });
    let meta: SharedString = format!(
        "{} · {}",
        text::count(
            "library.stats.sessions_one",
            "library.stats.sessions_other",
            s.sessions as u64
        ),
        text::count(
            "library.stats.heatmap.active_days_one",
            "library.stats.heatmap.active_days_other",
            s.days as u64
        )
    )
    .into();
    let bars = h_flex()
        .w_full()
        .h(rems(BARS_REM))
        .items_end()
        .gap(gap)
        .children(s.bars.iter().enumerate().map(|(ix, &(start, seconds))| {
            let tip = SharedString::from(format!(
                "{} · {}",
                bar_name(s.unit, start),
                text::duration(seconds)
            ));
            let fill = if seconds > 0 {
                div()
                    .w_full()
                    .rounded_t(rems(0.17))
                    .bg(c.primary)
                    .h(relative((seconds as f32 / max as f32).max(0.06)))
                    .min_h(rems(0.17))
            } else {
                div().w_full().h(rems(0.12)).rounded_full().bg(stub)
            };
            v_flex()
                .id(("stats-sheet-bar", ix))
                .flex_1()
                .min_w_0()
                .h_full()
                .justify_end()
                .tooltip(text_tip(tip))
                .child(fill)
        }));
    surface_inset(cx)
        .w_full()
        .p_3p5()
        .child(
            v_flex()
                .w_full()
                .gap_3()
                .child(between(
                    trunc(chart_title(s.unit)).text_xs().font_semibold(),
                    mono_xs(meta, c.muted, cx).flex_shrink_0(),
                ))
                .child(v_flex().w_full().gap_1p5().child(bars).when_some(
                    s.bars.first().zip(s.bars.last()),
                    |col, (a, b)| {
                        col.child(between(
                            mono_xs(bar_name(s.unit, a.0), c.muted, cx),
                            mono_xs(bar_name(s.unit, b.0), c.muted, cx),
                        ))
                    },
                )),
        )
        .into_any_element()
}

fn body(s: &GameSheet, game: &Arc<GameInfo>, cx: &mut App) -> AnyElement {
    let c = UiColors::of(cx);
    let has_sessions = s.sessions > 0;
    let usual_hour = s
        .usual_hour
        .map(|h| SharedString::from(format!("{h:02}:00")))
        .unwrap_or_else(|| "-".into());
    let weekends = s
        .weekend_share
        .map(|w| SharedString::from(format!("{:.0}%", w * 100.)))
        .unwrap_or_else(|| "-".into());
    let last_played = s
        .last_played
        .map(|d| format!("{} · {}", t("library.stats.sheet.last"), text::long_date(d)).into());
    let mut tiles = vec![
        (
            t("library.stats.sheet.in_period"),
            text::duration(s.seconds),
            None,
            Some(c.primary),
        ),
        (
            t("library.stats.span.all"),
            text::duration(s.total_seconds),
            last_played,
            None,
        ),
    ];
    if has_sessions {
        tiles.push((
            t("library.stats.sheet.average"),
            text::duration(s.average_seconds),
            Some(
                format!(
                    "{} · {}",
                    t("library.stats.sheet.longest"),
                    text::duration(s.longest_seconds)
                )
                .into(),
            ),
            None,
        ));
        tiles.push((
            t("library.stats.sheet.usual_hour"),
            usual_hour,
            Some(format!("{} · {weekends}", t("library.stats.sheet.weekends")).into()),
            None,
        ));
    }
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
                .child(between(
                    mono_xs(text::long_date(*day), c.muted, cx).flex_shrink_0(),
                    status_pill(*status, cx),
                ))
                .into_any_element()
        })
        .collect();
    let id = s.id.clone();
    v_flex()
        .w_full()
        .gap_4()
        .child(top_card(s, game, cx))
        .child(kpi_grid(tiles, cx))
        .when(has_sessions, |col| col.child(bars_card(s, cx)))
        .when(!changes.is_empty(), |col| {
            col.child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        row_mid(0.5)
                            .text_xs()
                            .font_semibold()
                            .text_color(c.muted)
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

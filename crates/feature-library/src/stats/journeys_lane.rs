//! Single tactile game lane for the Journeys tab: mini GameCover, origin tag,
//! span ribbon, duration-scaled day dots with tooltips, semantic beaten or
//! abandoned end markers, and tabular playtime/pace rail.

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, relative, rems,
};
use irori_ui::components::GameCover;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{
    ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible, legible_towards,
};
use irori_ui::surface::{hairline_color, hairline_strong, surface_inset};

use super::journeys::{Journeys, Lane, position};
use super::journeys_view::{LANE_REM, LEFT_REM, RIGHT_REM, board_slice, tick_guides};
use super::{StatsView, text};

impl StatsView {
    pub(super) fn render_journey_lane(
        &self,
        n: usize,
        lane: &Lane,
        j: &Journeys,
        ticks_list: &[(f32, SharedString)],
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let library = irori_ui::models(cx).library.read(cx).snapshot.clone();
        let game = library.get(&lane.id).cloned();
        let title: SharedString = game
            .as_ref()
            .map_or_else(|| lane.id.app_name.to_string(), |g| g.title.clone())
            .into();

        let theme = cx.theme();
        let dark = theme.mode.is_dark();
        let mono = theme.mono_font_family.clone();
        let (primary, muted, bg, secondary, muted_bg, success, danger) = (
            theme.primary,
            theme.muted_foreground,
            theme.background,
            theme.secondary,
            theme.muted,
            theme.success,
            theme.danger,
        );
        let border = hairline_color(cx);
        let border_hover = hairline_strong(cx);
        let row_hover = muted_bg.opacity(if dark { 0.80 } else { 0.90 });
        let success_fg = legible(success, &[secondary], TEXT_CONTRAST, cx);
        let danger_fg = legible(danger, &[secondary], TEXT_CONTRAST, cx);
        let accent = if lane.beaten.is_some() {
            success
        } else if lane.abandoned.is_some() {
            danger
        } else {
            primary
        };

        let sessions_text = text::count(
            "library.stats.journeys.sessions_one",
            "library.stats.journeys.sessions_other",
            lane.sessions as u64,
        );
        let (origin_text, origin_color) = if lane.started_here {
            (t("library.stats.journeys.filter.started"), success_fg)
        } else {
            (t("library.stats.journeys.origin.before"), muted)
        };
        let cover: AnyElement = match game {
            Some(g) => GameCover::new(g)
                .width(rems(2.0))
                .radius(px(4.))
                .into_any_element(),
            None => div()
                .w(rems(2.0))
                .h(rems(3.0))
                .flex_shrink_0()
                .rounded(px(4.))
                .bg(muted_bg)
                .into_any_element(),
        };
        let left_rail = h_flex()
            .w(rems(LEFT_REM))
            .flex_shrink_0()
            .items_center()
            .gap_2p5()
            .min_w_0()
            .child(cover)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .truncate()
                            .child(title.clone()),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .text_xs()
                            .child(
                                div()
                                    .when(lane.started_here, |d| d.font_medium())
                                    .text_color(origin_color)
                                    .truncate()
                                    .child(origin_text),
                            )
                            .child(div().text_color(muted).child("·"))
                            .child(div().text_color(muted).truncate().child(sessions_text)),
                    ),
            );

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

        let track_inner = div()
            .relative()
            .w_full()
            .h(rems(2.0))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(rems(1.0))
                    .h(px(1.))
                    .bg(border.opacity(0.65)),
            )
            .children(tick_guides(ticks_list, border.opacity(0.45)))
            .when(!lane.started_here, |track| {
                let first_pos = first.map_or(0.0, pos_of);
                track
                    .when(first_pos > 0.005, |t| {
                        t.child(
                            div()
                                .absolute()
                                .top(rems(1.0))
                                .mt(rems(-0.06))
                                .left_0()
                                .w(relative(first_pos))
                                .h(rems(0.12))
                                .bg(muted.opacity(0.28)),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(rems(1.0))
                            .mt(rems(-0.35))
                            .ml(rems(-0.35))
                            .child(
                                Icon::new(IconName::ArrowLeft)
                                    .size(rems(0.7))
                                    .text_color(muted),
                            ),
                    )
            })
            .when_some(first.zip(ribbon_end), |track, (a, b)| {
                let (from, to) = (pos_of(a), pos_of(b));
                track.child(
                    div()
                        .absolute()
                        .top(rems(1.0))
                        .mt(rems(-0.17))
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
                div()
                    .id(ElementId::Name(format!("journey-dot-{n}-{day_ix}").into()))
                    .absolute()
                    .left(relative(pos_of(*d)))
                    .top(rems(1.0))
                    .ml(rems(-diameter / 2.))
                    .mt(rems(-diameter / 2.))
                    .size(rems(diameter))
                    .rounded_full()
                    .bg(primary)
                    .border_1()
                    .border_color(bg.opacity(0.75))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            }))
            .when_some(lane.beaten, |track, d| {
                let tip: SharedString = format!(
                    "{title} · {} · {}",
                    t("library.stats.journeys.filter.beaten"),
                    text::long_date(d)
                )
                .into();
                track.child(end_marker(
                    ElementId::Name(format!("journey-beaten-{n}").into()),
                    pos_of(d),
                    IconName::Check,
                    success,
                    bg,
                    tip,
                ))
            })
            .when_some(lane.abandoned, |track, d| {
                let tip: SharedString = format!(
                    "{title} · {} · {}",
                    t("library.stats.journeys.filter.abandoned"),
                    text::long_date(d)
                )
                .into();
                track.child(end_marker(
                    ElementId::Name(format!("journey-abandoned-{n}").into()),
                    pos_of(d),
                    IconName::X,
                    danger,
                    bg,
                    tip,
                ))
            });

        let outcome: AnyElement = if lane.beaten.is_some() {
            let label = match lane.days_to_beat {
                Some(days) => t_args(
                    "library.stats.journeys.days_to_beat_short",
                    &[("days", &days.to_string())],
                ),
                None => t("library.stats.journeys.filter.beaten"),
            };
            div()
                .text_xs()
                .font_medium()
                .text_color(success_fg)
                .truncate()
                .child(label)
                .into_any_element()
        } else if lane.abandoned.is_some() {
            div()
                .text_xs()
                .font_medium()
                .text_color(danger_fg)
                .truncate()
                .child(t("library.stats.journeys.filter.abandoned"))
                .into_any_element()
        } else {
            div()
                .font_family(mono.clone())
                .text_xs()
                .text_color(muted)
                .truncate()
                .child(t_args(
                    "library.stats.journeys.pace_short",
                    &[("hours", &format!("{:.1}", lane.hours_per_week))],
                ))
                .into_any_element()
        };

        let right_rail = v_flex()
            .w(rems(RIGHT_REM))
            .flex_shrink_0()
            .items_end()
            .gap_0p5()
            .min_w_0()
            .child(
                div()
                    .font_family(mono)
                    .text_sm()
                    .font_semibold()
                    .text_right()
                    .truncate()
                    .child(text::duration(lane.seconds)),
            )
            .child(outcome);

        let id = lane.id.clone();
        board_slice(cx)
            .py(rems(0.25))
            .child(
                surface_inset(cx)
                    .id(("journey-lane", n))
                    .keyboard_focusable(cx)
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(rems(LANE_REM - 0.5))
                    .px_3()
                    .gap_3()
                    .cursor_pointer()
                    .hover(move |s| s.bg(row_hover).border_color(border_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_game_sheet(id.clone(), window, cx)
                    }))
                    .child(left_rail)
                    .child(div().flex_1().min_w_0().px_2().child(track_inner))
                    .child(right_rail),
            )
            .into_any_element()
    }
}

/// Crisp circular semantic marker (emerald Check or rose X) on a lane's track.
fn end_marker(
    id: ElementId,
    pos: f32,
    icon: IconName,
    fill: Hsla,
    ring_bg: Hsla,
    tip: SharedString,
) -> AnyElement {
    let ink = legible_towards(gpui_kit::white(), &[fill], ICON_CONTRAST, gpui_kit::black());
    div()
        .id(id)
        .absolute()
        .left(relative(pos))
        .top(rems(1.0))
        .ml(rems(-0.5))
        .mt(rems(-0.5))
        .size(rems(1.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(fill)
        .border_2()
        .border_color(ring_bg)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(Icon::new(icon).size(rems(0.56)).text_color(ink))
        .into_any_element()
}

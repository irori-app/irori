//! The two-tone HowLongToBeat progress widget of the HowLongToBeat card,
//! and the milestone it is working toward.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BoxShadow, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, point, px, relative, rems,
};
use irori_ui::i18n::{format_int, t, t_args};

use super::ui::{trunc_xs, xs};
use crate::hooks::HowLongToBeat;

/// Progress state of the user's playtime against a game's HowLongToBeat milestones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum HltbPhase {
    Unplayed,
    /// Working toward milestone `index` (0 = Main, 1 = Extra, 2 = 100%) with `percent` (0..=100).
    InProgress {
        milestone: usize,
        target_hours: f32,
        percent: u32,
    },
    /// Surpassed the highest available milestone (`total_hours`).
    Exceeded {
        total_hours: f32,
    },
}

/// Compute which HowLongToBeat milestone `played_hours` is targeting or past.
pub(super) fn hltb_phase(h: &HowLongToBeat, played_hours: f32) -> Option<HltbPhase> {
    let values = [h.main, h.main_extra, h.completionist].map(|v| v.unwrap_or(0.).max(0.));
    let total = values.iter().copied().fold(0., f32::max);
    if total <= 0. {
        return None;
    }
    if played_hours <= 0. {
        return Some(HltbPhase::Unplayed);
    }
    if played_hours >= total {
        return Some(HltbPhase::Exceeded { total_hours: total });
    }
    for (idx, target) in values.into_iter().enumerate() {
        if target > 0. && played_hours < target {
            let pct = ((played_hours / target) * 100.0).round().clamp(0.0, 99.0) as u32;
            return Some(HltbPhase::InProgress {
                milestone: idx,
                target_hours: target,
                percent: pct,
            });
        }
    }
    Some(HltbPhase::Exceeded { total_hours: total })
}

/// Short mono progress readout for the HLTB card header pill (e.g. `"1.5 h / 5 h · 30%"`).
pub(super) fn hltb_status_text(h: &HowLongToBeat, played_hours: f32) -> Option<SharedString> {
    let phase = hltb_phase(h, played_hours)?;
    if h.completionist.is_none() && matches!(phase, HltbPhase::Exceeded { .. })
        || (h.main.is_none() || h.main_extra.is_none())
            && matches!(phase, HltbPhase::InProgress { milestone: 1.., .. })
    {
        return Some(crate::i18n::format_playtime(
            (played_hours * 60.).round() as u64
        ));
    }
    let fmt_h = |hrs: f32| -> String {
        if hrs < 1. {
            return crate::i18n::format_playtime((hrs * 60.).round() as u64).to_string();
        }
        if hrs >= 10.0 || (hrs - hrs.round()).abs() < 0.05 {
            format!("{} h", hrs.round() as u32)
        } else {
            format!("{hrs:.1} h")
        }
    };
    let text = match phase {
        HltbPhase::Unplayed => return None,
        HltbPhase::InProgress {
            milestone: 0,
            target_hours,
            percent,
        } => format!(
            "{} / {} · {percent}%",
            fmt_h(played_hours),
            fmt_h(target_hours)
        ),
        HltbPhase::InProgress {
            milestone: 1,
            percent,
            ..
        } => format!("Main ✓ · {percent}%"),
        HltbPhase::InProgress { percent, .. } => format!("Extra ✓ · {percent}%"),
        HltbPhase::Exceeded { .. } => format!("100%+ · {}", fmt_h(played_hours)),
    };
    Some(text.into())
}

/// Format a HowLongToBeat milestone duration compactly so three milestone
/// capsules fit cleanly on one row across languages (`< 1 h` in minutes via
/// [`super::compat::hours`], `1..10 h` with at most one decimal, `>= 10 h`
/// rounded to integer hours). Full hours and minutes remain in each capsule's
/// hover tooltip.
pub(super) fn compact_milestone_hours(hours: f32) -> String {
    if !hours.is_finite() || hours <= 0.0 {
        return super::compat::hours(None);
    }
    if hours < 1.0 {
        return super::compat::hours(Some(hours));
    }
    let tenths = (hours * 10.0).round() as u64;
    if tenths >= 100 {
        let whole = format_int(hours.round() as u64);
        return t_args("game.duration.hours", &[("hours", &whole)]).to_string();
    }
    if tenths.is_multiple_of(10) {
        let whole = (tenths / 10).to_string();
        t_args("game.duration.hours", &[("hours", &whole)]).to_string()
    } else {
        let dec = format!("{}.{}", tenths / 10, tenths % 10);
        t_args("game.duration.hours", &[("hours", &dec)]).to_string()
    }
}

struct MilestonePillSpec {
    idx: usize,
    label: SharedString,
    value: f32,
    color: Hsla,
    done: bool,
    is_active: bool,
    show_label: bool,
}

fn milestone_pill(
    spec: MilestonePillSpec,
    muted: Hsla,
    text: Hsla,
    hairline: Hsla,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let success = theme.success;
    let pill_bg = theme.secondary.opacity(0.55);
    let active_bg = theme.list_active;
    let active_border = theme.primary.opacity(0.55);

    let indicator: AnyElement = if spec.done {
        Icon::new(IconName::Check)
            .xsmall()
            .flex_shrink_0()
            .text_color(success)
            .into_any_element()
    } else {
        div()
            .size(px(6.))
            .flex_shrink_0()
            .rounded_full()
            .bg(spec.color)
            .into_any_element()
    };
    let val_color = if spec.done { success } else { text };
    let compact = compact_milestone_hours(spec.value);
    let tip: SharedString =
        format!("{}: {}", spec.label, super::compat::hours(Some(spec.value))).into();
    let hours_el = if spec.show_label {
        xs(compact, val_color)
            .flex_shrink_0()
            .max_w_full()
            .truncate()
            .font_bold()
            .font_family(mono)
    } else {
        trunc_xs(compact, val_color).font_bold().font_family(mono)
    };
    let idx = spec.idx;
    let mut pill = h_flex()
        .id(("hltb-ms", idx))
        .debug_selector(move || format!("hltb-ms-{idx}"))
        .min_w(rems(3.15))
        .max_w_full()
        .flex_1()
        .overflow_hidden()
        .h(rems(super::focus_body::CAPSULE_ROW_REM))
        .items_center()
        .gap_1()
        .when_else(spec.show_label, |d| d.px_2p5(), |d| d.px_1p5())
        .rounded(rems(0.6))
        .bg(if spec.is_active { active_bg } else { pill_bg })
        .border_1()
        .border_color(if spec.is_active {
            active_border
        } else {
            hairline
        })
        .tooltip(move |window, cx| irori_ui::tooltip::plain(tip.clone(), window, cx))
        .child(indicator)
        .child(hours_el);
    if spec.show_label {
        pill = pill.child(trunc_xs(spec.label, muted).text_size(rems(0.66)));
    }
    pill.into_any_element()
}

/// Two-tone segmented HowLongToBeat progress track with a high-contrast ringed
/// playhead thumb and structured milestone capsules. Shared between the Hero
/// KPI strip (`Route::Game`) and the Focus Bento card (`GamePanel::Focus`).
pub(super) fn hltb_kpi_body(
    h: &HowLongToBeat,
    played_hours: f32,
    wide: bool,
    panel_bg: Hsla,
    muted: Hsla,
    text: Hsla,
    cx: &App,
) -> Option<AnyElement> {
    let values = [h.main, h.main_extra, h.completionist].map(|v| v.unwrap_or(0.).max(0.));
    let total = values.iter().copied().fold(0., f32::max);
    if total <= 0. {
        return None;
    }
    let theme = cx.theme();
    let colors = [theme.chart_1, theme.chart_2, theme.chart_3];
    let dim_alpha = if theme.mode.is_dark() { 0.24 } else { 0.26 };
    let played = played_hours.max(0.0);
    let clamped_played = played.min(total);
    let hairline = irori_ui::surface::hairline_color(cx);

    let mut seg_start = 0.0_f32;
    let mut segments: Vec<AnyElement> = Vec::new();
    for (value, color) in values.into_iter().zip(colors) {
        if value > seg_start {
            let span = value - seg_start;
            let width_frac = span / total;
            let fill_frac = ((clamped_played - seg_start) / span).clamp(0.0, 1.0);
            let mut seg = div()
                .relative()
                .h_full()
                .w(relative(width_frac))
                .rounded_full()
                .overflow_hidden()
                .bg(color.opacity(dim_alpha));
            if fill_frac > 0.0 {
                seg = seg.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(relative(fill_frac))
                        .rounded_full()
                        .bg(color),
                );
            }
            segments.push(seg.into_any_element());
            seg_start = value;
        }
    }

    let track = h_flex()
        .relative()
        .w_full()
        .h(px(8.))
        .gap(px(4.))
        .children(segments);

    let thumb = (played > 0.0).then(|| {
        let pct = (clamped_played / total).clamp(0.02, 0.98);
        let shadow_color =
            gpui_kit::black().opacity(if theme.mode.is_dark() { 0.55 } else { 0.25 });
        div()
            .absolute()
            .top(px(-2.))
            .left(relative(pct))
            .ml(px(-6.))
            .size(px(12.))
            .rounded_full()
            .bg(theme.foreground)
            .border_2()
            .border_color(panel_bg)
            .shadow(vec![BoxShadow {
                color: shadow_color,
                offset: point(px(0.), px(1.)),
                blur_radius: px(4.),
                spread_radius: px(0.),
                inset: false,
            }])
    });

    let phase = hltb_phase(h, played);
    let active_ms = match phase {
        Some(HltbPhase::InProgress { milestone, .. }) => Some(milestone),
        _ => None,
    };
    let labels = [
        t("game.details.hltb_main"),
        t("game.details.hltb_extra"),
        t("game.details.hltb_complete"),
    ];
    let show_label = wide || values.iter().filter(|v| **v > 0.).count() < 3;
    let milestones: Vec<AnyElement> = labels
        .into_iter()
        .enumerate()
        .zip(values)
        .zip(colors)
        .filter(|((_, v), _)| *v > 0.0)
        .map(|(((idx, label), value), color)| {
            milestone_pill(
                MilestonePillSpec {
                    idx,
                    label,
                    value,
                    color,
                    done: played >= value,
                    is_active: active_ms == Some(idx),
                    show_label,
                },
                muted,
                text,
                hairline,
                cx,
            )
        })
        .collect();

    Some(
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .pt_1()
            .child(div().relative().w_full().child(track).children(thumb))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_stretch()
                    .gap_1p5()
                    .children(milestones),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
#[path = "kpi_tests.rs"]
mod tests;

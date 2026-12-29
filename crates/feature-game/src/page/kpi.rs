//! The two-tone HowLongToBeat progress widget of the HowLongToBeat card,
//! and the milestone it is working toward.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, BoxShadow, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _,
    div, point, px, relative, rems,
};
use irori_ui::i18n::t;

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
        "game.details.hltb_main",
        "game.details.hltb_extra",
        "game.details.hltb_complete",
    ];
    let mono = theme.mono_font_family.clone();
    let success = theme.success;
    let pill_bg = theme.secondary.opacity(0.55);
    let active_bg = theme.list_active;
    let active_border = theme.primary.opacity(0.55);

    let compact_pair = values.iter().filter(|v| **v > 0.).count() < 3;
    let milestones: Vec<AnyElement> = labels
        .iter()
        .enumerate()
        .zip(values)
        .zip(colors)
        .filter(|((_, v), _)| *v > 0.0)
        .map(|(((idx, key), value), color)| {
            let done = played >= value;
            let is_active = active_ms == Some(idx);
            let indicator: AnyElement = if done {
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
                    .bg(color)
                    .into_any_element()
            };
            let val_color = if done { success } else { text };
            // One line, like the Focus cards' capsules: dot, hours, label.
            let mut pill = h_flex()
                .min_w_0()
                .flex_1()
                .h(rems(super::focus_body::CAPSULE_ROW_REM))
                .items_center()
                .gap_1()
                .px_2p5()
                .rounded(rems(0.6))
                .bg(if is_active { active_bg } else { pill_bg })
                .border_1()
                .border_color(if is_active { active_border } else { hairline })
                .child(indicator)
                .child(
                    xs(super::compat::hours(Some(value)), val_color)
                        .flex_shrink_0()
                        .font_bold()
                        .font_family(mono.clone()),
                );
            if wide || compact_pair {
                pill = pill.child(trunc_xs(t(key), muted).text_size(rems(0.66)));
            }
            pill.into_any_element()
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
                    .items_stretch()
                    .gap_1p5()
                    .children(milestones),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_estimate_is_not_completion() {
        crate::i18n::register();
        let mut h = sample_hltb();
        h.main = Some(15.);
        h.main_extra = Some(25.);
        h.completionist = None;
        assert_eq!(hltb_status_text(&h, 26.).unwrap().as_ref(), "26 h");
    }
    fn sample_hltb() -> HowLongToBeat {
        HowLongToBeat {
            main: Some(5.0),
            main_extra: Some(9.0),
            completionist: Some(14.0),
            url: None,
        }
    }

    #[test]
    fn hltb_phase_tracks_unplayed_milestones_and_exceeded() {
        let h = sample_hltb();
        assert_eq!(hltb_phase(&h, 0.0), Some(HltbPhase::Unplayed));
        assert_eq!(
            hltb_phase(&h, 1.5),
            Some(HltbPhase::InProgress {
                milestone: 0,
                target_hours: 5.0,
                percent: 30,
            })
        );
        assert_eq!(
            hltb_phase(&h, 5.0),
            Some(HltbPhase::InProgress {
                milestone: 1,
                target_hours: 9.0,
                percent: 56,
            })
        );
        assert_eq!(
            hltb_phase(&h, 11.2),
            Some(HltbPhase::InProgress {
                milestone: 2,
                target_hours: 14.0,
                percent: 80,
            })
        );
        assert_eq!(
            hltb_phase(&h, 16.0),
            Some(HltbPhase::Exceeded { total_hours: 14.0 })
        );
        assert_eq!(hltb_status_text(&h, 0.0), None);
        assert_eq!(
            hltb_status_text(&h, 1.5).as_deref(),
            Some("1.5 h / 5 h · 30%")
        );
    }
}

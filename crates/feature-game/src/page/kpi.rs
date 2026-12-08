//! Glanceable 4-cell personal KPI strip under the Hero action bar, including
//! the revamped two-tone HowLongToBeat progress widget shared with Focus mode.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, BoxShadow, ClickEvent, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, point, px, relative, rems,
};
use irori_core::GameInfo;
use irori_services::userdata::MAX_RATING;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::{GamePage, InfoTab};
use crate::detail_rows::DetailRow;
use crate::hooks::HowLongToBeat;
use crate::i18n::playtime_label;
use crate::state::completion_percent;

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
    let fmt_h = |hrs: f32| -> String {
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
                .rounded(px(2.))
                .overflow_hidden()
                .child(div().absolute().inset_0().bg(color.opacity(dim_alpha)));
            if fill_frac > 0.0 {
                seg = seg.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(relative(fill_frac))
                        .rounded(px(2.))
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
        .gap(px(2.))
        .rounded_full()
        .overflow_hidden()
        .bg(theme.secondary.opacity(0.6))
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
            let mut pill = v_flex()
                .min_w_0()
                .flex_1()
                .px_2()
                .py_1()
                .rounded(rems(0.5))
                .bg(if is_active { active_bg } else { pill_bg })
                .border_1()
                .border_color(if is_active { active_border } else { hairline })
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .child(indicator)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_bold()
                                .font_family(mono.clone())
                                .text_color(val_color)
                                .child(super::compat::hours(Some(value))),
                        ),
                );
            if wide {
                pill = pill.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(0.64))
                        .text_color(muted)
                        .child(t(key)),
                );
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

impl GamePage {
    pub(super) fn render_kpi_strip(
        &self,
        game: &Arc<GameInfo>,
        page_rem: f32,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let mono = cx.theme().mono_font_family.clone();
        let hairline = irori_ui::surface::hairline_color(cx);
        let wide = page_rem >= super::ULTRAWIDE_REM;
        let right = |s: SharedString| {
            let d = div()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_family(mono.clone())
                .text_color(pm);
            d.child(s).into_any_element()
        };
        let val = |s: SharedString, muted: bool| {
            let mut d = div()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_bold()
                .font_family(mono.clone());
            d = d.text_color(if muted { pm } else { tx }).child(s);
            d.into_any_element()
        };
        let cell = |id: &'static str, lbl: SharedString, r, v, divider: bool| {
            let mut l = div().min_w_0().truncate().text_xs().font_semibold();
            l = l.text_color(pm).child(lbl);
            let mut h = h_flex().w_full().min_w_0().items_center().justify_between();
            h = h.gap_2().child(l).child(r);
            let mut c = v_flex()
                .min_w_0()
                .overflow_hidden()
                .px_3p5()
                .py_2p5()
                .gap_1()
                .child(h)
                .child(v);
            if divider {
                c = c.border_l_1().border_color(hairline);
            }
            c.id(id).debug_selector(move || id.into())
        };
        let hbg = irori_ui::surface::hover_wash(cx);
        type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui_kit::App)>;
        let click = |mut c: Stateful<gpui_kit::Div>, aria, f: OnClick, cx: &Context<Self>| {
            c = c.role(Role::Button).aria_label(aria).keyboard_focusable(cx);
            c = c.cursor_pointer().hover(move |s| s.bg(hbg));
            c.on_click(move |e, w, cx| f(e, w, cx)).into_any_element()
        };
        let lib = models(cx).library.read(cx);
        let rec = lib.user.playtime.get(&self.id.key());
        let mins = rec.map_or(0, |r| r.total_minutes);
        let played = rec.is_some_and(|r| r.last_played.is_some());
        let (pt_id, tip) = (self.id.clone(), t("game.menu.edit_playtime"));
        let mut edit = Button::new("kpi-edit-playtime").ghost().xsmall();
        edit = edit.icon(IconName::Pencil).accessibility_label(tip.clone());
        edit = edit.tooltip(tip).on_click(move |_, w, cx| {
            crate::playtime_edit::open_playtime_dialog(pt_id.clone(), w, cx);
        });
        let pt_v = val(playtime_label(mins, played), false);
        let pt_c = cell(
            "kpi-playtime",
            t("game.info.playtime"),
            edit.into_any_element(),
            pt_v,
            false,
        );
        let list = self.achievements.ready().filter(|a| !a.is_empty());
        let (pct_s, ach_v): (SharedString, AnyElement) = match list {
            Some(items) => {
                let done = items.iter().filter(|a| a.is_unlocked()).count();
                let pct = completion_percent(done, items.len());
                let mut cnt = div()
                    .flex_shrink_0()
                    .text_sm()
                    .font_bold()
                    .font_family(mono.clone());
                cnt = cnt
                    .text_color(tx)
                    .child(format!("{done} / {}", items.len()));
                let bar = Progress::new("kpi-ach-bar").value(pct as f32);
                let bar = div().flex_1().min_w(rems(3.)).child(bar);
                let row = h_flex().w_full().min_w_0().items_center().gap_2();
                (
                    format!("{pct}%").into(),
                    row.child(cnt).child(bar).into_any_element(),
                )
            }
            None => ("—".into(), val(t("game.kpi.no_achievements"), true)),
        };
        let ach_lbl = t("game.header.achievements");
        let ach_c = cell(
            "kpi-achievements",
            ach_lbl.clone(),
            right(pct_s),
            ach_v,
            !compact,
        );
        let ach_el = if list.is_some() {
            let f = cx.listener(|this, _, w, cx| this.select_tab(InfoTab::Achievements, w, cx));
            click(ach_c, ach_lbl, Box::new(f), cx)
        } else {
            ach_c.into_any_element()
        };
        let show_hltb = DetailRow::HowLongToBeat.shown_in(&crate::detail_rows::hidden(cx));
        let h_el = show_hltb.then(|| {
            let compat_ready = self.compat.ready().is_some();
            let h_ref = self
                .compat
                .ready()
                .and_then(|c| c.how_long_to_beat.as_ref());
            let played_h = mins as f32 / 60.;
            let body =
                h_ref.and_then(|h| hltb_kpi_body(h, played_h, wide, self.ink.panel, pm, tx, cx));
            let (h_r_lbl, h_v) = match (body, h_ref) {
                (Some(el), Some(h)) => (
                    hltb_status_text(h, played_h).unwrap_or_else(|| t("game.hltb.change_match")),
                    el,
                ),
                (Some(el), None) => (t("game.hltb.change_match"), el),
                (None, _) if compat_ready => {
                    (t("game.hltb.find"), val(t("game.hltb.none_found"), true))
                }
                (None, _) => (t("game.kpi.hltb_legend"), val("—".into(), true)),
            };
            let h_c = cell(
                "kpi-hltb",
                "HowLongToBeat".into(),
                right(h_r_lbl),
                h_v,
                !compact,
            );
            if compat_ready {
                let (page, id, title) =
                    (cx.entity().downgrade(), self.id.clone(), game.title.clone());
                let f = move |_: &ClickEvent, w: &mut Window, cx: &mut gpui_kit::App| {
                    let p = page.clone();
                    let cb: crate::hltb_match::OnChosen = std::rc::Rc::new(move |w, cx| {
                        p.update(cx, |this, cx| this.reload_compat(w, cx)).ok();
                    });
                    crate::hltb_match::open_hltb_match_dialog(id.clone(), title.clone(), cb, w, cx);
                };
                click(h_c, t("game.hltb.change_match"), Box::new(f), cx)
            } else {
                h_c.into_any_element()
            }
        });
        let (cur, stars) = self.rating_stars("kpi-rating-star", &[self.ink.panel], cx);
        let badge = if cur > 0 {
            let (r, m) = (cur.to_string(), MAX_RATING.to_string());
            t_args("game.kpi.rating_value", &[("rating", &r), ("max", &m)])
        } else {
            t("game.kpi.unrated")
        };
        let (rl, rr) = (t("game.rating.label"), right(badge));
        let rt_c = cell("kpi-rating", rl, rr, stars, !compact);
        let cols = if compact {
            2
        } else if show_hltb {
            4
        } else {
            3
        };
        let mut g = div().id("game-kpi-strip");
        g = g.debug_selector(|| "game-kpi-strip".into());
        g = g
            .w_full()
            .min_w_0()
            .grid()
            .grid_cols(cols)
            .rounded(rems(0.75))
            .overflow_hidden()
            .bg(self.ink.panel)
            .border_1()
            .border_color(hairline);
        g = g.child(pt_c).child(ach_el).children(h_el);
        g.child(rt_c).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

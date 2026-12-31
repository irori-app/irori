//! Rendering for the large 10-foot Performance Studio modal (`Overlay::PerfStudio`).

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
mod layout;
use irori_ui::i18n::t;
use irori_ui::motion::rise_in;

use super::actions::PerfSnapshot;
use super::preview::render_perf_preview;
use super::rows::{RowControl, section_heading_before};
use super::{PerfRow, PerfTab};
use crate::BpTuningView;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::row_helpers::{
    bp_h_box, bp_muted, bp_subtext, bp_toggle_pill, bp_trunc, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{
    bp_modal_backdrop, bp_modal_surface, bp_section_cap, bp_stepper_control,
};

impl BpTuningView {
    pub(crate) fn render_perf_studio(
        &self,
        c: Colors,
        m: Metrics,
        hz: Option<u32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.perf_studio.as_ref() else {
            return div().into_any_element();
        };
        let is_dark = c.background.l < 0.5;
        let snap = self.perf_snapshot(cx);
        let rows = self.perf_studio_rows(cx);
        let active_ix = st.ix.min(rows.len().saturating_sub(1));
        let has_running = !irori_ui::backend(cx).running_games().is_empty();

        let compact = layout::compact(m.width, m.height);
        let header = self.performance_header(st, &snap, m, c, cx);
        let tab_rail = self.performance_tabs(st, has_running, compact, c, cx);

        // Keep one direct child per `PerfRow` so `st.scroll.scroll_to_item(st.ix)`
        // maps 1:1 to every navigable row even when section headings appear above it.
        let list_items: Vec<AnyElement> = if rows.is_empty() {
            vec![
                bp_muted(t("bigpicture.perf.linux_only"), c)
                    .p_6()
                    .text_base()
                    .into_any_element(),
            ]
        } else {
            rows.iter()
                .enumerate()
                .map(|(i, row)| {
                    let heading =
                        section_heading_before(st.tab, &st.scope, row, rows.get(i.wrapping_sub(1)));
                    let row_el = self.render_perf_row(
                        i,
                        row,
                        (i == active_ix && st.steam_confirm.is_none(), m.width < 45.),
                        &snap,
                        c,
                        cx,
                    );
                    match heading {
                        Some(title) => v_flex()
                            .flex_shrink_0()
                            .w_full()
                            .gap_1p5()
                            .child(
                                div().pt_2p5().px_3().child(
                                    bp_section_cap(title, c.muted_foreground)
                                        .pt_1p5()
                                        .border_t_1()
                                        .border_color(c.foreground.opacity(0.08)),
                                ),
                            )
                            .child(row_el)
                            .into_any_element(),
                        None => row_el,
                    }
                })
                .collect()
        };

        let controls = v_flex()
            .id("bp-perf-controls")
            .track_scroll(&st.scroll)
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_1p5()
            .pr_2()
            .overflow_y_scroll()
            .children(list_items);

        let visual = matches!(st.tab, PerfTab::Hud | PerfTab::FrameGen);
        let hint = rows.get(active_ix).and_then(|row| match row {
            PerfRow::HudPreset => Some(irori_ui_bigpicture::types::hud_preset_desc(
                snap.hud_profile.preset,
            )),
            PerfRow::SampleFps => Some(t("bigpicture.perf.sample_hint")),
            PerfRow::LsfgFlowScale => Some(t("bigpicture.perf.flow_hint")),
            _ => irori_ui_bigpicture::options_ui::perf_row_subtitle(row),
        });
        let preview = (!compact || st.preview_only).then(|| {
            div()
                .when(st.preview_only, |d| d.flex_1().max_w(rems(54.0)))
                .when(!st.preview_only, |d| {
                    d.w(rems(if visual { 31.0 } else { 22.5 }))
                        .max_w(rems(m.width * 0.39))
                        .flex_shrink_0()
                })
                .h_full()
                .child(render_perf_preview(st, &snap, c, hz, hint, cx))
        });
        let summary = (compact && !st.preview_only && visual)
            .then(|| super::preview::compact_summary(st, &snap, hz, c));
        let show_restart = has_running && st.restart_available(cx);
        let footer = self.render_perf_footer(st, show_restart, c, is_dark, cx);

        let modal_w = if compact {
            m.width - 1.6
        } else {
            (m.width * 0.90).clamp(48., 82.)
        };
        let modal_h = if compact {
            m.height - 3.5
        } else {
            (m.height * 0.85).min(46.)
        };
        let modal = bp_v_box(
            1.1,
            bp_modal_surface(c, 0.90, 0.96, cx),
            c.foreground.opacity(0.12),
        )
        .id("bp-perf-studio")
        .role(Role::Dialog)
        .aria_label(t("bigpicture.perf.title"))
        .relative()
        .w(rems(modal_w))
        .h(rems(modal_h))
        .p(rems(if compact { 0.75 } else { 1.4 }))
        .gap(rems(if compact { 0.55 } else { 0.9 }))
        .shadow_2xl()
        .child(header)
        .child(tab_rail)
        .children(summary)
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap_4()
                .justify_center()
                .map(|d| {
                    if st.preview_only {
                        d.children(preview)
                    } else if visual {
                        d.children(preview).child(controls)
                    } else {
                        d.child(controls).children(preview)
                    }
                }),
        )
        .children(footer)
        .when_some(self.render_perf_scope_picker(c, cx), |d, picker| {
            d.child(picker)
        });

        let modal_el = if irori_ui::style::reduce_motion(cx) {
            modal.into_any_element()
        } else {
            rise_in("bp-perf-studio-in", modal, 14.0)
        };
        bp_modal_backdrop(2.4, modal_el)
    }

    fn render_perf_footer(
        &self,
        st: &super::PerfStudioState,
        show_restart: bool,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(choice) = st.steam_confirm {
            let confirm_btn =
                |id: &'static str,
                 label: SharedString,
                 primary_selected: bool,
                 selected: bool,
                 on_click: irori_ui::components::RowClickFn| {
                    let (bg, bd, fg) = match (selected, primary_selected) {
                        (true, true) => (c.primary, c.primary, c.primary_foreground),
                        (true, false) => (
                            c.primary.opacity(0.24),
                            c.primary.opacity(0.85),
                            c.foreground,
                        ),
                        (false, true) => (c.foreground.opacity(0.08), c.border, c.foreground),
                        (false, false) => {
                            (c.foreground.opacity(0.08), c.border, c.muted_foreground)
                        }
                    };
                    bp_h_box(999.0, bg, bd)
                        .w_auto()
                        .id(id)
                        .px_3p5()
                        .h(rems(2.2))
                        .cursor_pointer()
                        .text_sm()
                        .text_color(fg)
                        .when(primary_selected, |d| d.font_bold())
                        .when(!primary_selected, |d| d.font_semibold())
                        .child(label)
                        .on_click(move |ev, window, cx| on_click(ev, window, cx))
                };
            return Some(
                bp_h_box(
                    0.8,
                    c.primary.opacity(if is_dark { 0.14 } else { 0.10 }),
                    c.primary.opacity(0.55),
                )
                .p_3()
                .justify_between()
                .gap_3()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(c.primary),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_medium()
                                .text_color(c.foreground)
                                .child(t("bigpicture.perf.steam_confirm_close")),
                        ),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .child(confirm_btn(
                            "bp-perf-steam-confirm-yes",
                            t("bigpicture.perf.steam_confirm_btn"),
                            true,
                            choice == 0,
                            Box::new(cx.listener(|this, _, window, cx| {
                                this.trigger_perf_steam_apply(true, cx);
                                this.refocus(window, cx);
                            })),
                        ))
                        .child(confirm_btn(
                            "bp-perf-steam-confirm-no",
                            t("bigpicture.hint.cancel"),
                            false,
                            choice == 1,
                            Box::new(cx.listener(|this, _, window, cx| {
                                if let Some(st) = this.perf_studio.as_mut() {
                                    st.steam_confirm = None;
                                }
                                this.refocus(window, cx);
                                cx.notify();
                            })),
                        )),
                )
                .into_any_element(),
            );
        }

        if st.busy_label.is_none() && st.status_msg.is_none() && !show_restart {
            return None;
        }
        Some(
            h_flex()
                .w_full()
                .pt_2p5()
                .border_t_1()
                .border_color(c.foreground.opacity(0.09))
                .justify_between()
                .items_center()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .min_w_0()
                        .flex_1()
                        .when_some(st.busy_label.clone(), |d, label| {
                            d.child(Spinner::new())
                                .child(div().text_sm().truncate().child(label))
                        })
                        .when(st.busy_label.is_none(), |d| {
                            d.when_some(st.status_msg.clone(), |d, (msg, is_err)| {
                                d.child(
                                    div()
                                        .text_sm()
                                        .truncate()
                                        .text_color(if is_err { c.danger } else { c.primary })
                                        .child(msg),
                                )
                            })
                        }),
                )
                .when(show_restart, |d| {
                    d.child(
                        h_flex()
                            .id("bp-perf-restart")
                            .px_4()
                            .h(rems(2.3))
                            .gap_2()
                            .items_center()
                            .rounded_full()
                            .bg(c.primary)
                            .text_color(c.primary_foreground)
                            .font_semibold()
                            .text_sm()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                            .child(Icon::new(IconName::RotateCw).small())
                            .child(t("bigpicture.perf.relaunch_game"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.perf_studio_restart_game(cx);
                                this.refocus(window, cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn quick_control(
        &self,
        ix: usize,
        row: &PerfRow,
        snap: &PerfSnapshot,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use irori_ui_bigpicture::performance::{QuickChoice, text_color};
        let choice = match row {
            PerfRow::LsfgModel => QuickChoice::Model(snap.lsfg.normalized_lsfg_model()),
            PerfRow::HudPreset => QuickChoice::Preset(snap.hud_profile.preset),
            PerfRow::HudTextColor => QuickChoice::Ink(text_color(&snap.hud_profile, cx)),
            PerfRow::HudPosition => QuickChoice::Position(snap.hud_profile.position),
            PerfRow::SampleFps => QuickChoice::Base(self.perf_studio.as_ref()?.sample_fps),
            PerfRow::LsfgMultiplier => {
                QuickChoice::Multiplier(snap.lsfg.multiplier, super::frame_multipliers(&snap.lsfg))
            }
            _ => return None,
        };
        let row = row.clone();
        Some(choice.render(
            c,
            cx.listener(move |this, step: &isize, window, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.ix = ix;
                }
                this.perf_studio_apply_row(row.clone(), *step, cx);
                this.refocus(window, cx);
            }),
        ))
    }

    fn render_perf_row(
        &self,
        ix: usize,
        row: &PerfRow,
        state: (bool, bool),
        snap: &PerfSnapshot,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let (focused, stacked) = state;
        let (label, control) = self.perf_row_meta(row, snap);
        let is_steam_apply = matches!(row, PerfRow::SteamApply);
        let is_rtss_status = matches!(row, PerfRow::RtssStatus);
        let rtss_subtitle = is_rtss_status.then(|| {
            let default_st = irori_services_media_tuning::rtss::RtssStatusSnapshot::default();
            let r = self
                .perf_studio
                .as_ref()
                .map(|s| &s.rtss_status)
                .unwrap_or(&default_st);
            super::rows::rtss_status_card_copy(r).1
        });
        let disabled_reason = match &control {
            RowControl::DisabledToggle { reason, .. } => Some(reason.clone()),
            _ => None,
        };
        let row_click = row.clone();

        let control_el: AnyElement = if let Some(strip) = self.quick_control(ix, row, snap, c, cx) {
            strip
        } else {
            match control {
                RowControl::Toggle(on) | RowControl::DisabledToggle { on, .. } => {
                    bp_toggle_pill(on, c)
                        .px_3()
                        .h(rems(1.75))
                        .flex()
                        .items_center()
                        .into_any_element()
                }
                RowControl::Stepper { label: val, fill } => {
                    bp_stepper_control(val, fill.map(|pct| (4.5, pct)), focused, c)
                }
                RowControl::Action {
                    label: badge,
                    installed,
                } => {
                    let (bg, fg, icon) = if is_rtss_status {
                        let has_path = self
                            .perf_studio
                            .as_ref()
                            .is_some_and(|s| s.rtss_status.detected_path.is_some());
                        let ic = if has_path {
                            IconName::ExternalLink
                        } else {
                            IconName::RefreshCw
                        };
                        if installed {
                            (c.primary.opacity(0.18), c.primary, ic)
                        } else {
                            (c.primary, c.primary_foreground, ic)
                        }
                    } else if installed {
                        (c.primary.opacity(0.18), c.primary, IconName::Check)
                    } else {
                        let ic = if *row == PerfRow::HudCustomize {
                            IconName::SlidersHorizontal
                        } else if is_steam_apply {
                            IconName::RefreshCw
                        } else {
                            IconName::Download
                        };
                        (c.primary, c.primary_foreground, ic)
                    };
                    h_flex()
                        .flex_shrink_0()
                        .px_3()
                        .h(rems(1.85))
                        .gap_1p5()
                        .items_center()
                        .rounded_full()
                        .bg(bg)
                        .text_xs()
                        .font_bold()
                        .text_color(fg)
                        .child(Icon::new(icon).xsmall())
                        .child(badge)
                        .into_any_element()
                }
            }
        };

        let is_disabled = disabled_reason.is_some();
        let sub_line = disabled_reason.or(rtss_subtitle).or_else(|| {
            (*row == PerfRow::HudPreset).then(|| super::hud_preset_label(snap.hud_profile.preset))
        });
        let has_subtitle = sub_line.is_some();
        let stacked = stacked
            && matches!(
                row,
                PerfRow::HudPreset
                    | PerfRow::HudPosition
                    | PerfRow::HudTextColor
                    | PerfRow::LsfgModel
                    | PerfRow::LsfgMultiplier
                    | PerfRow::SampleFps
            );
        let label_el: AnyElement = match sub_line {
            Some(reason) => v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().truncate().text_base().child(label.clone()))
                .child(bp_subtext(reason, c.muted_foreground).font_normal())
                .into_any_element(),
            None => bp_trunc(label.clone(), c.foreground)
                .text_base()
                .into_any_element(),
        };

        let (bg, bd, fg, hover_bg) = if focused {
            (
                c.primary.opacity(if is_dark { 0.22 } else { 0.15 }),
                c.primary.opacity(0.85),
                c.foreground,
                None,
            )
        } else if is_steam_apply || is_rtss_status {
            (
                c.primary.opacity(if is_dark { 0.12 } else { 0.08 }),
                c.primary.opacity(0.42),
                c.foreground,
                Some(c.primary.opacity(0.20)),
            )
        } else {
            (
                c.foreground.opacity(if is_dark { 0.03 } else { 0.02 }),
                gpui_kit::transparent_black(),
                c.foreground.opacity(0.9),
                Some(c.foreground.opacity(0.08)),
            )
        };
        bp_h_box(0.75, bg, bd)
            .id(SharedString::from(format!("bp-perf-row-{ix}")))
            .role(Role::MenuItem)
            .aria_label(label)
            .aria_selected(focused)
            .when(focused, |d| {
                d.border_2().aria_active_descendant().font_bold()
            })
            .when(!focused && (is_steam_apply || is_rtss_status), |d| {
                d.font_semibold()
            })
            // The scroll container can shrink every child to its minimum.
            // Account for both the label and the control in a stacked row.
            .flex_shrink_0()
            .min_h(rems(match (stacked, has_subtitle) {
                (true, true) => 6.25,
                (true, false) => 5.25,
                (false, true) => 3.6,
                (false, false) => 2.9,
            }))
            .px_4()
            .py_1p5()
            .gap_3()
            .justify_between()
            .text_color(fg)
            .cursor_pointer()
            .when(is_disabled && !focused, |d| d.opacity(0.62))
            .when_some(hover_bg, |d, hb| d.hover(move |s| s.bg(hb)))
            .map(|d| {
                if stacked {
                    d.flex_col()
                        .items_start()
                        .gap_1()
                        .py_2()
                        .child(div().w_full().flex_shrink_0().child(label_el))
                        .child(control_el)
                } else {
                    d.child(label_el).child(control_el)
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.ix = ix;
                }
                this.activate_perf_studio_row(row_click.clone(), cx);
                this.refocus(window, cx);
            }))
            .into_any_element()
    }
}

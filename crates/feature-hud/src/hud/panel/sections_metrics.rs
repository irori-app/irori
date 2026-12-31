use gpui_kit::component::{ActiveTheme as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
    rems,
};
use irori_settings_schema::{HudBackend, MangoHudProfile};
use irori_ui::components::{CapsuleBtn, divided_stack};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use irori_ui::settings_widgets::group_panel;

use super::helpers::{info_button, locked_metric_chip, metric_chip, metric_tip};
use super::{HudPanel, HudPanelScope};

use irori_ui_dialogs::perf::hud_metrics::{
    BAND_SPECS, BandSpec, Metric, MetricGate, supported_metric,
};

fn gate_allows(
    gate: MetricGate,
    show_wine: bool,
    show_battery: bool,
    is_rtss: bool,
    fallback: bool,
) -> bool {
    match gate {
        MetricGate::Wine => !is_rtss && (show_wine || fallback),
        MetricGate::MangoHudOnly => !is_rtss,
        MetricGate::DeviceBattery => show_battery || fallback,
        _ => true,
    }
}

pub(super) fn compute_band_counts(
    profile: &MangoHudProfile,
    show_wine: bool,
    has_battery: bool,
    is_rtss: bool,
) -> [(usize, usize); 4] {
    std::array::from_fn(|ix| {
        let (_, _, _, chips, footer) = BAND_SPECS[ix];
        let (mut on, mut total) = (0usize, 0usize);
        for &m in chips.iter().chain(footer.iter()) {
            let active = m.get(profile);
            if !gate_allows(m.gate(), show_wine, has_battery, is_rtss, active) {
                continue;
            }
            total += 1;
            let eff = match m.gate() {
                MetricGate::GpuLocked => profile.effective_gpu_stats(),
                MetricGate::CpuLocked => profile.effective_cpu_stats(),
                _ => active,
            };
            on += usize::from(eff);
        }
        (on, total)
    })
}

fn metric_for(field: &str) -> Option<Metric> {
    BAND_SPECS
        .iter()
        .flat_map(|b| b.3.iter().chain(b.4.iter()))
        .copied()
        .find(|m| m.id_and_key().1.split('.').next_back() == Some(field))
}
fn set_band_metrics(
    profile: &mut MangoHudProfile,
    band: &BandSpec,
    next: bool,
    on: bool,
    show_wine: bool,
    show_battery: bool,
    is_rtss: bool,
) {
    let before = profile.custom_snapshot();
    for &m in band.3.iter().chain(band.4.iter()) {
        if supported_metric(m, next) && gate_allows(m.gate(), show_wine, show_battery, is_rtss, !on)
        {
            m.set(profile, on);
        }
    }
    if profile.custom_snapshot() != before {
        profile.mark_custom();
    }
}

impl HudPanel {}
mod actions;
impl HudPanel {
    fn render_metric_chips(
        &self,
        metrics: &'static [Metric],
        show_wine: bool,
        show_battery: bool,
        is_rtss: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let profile = self.active_mangohud();
        let query = self.metric_search.read(cx).value().trim().to_lowercase();
        let (gpu_locked, cpu_locked) = (profile.gpu_stats_locked(), profile.cpu_stats_locked());

        h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(metrics.iter().filter_map(|&m| {
                if !supported_metric(m, self.next_layout(cx)) || !m.matches_query(&query) {
                    return None;
                }
                let (id, full_key) = m.id_and_key();
                let active = m.get(profile);
                let label = t(m.label_key());
                match m.gate() {
                    MetricGate::Wine if is_rtss || !(show_wine || active) => return None,
                    MetricGate::MangoHudOnly if is_rtss => return None,
                    MetricGate::DeviceBattery if !show_battery => return None,
                    MetricGate::GpuLocked if gpu_locked => {
                        return Some(locked_metric_chip(
                            id,
                            label,
                            t("settings.hud.metric.gpu_stats_locked"),
                            cx,
                        ));
                    }
                    MetricGate::CpuLocked if cpu_locked => {
                        return Some(locked_metric_chip(
                            id,
                            label,
                            t("settings.hud.metric.cpu_stats_locked"),
                            cx,
                        ));
                    }
                    _ => {}
                }
                let mut tip = metric_tip(full_key, m.help_key());
                if is_rtss && matches!(m, Metric::CpuTemp | Metric::CpuPower) {
                    tip =
                        SharedString::from(format!("{tip}\n{}", t("settings.hud.rtss.hwinfo_tip")));
                }
                Some(
                    metric_chip(
                        id,
                        label,
                        tip,
                        active,
                        cx.listener(move |this, _, w, cx| {
                            this.edit_mangohud(w, cx, |p| {
                                m.set(p, !m.get(p));
                                p.mark_custom();
                            });
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }))
    }

    fn render_band_card(
        &self,
        ix: usize,
        spec: &'static BandSpec,
        show_wine: bool,
        show_battery: bool,
        is_rtss: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let next_engine = self.next_layout(cx);
        let (on_count, total_count) = self.visible_counts(cx)[ix];
        let band_btn = |id: &'static str, key: &str, disabled: bool, on: bool| CapsuleBtn {
            size: Size::XSmall,
            disabled,
            on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.edit_mangohud(w, cx, |p| {
                    set_band_metrics(p, spec, next_engine, on, show_wine, show_battery, is_rtss)
                });
            }))),
            ..CapsuleBtn::ghost(id, t(key))
        };

        let dot = div()
            .size(rems(0.55))
            .flex_shrink_0()
            .rounded_full()
            .bg(match ix {
                2 => c.success,
                3 => c.primary,
                _ => self.display.band_dots[ix],
            })
            .border_1()
            .border_color(c.hairline);
        let count = div()
            .flex_shrink_0()
            .font_family(cx.theme().mono_font_family.clone())
            .text_xs()
            .text_color(c.muted)
            .child(format!("{on_count}/{total_count}"));
        let title_group = h_flex()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(dot)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_medium()
                    .child(t(spec.0)),
            )
            .child(count);
        let order = self.active_mangohud().ordered_groups();
        let pos = order.iter().position(|i| *i == ix).unwrap_or(ix);
        let actions = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_0p5()
            .children(
                [(-1, "↑"), (1, "↓")]
                    .into_iter()
                    .filter_map(|(step, label)| {
                        if self.fps_form.is_some() {
                            return None;
                        }
                        let next = pos
                            .checked_add_signed(step)
                            .filter(|n| *n < 4 && !is_rtss)?;
                        Some(CapsuleBtn {
                            size: Size::XSmall,
                            on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                                this.edit_mangohud(w, cx, |p| {
                                    let mut order = p.ordered_groups();
                                    order.swap(pos, next);
                                    p.metric_order = order.map(|n| n as u8).to_vec();
                                });
                            }))),
                            ..CapsuleBtn::outline(
                                [
                                    ["hud-gpu-up", "hud-gpu-down"],
                                    ["hud-cpu-up", "hud-cpu-down"],
                                    ["hud-fps-up", "hud-fps-down"],
                                    ["hud-extras-up", "hud-extras-down"],
                                ][ix][usize::from(step > 0)],
                                label.into(),
                            )
                        })
                    }),
            )
            .child(if on_count == total_count {
                band_btn(spec.2, "settings.hud.metrics.clear", false, false)
            } else {
                band_btn(spec.1, "settings.hud.metrics.all", false, true)
            });
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_2()
            .gap_y_1()
            .child(title_group)
            .when(self.metric_search.read(cx).value().trim().is_empty(), |h| {
                h.child(actions)
            });

        let footer = (!next_engine
            && spec.4.iter().any(|m| {
                m.matches_query(&self.metric_search.read(cx).value().trim().to_lowercase())
            })
            && !is_rtss)
            .then(|| {
                let expanded = self
                    .gamescope_metrics
                    .unwrap_or_else(|| self.fps_form.as_ref().is_none_or(|f| f.gamescope(cx)));
                let gs_label = h_flex()
                    .items_center()
                    .gap_1()
                    .child(CapsuleBtn {
                        icon: Some(if expanded {
                            gpui_kit::assets::IconName::ChevronDown
                        } else {
                            gpui_kit::assets::IconName::ChevronRight
                        }),
                        size: Size::XSmall,
                        on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                            this.gamescope_metrics = Some(!expanded);
                            cx.notify()
                        }))),
                        ..CapsuleBtn::ghost(
                            "hud-gs-toggle",
                            format!(
                                "{} · {}/{}",
                                t("settings.hud.metrics.gamescope_only"),
                                spec.4
                                    .iter()
                                    .filter(|m| m.get(self.active_mangohud()))
                                    .count(),
                                spec.4.len()
                            )
                            .into(),
                        )
                    })
                    .child(info_button(
                        "hud-metrics-gamescope-info",
                        t("settings.hud.metrics.gamescope_only_help"),
                    ));
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(c.hairline)
                    .gap_1p5()
                    .child(gs_label)
                    .when(expanded, |v| {
                        v.child(self.render_metric_chips(
                            spec.4,
                            show_wine,
                            show_battery,
                            is_rtss,
                            cx,
                        ))
                    })
            });

        let main_chips = if next_engine && !spec.4.is_empty() {
            self.render_metric_chips(spec.3, show_wine, show_battery, false, cx)
                .child(self.render_metric_chips(spec.4, show_wine, show_battery, false, cx))
        } else if is_rtss && !spec.4.is_empty() {
            self.render_metric_chips(spec.3, show_wine, show_battery, true, cx)
                .child(self.render_metric_chips(spec.4, show_wine, show_battery, true, cx))
        } else {
            self.render_metric_chips(spec.3, show_wine, show_battery, is_rtss, cx)
        };

        v_flex()
            .w_full()
            .min_w_0()
            .px_4()
            .py_3()
            .gap_2p5()
            .child(header)
            .child(main_chips)
            .when_some(footer, |col, extra| col.child(extra))
            .into_any_element()
    }

    pub(super) fn render_metrics_tab(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.active_mangohud();
        let is_rtss = self.backend == HudBackend::Rtss;
        let show_wine = !is_rtss
            && !matches!(
                self.scope,
                HudPanelScope::PerGame {
                    is_native_linux: true,
                    ..
                }
            );
        let show_battery = self.env.has_battery || p.device_battery;
        let query = self.metric_search.read(cx).value().trim().to_lowercase();
        let bands: Vec<AnyElement> = (if self.fps_form.is_some() {
            [0, 1, 2, 3]
        } else {
            p.ordered_groups()
        })
        .into_iter()
        .map(|ix| (ix, &BAND_SPECS[ix]))
        .filter(|(_, spec)| spec.3.iter().chain(spec.4).any(|m| m.matches_query(&query)))
        .map(|(ix, spec)| self.render_band_card(ix, spec, show_wine, show_battery, is_rtss, cx))
        .collect();

        if wide {
            let mut it = bands.into_iter();
            let pairs = [[it.next(), it.next()], [it.next(), it.next()]];
            v_flex()
                .w_full()
                .gap_3()
                .children(pairs.map(|pair| {
                    h_flex().w_full().items_stretch().gap_3().children(
                        pair.into_iter().flatten().map(|el| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(group_panel(cx).h_full().child(el))
                        }),
                    )
                }))
                .into_any_element()
        } else {
            group_panel(cx)
                .child(divided_stack(bands, cx))
                .into_any_element()
        }
    }
}

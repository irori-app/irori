use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div, rems,
};
use irori_core::MangoHudProfile;
use irori_ui::components::divided_stack;
use irori_ui::surface::hairline_color;

use crate::widgets::{CAPSULE_RADIUS, group_panel};

use super::helpers::{info_button, locked_metric_chip, metric_chip};
use super::labels::HudLabels;
use super::{HudPanel, HudPanelScope};

#[derive(Clone, Copy, PartialEq, Eq)]
enum MetricGate {
    Always,
    GpuLocked,
    CpuLocked,
    Wine,
    DeviceBattery,
}

struct MetricSpec {
    id: &'static str,
    label: fn(&HudLabels) -> &SharedString,
    help: fn(&HudLabels) -> &SharedString,
    get: fn(&MangoHudProfile) -> bool,
    set: fn(&mut MangoHudProfile, bool),
    gate: MetricGate,
}

struct BandSpec {
    title: fn(&HudLabels) -> &SharedString,
    all_id: &'static str,
    clear_id: &'static str,
    chips: &'static [MetricSpec],
    footer_chips: &'static [MetricSpec],
}

macro_rules! metric {
    ($id:literal, $label:ident, $help:ident, $field:ident) => {
        MetricSpec {
            id: $id,
            label: |l| &l.$label,
            help: |l| &l.$help,
            get: |p| p.$field,
            set: |p, on| p.$field = on,
            gate: MetricGate::Always,
        }
    };
    ($id:literal, $label:ident, $help:ident, $field:ident, $gate:expr) => {
        MetricSpec {
            id: $id,
            label: |l| &l.$label,
            help: |l| &l.$help,
            get: |p| p.$field,
            set: |p, on| p.$field = on,
            gate: $gate,
        }
    };
}

const GPU_METRICS: &[MetricSpec] = &[
    metric!(
        "hud-metric-gpu-stats",
        metric_gpu_stats,
        metric_gpu_stats_help,
        gpu_stats,
        MetricGate::GpuLocked
    ),
    metric!("hud-metric-vram", metric_vram, metric_vram_help, vram),
    metric!(
        "hud-metric-gpu-temp",
        metric_gpu_temp,
        metric_gpu_temp_help,
        gpu_temp
    ),
    metric!(
        "hud-metric-gpu-junction",
        metric_gpu_junction_temp,
        metric_gpu_junction_temp_help,
        gpu_junction_temp
    ),
    metric!(
        "hud-metric-gpu-mem-temp",
        metric_gpu_mem_temp,
        metric_gpu_mem_temp_help,
        gpu_mem_temp
    ),
    metric!(
        "hud-metric-gpu-clock",
        metric_gpu_core_clock,
        metric_gpu_core_clock_help,
        gpu_core_clock
    ),
    metric!(
        "hud-metric-gpu-mem-clock",
        metric_gpu_mem_clock,
        metric_gpu_mem_clock_help,
        gpu_mem_clock
    ),
    metric!(
        "hud-metric-gpu-power",
        metric_gpu_power,
        metric_gpu_power_help,
        gpu_power
    ),
    metric!(
        "hud-metric-gpu-fan",
        metric_gpu_fan,
        metric_gpu_fan_help,
        gpu_fan
    ),
];

const CPU_METRICS: &[MetricSpec] = &[
    metric!(
        "hud-metric-cpu-stats",
        metric_cpu_stats,
        metric_cpu_stats_help,
        cpu_stats,
        MetricGate::CpuLocked
    ),
    metric!(
        "hud-metric-core-load",
        metric_core_load,
        metric_core_load_help,
        core_load
    ),
    metric!(
        "hud-metric-cpu-temp",
        metric_cpu_temp,
        metric_cpu_temp_help,
        cpu_temp
    ),
    metric!(
        "hud-metric-cpu-mhz",
        metric_cpu_mhz,
        metric_cpu_mhz_help,
        cpu_mhz
    ),
    metric!(
        "hud-metric-cpu-power",
        metric_cpu_power,
        metric_cpu_power_help,
        cpu_power
    ),
    metric!("hud-metric-ram", metric_ram, metric_ram_help, ram),
];

const FPS_METRICS: &[MetricSpec] = &[
    metric!("hud-metric-fps", metric_fps, metric_fps_help, fps),
    metric!(
        "hud-metric-fps-avg",
        metric_fps_avg,
        metric_fps_avg_help,
        fps_avg
    ),
    metric!(
        "hud-metric-fps-1-low",
        metric_fps_1_low,
        metric_fps_1_low_help,
        fps_1_low
    ),
    metric!(
        "hud-metric-fps-0-1-low",
        metric_fps_0_1_low,
        metric_fps_0_1_low_help,
        fps_0_1_low
    ),
    metric!(
        "hud-metric-frametime",
        metric_frametime,
        metric_frametime_help,
        frametime
    ),
    metric!(
        "hud-metric-frame-timing",
        metric_frame_timing,
        metric_frame_timing_help,
        frame_timing
    ),
    metric!(
        "hud-metric-histogram",
        metric_histogram,
        metric_histogram_help,
        histogram
    ),
    metric!(
        "hud-metric-present-mode",
        metric_present_mode,
        metric_present_mode_help,
        present_mode
    ),
];

const RUNTIME_MAIN_METRICS: &[MetricSpec] = &[
    metric!(
        "hud-metric-resolution",
        metric_resolution,
        metric_resolution_help,
        resolution
    ),
    metric!(
        "hud-metric-gamemode",
        metric_gamemode,
        metric_gamemode_help,
        gamemode
    ),
    metric!(
        "hud-metric-throttling",
        metric_throttling_status,
        metric_throttling_status_help,
        throttling_status
    ),
    metric!(
        "hud-metric-wine",
        metric_wine,
        metric_wine_help,
        wine,
        MetricGate::Wine
    ),
    metric!(
        "hud-metric-winesync",
        metric_winesync,
        metric_winesync_help,
        winesync,
        MetricGate::Wine
    ),
    metric!(
        "hud-metric-device-battery",
        metric_device_battery,
        metric_device_battery_help,
        device_battery,
        MetricGate::DeviceBattery
    ),
    metric!(
        "hud-metric-battery",
        metric_gamepad_battery,
        metric_gamepad_battery_help,
        gamepad_battery
    ),
];

const GAMESCOPE_METRICS: &[MetricSpec] = &[
    metric!(
        "hud-metric-refresh-rate",
        metric_refresh_rate,
        metric_refresh_rate_help,
        refresh_rate
    ),
    metric!("hud-metric-fsr", metric_fsr, metric_fsr_help, fsr),
    metric!("hud-metric-hdr", metric_hdr, metric_hdr_help, hdr),
];

const BAND_SPECS: [BandSpec; 4] = [
    BandSpec {
        title: |l| &l.group_metrics_gpu,
        all_id: "hud-band-gpu-all",
        clear_id: "hud-band-gpu-clear",
        chips: GPU_METRICS,
        footer_chips: &[],
    },
    BandSpec {
        title: |l| &l.group_metrics_cpu,
        all_id: "hud-band-cpu-all",
        clear_id: "hud-band-cpu-clear",
        chips: CPU_METRICS,
        footer_chips: &[],
    },
    BandSpec {
        title: |l| &l.group_metrics_fps,
        all_id: "hud-band-fps-all",
        clear_id: "hud-band-fps-clear",
        chips: FPS_METRICS,
        footer_chips: &[],
    },
    BandSpec {
        title: |l| &l.group_metrics_runtime,
        all_id: "hud-band-runtime-all",
        clear_id: "hud-band-runtime-clear",
        chips: RUNTIME_MAIN_METRICS,
        footer_chips: GAMESCOPE_METRICS,
    },
];

fn set_band_metrics(
    profile: &mut MangoHudProfile,
    band: &BandSpec,
    on: bool,
    show_wine: bool,
    show_device_battery: bool,
) {
    let before = profile.custom_snapshot();
    for spec in band.chips.iter().chain(band.footer_chips.iter()) {
        let apply = match spec.gate {
            MetricGate::Wine => show_wine || !on,
            MetricGate::DeviceBattery => show_device_battery || !on,
            MetricGate::Always | MetricGate::GpuLocked | MetricGate::CpuLocked => true,
        };
        if apply {
            (spec.set)(profile, on);
        }
    }
    if profile.custom_snapshot() != before {
        profile.mark_custom();
    }
}

impl HudPanel {
    fn render_metric_chips(
        &self,
        specs: &'static [MetricSpec],
        show_wine: bool,
        show_device_battery: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let profile = self.active_mangohud();
        let gpu_locked = profile.gpu_stats_locked();
        let cpu_locked = profile.cpu_stats_locked();

        let mut row = h_flex().flex_wrap().gap_1p5();
        for spec in specs {
            let active = (spec.get)(profile);
            match spec.gate {
                MetricGate::Wine if !(show_wine || active) => continue,
                MetricGate::DeviceBattery if !show_device_battery => continue,
                MetricGate::GpuLocked if gpu_locked => {
                    row = row.child(locked_metric_chip(
                        spec.id,
                        (spec.label)(&self.labels).clone(),
                        self.labels.metric_gpu_stats_locked.clone(),
                        cx,
                    ));
                    continue;
                }
                MetricGate::CpuLocked if cpu_locked => {
                    row = row.child(locked_metric_chip(
                        spec.id,
                        (spec.label)(&self.labels).clone(),
                        self.labels.metric_cpu_stats_locked.clone(),
                        cx,
                    ));
                    continue;
                }
                _ => {}
            }
            let get = spec.get;
            let set = spec.set;
            row = row.child(metric_chip(
                spec.id,
                (spec.label)(&self.labels).clone(),
                (spec.help)(&self.labels).clone(),
                active,
                cx.listener(move |this, _, window, cx| {
                    this.edit_mangohud(window, cx, |p| {
                        set(p, !get(p));
                        p.mark_custom();
                    });
                }),
            ));
        }
        row
    }

    pub(super) fn render_metrics_tab(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, mono_font) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.mono_font_family.clone())
        };
        let border = hairline_color(cx);
        let p = self.active_mangohud();
        let show_wine = !matches!(
            self.scope,
            HudPanelScope::PerGame {
                is_native_linux: true,
                ..
            }
        );
        let show_device_battery = self.env.has_battery || p.device_battery;

        let mut bands: Vec<AnyElement> = Vec::with_capacity(BAND_SPECS.len());
        for (ix, spec) in BAND_SPECS.iter().enumerate() {
            let chips = self.render_metric_chips(spec.chips, show_wine, show_device_battery, cx);
            let footer = (!spec.footer_chips.is_empty()).then(|| {
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(border)
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(self.labels.metrics_gamescope_only.clone()),
                            )
                            .child(info_button(
                                "hud-metrics-gamescope-info",
                                self.labels.metrics_gamescope_only_help.clone(),
                            )),
                    )
                    .child(self.render_metric_chips(
                        spec.footer_chips,
                        show_wine,
                        show_device_battery,
                        cx,
                    ))
            });

            let (on_count, total_count) = self.display.band_counts[ix];
            let dot_color: Hsla = self.display.band_dots[ix];
            let count_badge = self.display.band_count_badges[ix].clone();

            let band_el = v_flex()
                .w_full()
                .min_w_0()
                .px_4()
                .py_3()
                .gap_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x_2()
                        .gap_y_1()
                        .child(
                            h_flex()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .size(rems(0.55))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(dot_color)
                                        .border_1()
                                        .border_color(border),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .font_medium()
                                        .child((spec.title)(&self.labels).clone()),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(mono_font.clone())
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(count_badge),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_0p5()
                                .child(
                                    Button::new(spec.all_id)
                                        .ghost()
                                        .xsmall()
                                        .rounded(CAPSULE_RADIUS)
                                        .disabled(on_count == total_count)
                                        .label(self.labels.metrics_all.clone())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.edit_mangohud(window, cx, |p| {
                                                set_band_metrics(
                                                    p,
                                                    spec,
                                                    true,
                                                    show_wine,
                                                    show_device_battery,
                                                );
                                            });
                                        })),
                                )
                                .child(
                                    Button::new(spec.clear_id)
                                        .ghost()
                                        .xsmall()
                                        .rounded(CAPSULE_RADIUS)
                                        .disabled(on_count == 0)
                                        .label(self.labels.metrics_clear.clone())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.edit_mangohud(window, cx, |p| {
                                                set_band_metrics(
                                                    p,
                                                    spec,
                                                    false,
                                                    show_wine,
                                                    show_device_battery,
                                                );
                                            });
                                        })),
                                ),
                        ),
                )
                .child(chips)
                .when_some(footer, |col, extra| col.child(extra))
                .into_any_element();
            bands.push(band_el);
        }

        if wide {
            let mut iter = bands.into_iter();
            let row_pair = |a: Option<AnyElement>, b: Option<AnyElement>, cx: &App| {
                h_flex()
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .when_some(a, |row, el| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(group_panel(cx).h_full().child(el)),
                        )
                    })
                    .when_some(b, |row, el| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(group_panel(cx).h_full().child(el)),
                        )
                    })
            };
            let first_row = row_pair(iter.next(), iter.next(), cx);
            let second_row = row_pair(iter.next(), iter.next(), cx);
            v_flex()
                .w_full()
                .gap_3()
                .child(first_row)
                .child(second_row)
                .into_any_element()
        } else {
            group_panel(cx)
                .child(divided_stack(bands, cx))
                .into_any_element()
        }
    }
}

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum MetricGate {
    Always,
    GpuLocked,
    CpuLocked,
    Wine,
    MangoHudOnly,
    DeviceBattery,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    GpuStats,
    Vram,
    GpuTemp,
    GpuJunction,
    GpuMemTemp,
    GpuClock,
    GpuMemClock,
    GpuPower,
    GpuFan,
    CpuStats,
    CoreLoad,
    CpuTemp,
    CpuMhz,
    CpuPower,
    Ram,
    Fps,
    FpsAvg,
    Fps1Low,
    Fps01Low,
    Frametime,
    FrameTiming,
    Histogram,
    PresentMode,
    Resolution,
    Gamemode,
    Throttling,
    Wine,
    Winesync,
    DeviceBattery,
    GamepadBattery,
    RefreshRate,
    Fsr,
    Hdr,
}

impl Metric {
    const fn id_and_key(self) -> (&'static str, &'static str) {
        match self {
            Self::GpuStats => ("hud-metric-gpu-stats", "settings.hud.metric.gpu_stats"),
            Self::Vram => ("hud-metric-vram", "settings.hud.metric.vram"),
            Self::GpuTemp => ("hud-metric-gpu-temp", "settings.hud.metric.gpu_temp"),
            Self::GpuJunction => (
                "hud-metric-gpu-junction",
                "settings.hud.metric.gpu_junction_temp",
            ),
            Self::GpuMemTemp => (
                "hud-metric-gpu-mem-temp",
                "settings.hud.metric.gpu_mem_temp",
            ),
            Self::GpuClock => ("hud-metric-gpu-clock", "settings.hud.metric.gpu_core_clock"),
            Self::GpuMemClock => (
                "hud-metric-gpu-mem-clock",
                "settings.hud.metric.gpu_mem_clock",
            ),
            Self::GpuPower => ("hud-metric-gpu-power", "settings.hud.metric.gpu_power"),
            Self::GpuFan => ("hud-metric-gpu-fan", "settings.hud.metric.gpu_fan"),
            Self::CpuStats => ("hud-metric-cpu-stats", "settings.hud.metric.cpu_stats"),
            Self::CoreLoad => ("hud-metric-core-load", "settings.hud.metric.core_load"),
            Self::CpuTemp => ("hud-metric-cpu-temp", "settings.hud.metric.cpu_temp"),
            Self::CpuMhz => ("hud-metric-cpu-mhz", "settings.hud.metric.cpu_mhz"),
            Self::CpuPower => ("hud-metric-cpu-power", "settings.hud.metric.cpu_power"),
            Self::Ram => ("hud-metric-ram", "settings.hud.metric.ram"),
            Self::Fps => ("hud-metric-fps", "settings.hud.metric.fps"),
            Self::FpsAvg => ("hud-metric-fps-avg", "settings.hud.metric.fps_avg"),
            Self::Fps1Low => ("hud-metric-fps-1-low", "settings.hud.metric.fps_1_low"),
            Self::Fps01Low => ("hud-metric-fps-0-1-low", "settings.hud.metric.fps_0_1_low"),
            Self::Frametime => ("hud-metric-frametime", "settings.hud.metric.frametime"),
            Self::FrameTiming => (
                "hud-metric-frame-timing",
                "settings.hud.metric.frame_timing",
            ),
            Self::Histogram => ("hud-metric-histogram", "settings.hud.metric.histogram"),
            Self::PresentMode => (
                "hud-metric-present-mode",
                "settings.hud.metric.present_mode",
            ),
            Self::Resolution => ("hud-metric-resolution", "settings.hud.metric.resolution"),
            Self::Gamemode => ("hud-metric-gamemode", "settings.hud.metric.gamemode"),
            Self::Throttling => (
                "hud-metric-throttling",
                "settings.hud.metric.throttling_status",
            ),
            Self::Wine => ("hud-metric-wine", "settings.hud.metric.wine"),
            Self::Winesync => ("hud-metric-winesync", "settings.hud.metric.winesync"),
            Self::DeviceBattery => (
                "hud-metric-device-battery",
                "settings.hud.metric.device_battery",
            ),
            Self::GamepadBattery => ("hud-metric-battery", "settings.hud.metric.gamepad_battery"),
            Self::RefreshRate => (
                "hud-metric-refresh-rate",
                "settings.hud.metric.refresh_rate",
            ),
            Self::Fsr => ("hud-metric-fsr", "settings.hud.metric.fsr"),
            Self::Hdr => ("hud-metric-hdr", "settings.hud.metric.hdr"),
        }
    }

    const fn label_key(self) -> &'static str {
        match self {
            Self::Vram => "settings.hud.metric.vram_short",
            Self::GpuTemp => "settings.hud.metric.gpu_temp_short",
            Self::GpuJunction => "settings.hud.metric.gpu_junction_temp_short",
            Self::GpuMemTemp => "settings.hud.metric.gpu_mem_temp_short",
            Self::GpuClock => "settings.hud.metric.gpu_core_clock_short",
            Self::GpuPower => "settings.hud.metric.gpu_power_short",
            Self::GpuFan => "settings.hud.metric.gpu_fan_short",
            Self::CoreLoad => "settings.hud.metric.core_load_short",
            Self::CpuTemp => "settings.hud.metric.cpu_temp_short",
            Self::CpuMhz => "settings.hud.metric.cpu_mhz_short",
            Self::CpuPower => "settings.hud.metric.cpu_power_short",
            Self::Ram => "settings.hud.metric.ram_short",
            Self::Histogram => "settings.hud.metric.histogram_short",
            Self::Gamemode => "settings.hud.metric.gamemode_short",
            Self::Throttling => "settings.hud.metric.throttling_status_short",
            Self::Wine => "settings.hud.metric.wine_short",
            Self::Winesync => "settings.hud.metric.winesync_short",
            Self::Fsr => "settings.hud.metric.fsr_short",
            Self::Hdr => "settings.hud.metric.hdr_short",
            _ => self.id_and_key().1,
        }
    }

    const fn help_key(self) -> &'static str {
        match self {
            Self::GpuStats => "settings.hud.metric.gpu_stats_help",
            Self::Vram => "settings.hud.metric.vram_help",
            Self::GpuTemp => "settings.hud.metric.gpu_temp_help",
            Self::GpuJunction => "settings.hud.metric.gpu_junction_temp_help",
            Self::GpuMemTemp => "settings.hud.metric.gpu_mem_temp_help",
            Self::GpuClock => "settings.hud.metric.gpu_core_clock_help",
            Self::GpuMemClock => "settings.hud.metric.gpu_mem_clock_help",
            Self::GpuPower => "settings.hud.metric.gpu_power_help",
            Self::GpuFan => "settings.hud.metric.gpu_fan_help",
            Self::CpuStats => "settings.hud.metric.cpu_stats_help",
            Self::CoreLoad => "settings.hud.metric.core_load_help",
            Self::CpuTemp => "settings.hud.metric.cpu_temp_help",
            Self::CpuMhz => "settings.hud.metric.cpu_mhz_help",
            Self::CpuPower => "settings.hud.metric.cpu_power_help",
            Self::Ram => "settings.hud.metric.ram_help",
            Self::Fps => "settings.hud.metric.fps_help",
            Self::FpsAvg => "settings.hud.metric.fps_avg_help",
            Self::Fps1Low => "settings.hud.metric.fps_1_low_help",
            Self::Fps01Low => "settings.hud.metric.fps_0_1_low_help",
            Self::Frametime => "settings.hud.metric.frametime_help",
            Self::FrameTiming => "settings.hud.metric.frame_timing_help",
            Self::Histogram => "settings.hud.metric.histogram_help",
            Self::PresentMode => "settings.hud.metric.present_mode_help",
            Self::Resolution => "settings.hud.metric.resolution_help",
            Self::Gamemode => "settings.hud.metric.gamemode_help",
            Self::Throttling => "settings.hud.metric.throttling_status_help",
            Self::Wine => "settings.hud.metric.wine_help",
            Self::Winesync => "settings.hud.metric.winesync_help",
            Self::DeviceBattery => "settings.hud.metric.device_battery_help",
            Self::GamepadBattery => "settings.hud.metric.gamepad_battery_help",
            Self::RefreshRate => "settings.hud.metric.refresh_rate_help",
            Self::Fsr => "settings.hud.metric.fsr_help",
            Self::Hdr => "settings.hud.metric.hdr_help",
        }
    }

    const fn gate(self) -> MetricGate {
        match self {
            Self::GpuStats => MetricGate::GpuLocked,
            Self::CpuStats => MetricGate::CpuLocked,
            Self::Wine | Self::Winesync => MetricGate::Wine,
            Self::PresentMode | Self::Gamemode | Self::Fsr => MetricGate::MangoHudOnly,
            Self::DeviceBattery => MetricGate::DeviceBattery,
            _ => MetricGate::Always,
        }
    }

    fn matches_query(self, q: &str) -> bool {
        q.is_empty()
            || self.id_and_key().0.contains(q)
            || t(self.label_key()).to_lowercase().contains(q)
            || t(self.id_and_key().1).to_lowercase().contains(q)
            || (self == Self::GpuJunction && "junction hotspot".contains(q))
            || (self == Self::GpuMemTemp && "vram temp".contains(q))
    }
    fn get(self, p: &MangoHudProfile) -> bool {
        match self {
            Self::GpuStats => p.gpu_stats,
            Self::Vram => p.vram,
            Self::GpuTemp => p.gpu_temp,
            Self::GpuJunction => p.gpu_junction_temp,
            Self::GpuMemTemp => p.gpu_mem_temp,
            Self::GpuClock => p.gpu_core_clock,
            Self::GpuMemClock => p.gpu_mem_clock,
            Self::GpuPower => p.gpu_power,
            Self::GpuFan => p.gpu_fan,
            Self::CpuStats => p.cpu_stats,
            Self::CoreLoad => p.core_load,
            Self::CpuTemp => p.cpu_temp,
            Self::CpuMhz => p.cpu_mhz,
            Self::CpuPower => p.cpu_power,
            Self::Ram => p.ram,
            Self::Fps => p.fps,
            Self::FpsAvg => p.fps_avg,
            Self::Fps1Low => p.fps_1_low,
            Self::Fps01Low => p.fps_0_1_low,
            Self::Frametime => p.frametime,
            Self::FrameTiming => p.frame_timing,
            Self::Histogram => p.histogram,
            Self::PresentMode => p.present_mode,
            Self::Resolution => p.resolution,
            Self::Gamemode => p.gamemode,
            Self::Throttling => p.throttling_status,
            Self::Wine => p.wine,
            Self::Winesync => p.winesync,
            Self::DeviceBattery => p.device_battery,
            Self::GamepadBattery => p.gamepad_battery,
            Self::RefreshRate => p.refresh_rate,
            Self::Fsr => p.fsr,
            Self::Hdr => p.hdr,
        }
    }

    fn set(self, p: &mut MangoHudProfile, v: bool) {
        match self {
            Self::GpuStats => p.gpu_stats = v,
            Self::Vram => p.vram = v,
            Self::GpuTemp => p.gpu_temp = v,
            Self::GpuJunction => p.gpu_junction_temp = v,
            Self::GpuMemTemp => p.gpu_mem_temp = v,
            Self::GpuClock => p.gpu_core_clock = v,
            Self::GpuMemClock => p.gpu_mem_clock = v,
            Self::GpuPower => p.gpu_power = v,
            Self::GpuFan => p.gpu_fan = v,
            Self::CpuStats => p.cpu_stats = v,
            Self::CoreLoad => p.core_load = v,
            Self::CpuTemp => p.cpu_temp = v,
            Self::CpuMhz => p.cpu_mhz = v,
            Self::CpuPower => p.cpu_power = v,
            Self::Ram => p.ram = v,
            Self::Fps => p.fps = v,
            Self::FpsAvg => p.fps_avg = v,
            Self::Fps1Low => p.fps_1_low = v,
            Self::Fps01Low => p.fps_0_1_low = v,
            Self::Frametime => p.frametime = v,
            Self::FrameTiming => p.frame_timing = v,
            Self::Histogram => p.histogram = v,
            Self::PresentMode => p.present_mode = v,
            Self::Resolution => p.resolution = v,
            Self::Gamemode => p.gamemode = v,
            Self::Throttling => p.throttling_status = v,
            Self::Wine => p.wine = v,
            Self::Winesync => p.winesync = v,
            Self::DeviceBattery => p.device_battery = v,
            Self::GamepadBattery => p.gamepad_battery = v,
            Self::RefreshRate => p.refresh_rate = v,
            Self::Fsr => p.fsr = v,
            Self::Hdr => p.hdr = v,
        }
    }
}

type BandSpec = (
    &'static str,
    &'static str,
    &'static str,
    &'static [Metric],
    &'static [Metric],
);

const BAND_SPECS: [BandSpec; 4] = {
    use Metric as M;
    [
        (
            "settings.hud.group.metrics_gpu",
            "hud-band-gpu-all",
            "hud-band-gpu-clear",
            &[
                M::GpuStats,
                M::Vram,
                M::GpuTemp,
                M::GpuJunction,
                M::GpuMemTemp,
                M::GpuClock,
                M::GpuMemClock,
                M::GpuPower,
                M::GpuFan,
            ],
            &[],
        ),
        (
            "settings.hud.group.metrics_cpu",
            "hud-band-cpu-all",
            "hud-band-cpu-clear",
            &[
                M::CpuStats,
                M::CoreLoad,
                M::CpuTemp,
                M::CpuMhz,
                M::CpuPower,
                M::Ram,
            ],
            &[],
        ),
        (
            "settings.hud.group.metrics_fps",
            "hud-band-fps-all",
            "hud-band-fps-clear",
            &[
                M::Fps,
                M::FpsAvg,
                M::Fps1Low,
                M::Fps01Low,
                M::Frametime,
                M::FrameTiming,
                M::Histogram,
                M::PresentMode,
            ],
            &[],
        ),
        (
            "settings.hud.group.metrics_runtime",
            "hud-band-runtime-all",
            "hud-band-runtime-clear",
            &[
                M::Resolution,
                M::Gamemode,
                M::Throttling,
                M::Wine,
                M::Winesync,
                M::DeviceBattery,
                M::GamepadBattery,
            ],
            &[M::RefreshRate, M::Fsr, M::Hdr],
        ),
    ]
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
fn supported_metric(m: Metric, next: bool) -> bool {
    !next
        || !matches!(
            m,
            Metric::CoreLoad
                | Metric::FpsAvg
                | Metric::Fps1Low
                | Metric::Fps01Low
                | Metric::Histogram
                | Metric::PresentMode
                | Metric::Throttling
                | Metric::DeviceBattery
                | Metric::GamepadBattery
                | Metric::RefreshRate
                | Metric::Fsr
        )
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

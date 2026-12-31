//! Dedicated 2-column 10-foot MangoHud Customizer modal (`Overlay::HudCustomizer`)
//! pairing categorized controller-first controls on the left with a pinned live
//! MangoHud preview and `LB`/`RB` preset switcher on the right.

mod render;

use gpui_kit::assets::IconName;
use gpui_kit::{Context, ScrollHandle, SharedString};
use irori_settings_schema::{HudOrientation, HudPreset, MangoHudProfile};
use irori_ui::i18n::t;

use super::apply::mark_custom_preset;
use super::rows::hud_position_label;
use super::{
    step_bg_alpha, step_font_scale, step_hud_orientation, step_hud_position_six,
    step_hud_preset_all,
};
use crate::BpTuningView;
use crate::picker::{PerfChoiceRow, PerfSliderRow, PickerKind};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Overlay;

/// Live state for `Overlay::HudCustomizer`.
#[derive(Default)]
pub struct HudCustomizerState {
    from_studio: bool,
    pub ix: usize,
    pub scroll: ScrollHandle,
}

/// Interactive row inside `Overlay::HudCustomizer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudCustomRow {
    Orientation,
    Position,
    FontScale,
    BgAlpha,
    CompactMode,
    Fps,
    Frametime,
    FrametimeGraph,
    Fps1Low,
    FpsAvg,
    GpuLoad,
    GpuTemp,
    GpuPower,
    GpuClocks,
    Vram,
    CpuLoad,
    CpuTemp,
    CpuPower,
    Ram,
    Battery,
    Resolution,
    WineProton,
    WineSync,
    PresentMode,
    Fsr,
    Hdr,
    GameModeStatus,
    Throttling,
}

struct HudToggleSpec {
    row: HudCustomRow,
    icon: IconName,
    label: &'static str,
    get: fn(&MangoHudProfile) -> bool,
    toggle: fn(&mut MangoHudProfile),
}

const fn toggle_spec(
    row: HudCustomRow,
    icon: IconName,
    label: &'static str,
    get: fn(&MangoHudProfile) -> bool,
    toggle: fn(&mut MangoHudProfile),
) -> HudToggleSpec {
    HudToggleSpec {
        row,
        icon,
        label,
        get,
        toggle,
    }
}

const HUD_TOGGLES: &[HudToggleSpec] = &[
    toggle_spec(
        HudCustomRow::CompactMode,
        IconName::SlidersHorizontal,
        "bigpicture.perf.hud_compact",
        |p| p.hud_compact,
        |p| p.hud_compact = !p.hud_compact,
    ),
    toggle_spec(
        HudCustomRow::Fps,
        IconName::Gauge,
        "bigpicture.perf.metric.fps_counter",
        |p| p.fps,
        |p| p.fps = !p.fps,
    ),
    toggle_spec(
        HudCustomRow::Frametime,
        IconName::ChartColumn,
        "bigpicture.perf.metric.frametime",
        |p| p.frametime,
        |p| p.frametime = !p.frametime,
    ),
    toggle_spec(
        HudCustomRow::FrametimeGraph,
        IconName::ChartColumn,
        "bigpicture.perf.metric.frametime_graph",
        |p| p.frame_timing,
        |p| {
            p.frame_timing = !p.frame_timing;
            if p.frame_timing {
                p.frametime = true;
            }
        },
    ),
    toggle_spec(
        HudCustomRow::Fps1Low,
        IconName::Gauge,
        "bigpicture.perf.metric.fps_low",
        |p| p.fps_1_low,
        |p| p.fps_1_low = !p.fps_1_low,
    ),
    toggle_spec(
        HudCustomRow::FpsAvg,
        IconName::Gauge,
        "bigpicture.perf.metric.fps_avg",
        |p| p.fps_avg,
        |p| p.fps_avg = !p.fps_avg,
    ),
    toggle_spec(
        HudCustomRow::GpuLoad,
        IconName::Gpu,
        "bigpicture.perf.metric.gpu",
        |p| p.gpu_stats,
        |p| p.gpu_stats = !p.gpu_stats,
    ),
    toggle_spec(
        HudCustomRow::GpuTemp,
        IconName::Gpu,
        "bigpicture.perf.metric.gpu_temp",
        |p| p.gpu_temp || p.gpu_junction_temp,
        |p| {
            let next = !(p.gpu_temp || p.gpu_junction_temp);
            p.gpu_temp = next;
            if !next {
                p.gpu_junction_temp = false;
            }
        },
    ),
    toggle_spec(
        HudCustomRow::GpuPower,
        IconName::Gpu,
        "bigpicture.perf.metric.gpu_power",
        |p| p.gpu_power,
        |p| p.gpu_power = !p.gpu_power,
    ),
    toggle_spec(
        HudCustomRow::GpuClocks,
        IconName::Gpu,
        "bigpicture.perf.metric.gpu_clocks",
        |p| p.gpu_core_clock || p.gpu_mem_clock,
        |p| {
            let next = !(p.gpu_core_clock || p.gpu_mem_clock);
            p.gpu_core_clock = next;
            p.gpu_mem_clock = next;
        },
    ),
    toggle_spec(
        HudCustomRow::Vram,
        IconName::Gpu,
        "VRAM",
        |p| p.vram,
        |p| p.vram = !p.vram,
    ),
    toggle_spec(
        HudCustomRow::CpuLoad,
        IconName::Cpu,
        "bigpicture.perf.metric.cpu",
        |p| p.cpu_stats,
        |p| p.cpu_stats = !p.cpu_stats,
    ),
    toggle_spec(
        HudCustomRow::CpuTemp,
        IconName::Cpu,
        "bigpicture.perf.metric.cpu_temp",
        |p| p.cpu_temp,
        |p| p.cpu_temp = !p.cpu_temp,
    ),
    toggle_spec(
        HudCustomRow::CpuPower,
        IconName::Cpu,
        "bigpicture.perf.metric.cpu_power",
        |p| p.cpu_power,
        |p| p.cpu_power = !p.cpu_power,
    ),
    toggle_spec(
        HudCustomRow::Ram,
        IconName::MemoryStick,
        "RAM",
        |p| p.ram,
        |p| p.ram = !p.ram,
    ),
    toggle_spec(
        HudCustomRow::Battery,
        IconName::BatteryFull,
        "bigpicture.perf.metric.battery",
        |p| p.device_battery || p.gamepad_battery,
        |p| {
            let next = !(p.device_battery || p.gamepad_battery);
            p.device_battery = next;
            p.gamepad_battery = next;
        },
    ),
    toggle_spec(
        HudCustomRow::Resolution,
        IconName::Monitor,
        "bigpicture.perf.metric.resolution",
        |p| p.resolution,
        |p| p.resolution = !p.resolution,
    ),
    toggle_spec(
        HudCustomRow::WineProton,
        IconName::Layers,
        "Wine / Proton",
        |p| p.wine,
        |p| p.wine = !p.wine,
    ),
    toggle_spec(
        HudCustomRow::WineSync,
        IconName::Layers,
        "Wine sync",
        |p| p.winesync,
        |p| p.winesync = !p.winesync,
    ),
    toggle_spec(
        HudCustomRow::PresentMode,
        IconName::Monitor,
        "Present mode",
        |p| p.present_mode,
        |p| p.present_mode = !p.present_mode,
    ),
    toggle_spec(
        HudCustomRow::Fsr,
        IconName::Monitor,
        "FSR",
        |p| p.fsr,
        |p| p.fsr = !p.fsr,
    ),
    toggle_spec(
        HudCustomRow::Hdr,
        IconName::Monitor,
        "HDR",
        |p| p.hdr,
        |p| p.hdr = !p.hdr,
    ),
    toggle_spec(
        HudCustomRow::GameModeStatus,
        IconName::Flame,
        "GameMode",
        |p| p.gamemode,
        |p| p.gamemode = !p.gamemode,
    ),
    toggle_spec(
        HudCustomRow::Throttling,
        IconName::TriangleAlert,
        "Throttling",
        |p| p.throttling_status,
        |p| p.throttling_status = !p.throttling_status,
    ),
];

fn find_toggle(row: HudCustomRow) -> Option<&'static HudToggleSpec> {
    HUD_TOGGLES.iter().find(|s| s.row == row)
}

impl HudCustomRow {
    pub const ALL: [Self; 28] = [
        Self::Orientation,
        Self::Position,
        Self::FontScale,
        Self::BgAlpha,
        Self::CompactMode,
        Self::Fps,
        Self::Frametime,
        Self::FrametimeGraph,
        Self::Fps1Low,
        Self::FpsAvg,
        Self::GpuLoad,
        Self::GpuTemp,
        Self::GpuPower,
        Self::GpuClocks,
        Self::Vram,
        Self::CpuLoad,
        Self::CpuTemp,
        Self::CpuPower,
        Self::Ram,
        Self::Battery,
        Self::Resolution,
        Self::WineProton,
        Self::WineSync,
        Self::PresentMode,
        Self::Fsr,
        Self::Hdr,
        Self::GameModeStatus,
        Self::Throttling,
    ];

    pub fn visible(orientation: HudOrientation) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|row| {
                if orientation == HudOrientation::Horizontal && *row == Self::Position {
                    return false;
                }
                if cfg!(target_os = "windows")
                    && matches!(
                        row,
                        Self::WineProton
                            | Self::WineSync
                            | Self::PresentMode
                            | Self::Fsr
                            | Self::GameModeStatus
                    )
                {
                    return false;
                }
                true
            })
            .collect()
    }

    pub(super) fn section_header(self) -> Option<&'static str> {
        match self {
            Self::Orientation => Some("bigpicture.perf.hud_sec.layout"),
            Self::Fps => Some("bigpicture.perf.hud_sec.fps"),
            Self::GpuLoad => Some("bigpicture.perf.hud_sec.gpu"),
            Self::CpuLoad => Some("bigpicture.perf.hud_sec.cpu"),
            Self::Battery => Some("bigpicture.perf.hud_sec.system"),
            _ => None,
        }
    }

    pub(super) fn icon(self) -> IconName {
        find_toggle(self).map_or(IconName::SlidersHorizontal, |s| s.icon)
    }

    pub(super) fn label(self) -> SharedString {
        if let Some(spec) = find_toggle(self) {
            return if spec.label.starts_with("bigpicture.") {
                t(spec.label)
            } else {
                SharedString::new_static(spec.label)
            };
        }
        t(match self {
            Self::Orientation => "bigpicture.perf.orientation",
            Self::Position => "bigpicture.perf.position",
            Self::FontScale => "bigpicture.perf.font_size",
            Self::BgAlpha => "bigpicture.perf.opacity",
            _ => "bigpicture.perf.orientation",
        })
    }
}

pub(super) enum HudControl {
    Toggle(bool),
    Stepper(SharedString),
}

pub(super) fn hud_row_control(row: HudCustomRow, p: &MangoHudProfile) -> HudControl {
    if let Some(spec) = find_toggle(row) {
        return HudControl::Toggle((spec.get)(p));
    }
    HudControl::Stepper(match row {
        HudCustomRow::Orientation => t(match p.orientation {
            HudOrientation::Vertical => "bigpicture.perf.vertical",
            HudOrientation::Horizontal => "bigpicture.perf.horizontal",
        }),
        HudCustomRow::Position => hud_position_label(p.position),
        HudCustomRow::FontScale => SharedString::from(format!("{:.0}%", p.font_scale * 100.0)),
        HudCustomRow::BgAlpha => SharedString::from(format!("{:.0}%", p.background_alpha * 100.0)),
        _ => SharedString::default(),
    })
}

/// Count how many metric toggles are currently enabled on `p`.
pub(crate) fn active_hud_metric_count(p: &MangoHudProfile) -> usize {
    HUD_TOGGLES
        .iter()
        .filter(|s| s.row != HudCustomRow::CompactMode && (s.get)(p))
        .count()
}

impl BpTuningView {
    pub(crate) fn open_hud_customizer(&mut self, cx: &mut Context<Self>) {
        self.hud_customizer = Some(HudCustomizerState {
            from_studio: self.current_overlay(cx) == Some(Overlay::PerfStudio),
            ..Default::default()
        });
        self.set_overlay(Some(Overlay::HudCustomizer), cx);
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::MenuOpen, cx);
        cx.notify();
    }

    pub(crate) fn close_hud_customizer(&mut self, cx: &mut Context<Self>) {
        let from_studio = self.hud_customizer.take().is_some_and(|s| s.from_studio);
        if self.current_overlay(cx) == Some(Overlay::HudCustomizer) {
            self.set_overlay(from_studio.then_some(Overlay::PerfStudio), cx);
        }
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Back, cx);
        cx.notify();
    }

    pub(crate) fn apply_hud_custom_row(
        &mut self,
        row: HudCustomRow,
        step: isize,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
        self.mutate_hud_profile(
            false,
            None,
            move |p| {
                if let Some(spec) = find_toggle(row) {
                    (spec.toggle)(p);
                    mark_custom_preset(p);
                    return;
                }
                match row {
                    HudCustomRow::Orientation => {
                        p.orientation = step_hud_orientation(p.orientation);
                        if matches!(p.preset, HudPreset::Custom | HudPreset::CustomHorizontal) {
                            mark_custom_preset(p);
                        }
                    }
                    HudCustomRow::Position => p.position = step_hud_position_six(p.position, step),
                    HudCustomRow::FontScale => p.font_scale = step_font_scale(p.font_scale, step),
                    HudCustomRow::BgAlpha => {
                        p.background_alpha = step_bg_alpha(p.background_alpha, step);
                    }
                    _ => {}
                }
            },
            false,
            cx,
        );
    }

    pub(crate) fn step_hud_customizer_preset(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
        self.mutate_hud_profile(
            false,
            Some(false),
            move |p| p.apply_preset(step_hud_preset_all(p.preset, delta)),
            true,
            cx,
        );
    }

    pub(crate) fn reset_hud_customizer(&mut self, cx: &mut Context<Self>) {
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
        self.mutate_hud_profile(
            false,
            Some(false),
            |p| {
                let (keep_fps, keep_vsync) = (p.fps_limit, p.vsync);
                *p = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
                p.fps_limit = keep_fps;
                p.vsync = keep_vsync;
            },
            true,
            cx,
        );
    }

    pub(crate) fn activate_hud_custom_row(&mut self, row: HudCustomRow, cx: &mut Context<Self>) {
        match row {
            HudCustomRow::Orientation => self.open_picker(
                PickerKind::PerfChoice {
                    row: PerfChoiceRow::HudOrientation,
                },
                cx,
            ),
            HudCustomRow::Position => self.open_picker(
                PickerKind::PerfChoice {
                    row: PerfChoiceRow::HudPosition,
                },
                cx,
            ),
            HudCustomRow::FontScale => self.open_slider_picker(PerfSliderRow::FontScale, cx),
            HudCustomRow::BgAlpha => self.open_slider_picker(PerfSliderRow::BgAlpha, cx),
            _ => self.apply_hud_custom_row(row, 1, cx),
        }
    }

    pub(crate) fn hud_customizer_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) {
        let rows = HudCustomRow::visible(self.perf_snapshot(cx).hud_profile.orientation);
        let last = rows.len().saturating_sub(1);
        let ix = self.hud_customizer.as_ref().map_or(0, |s| s.ix).min(last);
        match input {
            GamepadInput::Up | GamepadInput::Down => {
                if let Some(st) = self.hud_customizer.as_mut() {
                    st.ix = if input == GamepadInput::Up {
                        ix.saturating_sub(1)
                    } else {
                        (ix + 1).min(last)
                    };
                    st.scroll.scroll_to_item(st.ix);
                }
                cx.notify();
            }
            GamepadInput::Confirm => {
                if let Some(&row) = rows.get(ix) {
                    self.activate_hud_custom_row(row, cx);
                }
            }
            GamepadInput::PrevPage => self.step_hud_customizer_preset(-1, cx),
            GamepadInput::NextPage => self.step_hud_customizer_preset(1, cx),
            GamepadInput::Alt => self.reset_hud_customizer(cx),
            GamepadInput::Back | GamepadInput::Menu => self.close_hud_customizer(cx),
            _ => {}
        }
    }
}

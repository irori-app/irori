//! Dedicated 2-column 10-foot MangoHud Customizer modal (`Overlay::HudCustomizer`)
//! pairing categorized controller-first controls on the left with a pinned live
//! MangoHud preview and `LB`/`RB` preset switcher on the right.

mod render;

use gpui_kit::assets::IconName;
use gpui_kit::{Context, ScrollHandle, SharedString};
use irori_core::{HudOrientation, HudPosition, HudPreset, MangoHudProfile};
use irori_ui::i18n::t;

use super::apply::mark_custom_preset;
use super::{
    step_bg_alpha, step_font_scale, step_hud_orientation, step_hud_position_six,
    step_hud_preset_all,
};
use crate::gamepad::GamepadInput;
use crate::view::{BigPictureView, Overlay};

/// Live state for `Overlay::HudCustomizer`.
#[derive(Default)]
pub(crate) struct HudCustomizerState {
    pub(crate) ix: usize,
    pub(crate) scroll: ScrollHandle,
}

/// Interactive row inside `Overlay::HudCustomizer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HudCustomRow {
    // Layout
    Orientation,
    Position,
    FontScale,
    BgAlpha,
    CompactMode,
    // FPS & Pacing
    Fps,
    Frametime,
    FrametimeGraph,
    Fps1Low,
    FpsAvg,
    // GPU
    GpuLoad,
    GpuTemp,
    GpuPower,
    GpuClocks,
    Vram,
    // CPU & Memory
    CpuLoad,
    CpuTemp,
    CpuPower,
    Ram,
    // System & Runtime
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

impl HudCustomRow {
    pub(crate) const ALL: [Self; 28] = [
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

    pub(crate) fn visible(orientation: HudOrientation) -> Vec<Self> {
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
        match self {
            Self::Orientation
            | Self::Position
            | Self::FontScale
            | Self::BgAlpha
            | Self::CompactMode => IconName::SlidersHorizontal,
            Self::Fps | Self::Fps1Low | Self::FpsAvg => IconName::Gauge,
            Self::Frametime | Self::FrametimeGraph => IconName::ChartColumn,
            Self::GpuLoad | Self::GpuTemp | Self::GpuPower | Self::GpuClocks | Self::Vram => {
                IconName::Gpu
            }
            Self::CpuLoad | Self::CpuTemp | Self::CpuPower => IconName::Cpu,
            Self::Ram => IconName::MemoryStick,
            Self::Battery => IconName::BatteryFull,
            Self::Resolution | Self::Hdr | Self::PresentMode | Self::Fsr => IconName::Monitor,
            Self::WineProton | Self::WineSync => IconName::Layers,
            Self::GameModeStatus => IconName::Flame,
            Self::Throttling => IconName::TriangleAlert,
        }
    }

    pub(super) fn label(self) -> SharedString {
        match self {
            Self::Orientation => t("bigpicture.perf.orientation"),
            Self::Position => t("bigpicture.perf.position"),
            Self::FontScale => t("bigpicture.perf.font_size"),
            Self::BgAlpha => t("bigpicture.perf.opacity"),
            Self::CompactMode => t("bigpicture.perf.hud_compact"),
            Self::Fps => t("bigpicture.perf.metric.fps_counter"),
            Self::Frametime => t("bigpicture.perf.metric.frametime"),
            Self::FrametimeGraph => t("bigpicture.perf.metric.frametime_graph"),
            Self::Fps1Low => t("bigpicture.perf.metric.fps_low"),
            Self::FpsAvg => t("bigpicture.perf.metric.fps_avg"),
            Self::GpuLoad => t("bigpicture.perf.metric.gpu"),
            Self::GpuTemp => t("bigpicture.perf.metric.gpu_temp"),
            Self::GpuPower => t("bigpicture.perf.metric.gpu_power"),
            Self::GpuClocks => t("bigpicture.perf.metric.gpu_clocks"),
            Self::Vram => SharedString::new_static("VRAM"),
            Self::CpuLoad => t("bigpicture.perf.metric.cpu"),
            Self::CpuTemp => t("bigpicture.perf.metric.cpu_temp"),
            Self::CpuPower => t("bigpicture.perf.metric.cpu_power"),
            Self::Ram => SharedString::new_static("RAM"),
            Self::Battery => t("bigpicture.perf.metric.battery"),
            Self::Resolution => t("bigpicture.perf.metric.resolution"),
            Self::WineProton => SharedString::new_static("Wine / Proton"),
            Self::WineSync => SharedString::new_static("Wine sync"),
            Self::PresentMode => SharedString::new_static("Present mode"),
            Self::Fsr => SharedString::new_static("FSR"),
            Self::Hdr => SharedString::new_static("HDR"),
            Self::GameModeStatus => SharedString::new_static("GameMode"),
            Self::Throttling => SharedString::new_static("Throttling"),
        }
    }
}

pub(super) enum HudControl {
    Toggle(bool),
    Stepper(SharedString),
}

fn hud_position_label(pos: HudPosition) -> SharedString {
    t(match pos {
        HudPosition::TopLeft => "bigpicture.perf.pos.top_left",
        HudPosition::TopCenter => "bigpicture.perf.pos.top_center",
        HudPosition::TopRight => "bigpicture.perf.pos.top_right",
        HudPosition::BottomLeft => "bigpicture.perf.pos.bottom_left",
        HudPosition::BottomCenter => "bigpicture.perf.pos.bottom_center",
        HudPosition::BottomRight => "bigpicture.perf.pos.bottom_right",
        HudPosition::MiddleLeft => "bigpicture.perf.pos.middle_left",
        HudPosition::MiddleRight => "bigpicture.perf.pos.middle_right",
    })
}

pub(super) fn hud_row_control(row: HudCustomRow, p: &MangoHudProfile) -> HudControl {
    match row {
        HudCustomRow::Orientation => HudControl::Stepper(t(match p.orientation {
            HudOrientation::Vertical => "bigpicture.perf.vertical",
            HudOrientation::Horizontal => "bigpicture.perf.horizontal",
        })),
        HudCustomRow::Position => HudControl::Stepper(hud_position_label(p.position)),
        HudCustomRow::FontScale => {
            HudControl::Stepper(SharedString::from(format!("{:.0}%", p.font_scale * 100.0)))
        }
        HudCustomRow::BgAlpha => HudControl::Stepper(SharedString::from(format!(
            "{:.0}%",
            p.background_alpha * 100.0
        ))),
        HudCustomRow::CompactMode => HudControl::Toggle(p.hud_compact),
        HudCustomRow::Fps => HudControl::Toggle(p.fps),
        HudCustomRow::Frametime => HudControl::Toggle(p.frametime),
        HudCustomRow::FrametimeGraph => HudControl::Toggle(p.frame_timing),
        HudCustomRow::Fps1Low => HudControl::Toggle(p.fps_1_low),
        HudCustomRow::FpsAvg => HudControl::Toggle(p.fps_avg),
        HudCustomRow::GpuLoad => HudControl::Toggle(p.gpu_stats),
        HudCustomRow::GpuTemp => HudControl::Toggle(p.gpu_temp || p.gpu_junction_temp),
        HudCustomRow::GpuPower => HudControl::Toggle(p.gpu_power),
        HudCustomRow::GpuClocks => HudControl::Toggle(p.gpu_core_clock || p.gpu_mem_clock),
        HudCustomRow::Vram => HudControl::Toggle(p.vram),
        HudCustomRow::CpuLoad => HudControl::Toggle(p.cpu_stats),
        HudCustomRow::CpuTemp => HudControl::Toggle(p.cpu_temp),
        HudCustomRow::CpuPower => HudControl::Toggle(p.cpu_power),
        HudCustomRow::Ram => HudControl::Toggle(p.ram),
        HudCustomRow::Battery => HudControl::Toggle(p.device_battery || p.gamepad_battery),
        HudCustomRow::Resolution => HudControl::Toggle(p.resolution),
        HudCustomRow::WineProton => HudControl::Toggle(p.wine),
        HudCustomRow::WineSync => HudControl::Toggle(p.winesync),
        HudCustomRow::PresentMode => HudControl::Toggle(p.present_mode),
        HudCustomRow::Fsr => HudControl::Toggle(p.fsr),
        HudCustomRow::Hdr => HudControl::Toggle(p.hdr),
        HudCustomRow::GameModeStatus => HudControl::Toggle(p.gamemode),
        HudCustomRow::Throttling => HudControl::Toggle(p.throttling_status),
    }
}

/// Count how many metric toggles are currently enabled on `p`.
pub(crate) fn active_hud_metric_count(p: &MangoHudProfile) -> usize {
    let flags = [
        p.fps,
        p.frametime,
        p.frame_timing,
        p.fps_1_low,
        p.fps_avg,
        p.gpu_stats,
        p.gpu_temp || p.gpu_junction_temp,
        p.gpu_power,
        p.gpu_core_clock || p.gpu_mem_clock,
        p.vram,
        p.cpu_stats,
        p.cpu_temp,
        p.cpu_power,
        p.ram,
        p.device_battery || p.gamepad_battery,
        p.resolution,
        p.wine,
        p.winesync,
        p.present_mode,
        p.fsr,
        p.hdr,
        p.gamemode,
        p.throttling_status,
    ];
    flags.into_iter().filter(|&on| on).count()
}

impl BigPictureView {
    pub(crate) fn open_hud_customizer(&mut self, cx: &mut Context<Self>) {
        self.hud_customizer = Some(HudCustomizerState::default());
        self.overlay = Some(Overlay::HudCustomizer);
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        cx.notify();
    }

    pub(crate) fn close_hud_customizer(&mut self, cx: &mut Context<Self>) {
        self.hud_customizer = None;
        if self.overlay == Some(Overlay::HudCustomizer) {
            self.overlay = None;
        }
        self.emit_cue(crate::nav_sound::Cue::Back, cx);
        cx.notify();
    }

    pub(crate) fn apply_hud_custom_row(
        &mut self,
        row: HudCustomRow,
        step: isize,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        self.mutate_hud_profile(
            false,
            None,
            move |p| match row {
                HudCustomRow::Orientation => {
                    p.orientation = step_hud_orientation(p.orientation);
                    if matches!(p.preset, HudPreset::Custom | HudPreset::CustomHorizontal) {
                        mark_custom_preset(p);
                    }
                }
                HudCustomRow::Position => {
                    p.position = step_hud_position_six(p.position, step);
                }
                HudCustomRow::FontScale => {
                    p.font_scale = step_font_scale(p.font_scale, step);
                }
                HudCustomRow::BgAlpha => {
                    p.background_alpha = step_bg_alpha(p.background_alpha, step);
                }
                HudCustomRow::CompactMode => {
                    p.hud_compact = !p.hud_compact;
                    mark_custom_preset(p);
                }
                HudCustomRow::Fps => {
                    p.fps = !p.fps;
                    mark_custom_preset(p);
                }
                HudCustomRow::Frametime => {
                    p.frametime = !p.frametime;
                    mark_custom_preset(p);
                }
                HudCustomRow::FrametimeGraph => {
                    p.frame_timing = !p.frame_timing;
                    if p.frame_timing {
                        p.frametime = true;
                    }
                    mark_custom_preset(p);
                }
                HudCustomRow::Fps1Low => {
                    p.fps_1_low = !p.fps_1_low;
                    mark_custom_preset(p);
                }
                HudCustomRow::FpsAvg => {
                    p.fps_avg = !p.fps_avg;
                    mark_custom_preset(p);
                }
                HudCustomRow::GpuLoad => {
                    p.gpu_stats = !p.gpu_stats;
                    mark_custom_preset(p);
                }
                HudCustomRow::GpuTemp => {
                    let next = !(p.gpu_temp || p.gpu_junction_temp);
                    p.gpu_temp = next;
                    if !next {
                        p.gpu_junction_temp = false;
                    }
                    mark_custom_preset(p);
                }
                HudCustomRow::GpuPower => {
                    p.gpu_power = !p.gpu_power;
                    mark_custom_preset(p);
                }
                HudCustomRow::GpuClocks => {
                    let next = !(p.gpu_core_clock || p.gpu_mem_clock);
                    p.gpu_core_clock = next;
                    p.gpu_mem_clock = next;
                    mark_custom_preset(p);
                }
                HudCustomRow::Vram => {
                    p.vram = !p.vram;
                    mark_custom_preset(p);
                }
                HudCustomRow::CpuLoad => {
                    p.cpu_stats = !p.cpu_stats;
                    mark_custom_preset(p);
                }
                HudCustomRow::CpuTemp => {
                    p.cpu_temp = !p.cpu_temp;
                    mark_custom_preset(p);
                }
                HudCustomRow::CpuPower => {
                    p.cpu_power = !p.cpu_power;
                    mark_custom_preset(p);
                }
                HudCustomRow::Ram => {
                    p.ram = !p.ram;
                    mark_custom_preset(p);
                }
                HudCustomRow::Battery => {
                    let next = !(p.device_battery || p.gamepad_battery);
                    p.device_battery = next;
                    p.gamepad_battery = next;
                    mark_custom_preset(p);
                }
                HudCustomRow::Resolution => {
                    p.resolution = !p.resolution;
                    mark_custom_preset(p);
                }
                HudCustomRow::WineProton => {
                    p.wine = !p.wine;
                    mark_custom_preset(p);
                }
                HudCustomRow::WineSync => {
                    p.winesync = !p.winesync;
                    mark_custom_preset(p);
                }
                HudCustomRow::PresentMode => {
                    p.present_mode = !p.present_mode;
                    mark_custom_preset(p);
                }
                HudCustomRow::Fsr => {
                    p.fsr = !p.fsr;
                    mark_custom_preset(p);
                }
                HudCustomRow::Hdr => {
                    p.hdr = !p.hdr;
                    mark_custom_preset(p);
                }
                HudCustomRow::GameModeStatus => {
                    p.gamemode = !p.gamemode;
                    mark_custom_preset(p);
                }
                HudCustomRow::Throttling => {
                    p.throttling_status = !p.throttling_status;
                    mark_custom_preset(p);
                }
            },
            false,
            cx,
        );
    }

    pub(crate) fn step_hud_customizer_preset(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        self.mutate_hud_profile(
            false,
            Some(false),
            move |p| {
                let next = step_hud_preset_all(p.preset, delta);
                p.apply_preset(next);
            },
            true,
            cx,
        );
    }

    pub(crate) fn reset_hud_customizer(&mut self, cx: &mut Context<Self>) {
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        self.mutate_hud_profile(
            false,
            Some(false),
            |p| {
                let keep_fps = p.fps_limit;
                let keep_vsync = p.vsync;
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
                crate::view::picker::PickerKind::PerfChoice {
                    row: crate::view::picker::PerfChoiceRow::HudOrientation,
                },
                cx,
            ),
            HudCustomRow::Position => self.open_picker(
                crate::view::picker::PickerKind::PerfChoice {
                    row: crate::view::picker::PerfChoiceRow::HudPosition,
                },
                cx,
            ),
            HudCustomRow::FontScale => {
                self.open_slider_picker(crate::view::picker::PerfSliderRow::FontScale, cx)
            }
            HudCustomRow::BgAlpha => {
                self.open_slider_picker(crate::view::picker::PerfSliderRow::BgAlpha, cx)
            }
            _ => self.apply_hud_custom_row(row, 1, cx),
        }
    }

    pub(crate) fn hud_customizer_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) {
        let rows = HudCustomRow::visible(self.perf_snapshot(cx).hud_profile.orientation);
        let last = rows.len().saturating_sub(1);
        let ix = self.hud_customizer.as_ref().map_or(0, |s| s.ix).min(last);
        match input {
            GamepadInput::Up => {
                if let Some(st) = self.hud_customizer.as_mut() {
                    st.ix = ix.saturating_sub(1);
                    st.scroll.scroll_to_item(st.ix);
                }
                cx.notify();
            }
            GamepadInput::Down => {
                if let Some(st) = self.hud_customizer.as_mut() {
                    st.ix = (ix + 1).min(last);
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

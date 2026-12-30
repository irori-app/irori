//! `MangoHudProfile` schema and MangoHud/RTSS configuration generation.

use serde::{Deserialize, Serialize};

use super::{
    CustomPresetSnapshot, DEFAULT_FPS_COLOR_HIGH, DEFAULT_FPS_COLOR_LOW, DEFAULT_TOGGLE_HUD,
    DEFAULT_TOGGLE_LOGGING, DEFAULT_TOGGLE_PRESET, FpsLimitMethod, GpuSelection, HudColorPalette,
    HudOrientation, HudPosition, HudPreset, HudVsync, MAX_FPS_COLOR_THRESHOLD,
    MIN_FPS_COLOR_THRESHOLD, ThemeHudColors, default_fps_color_high, default_fps_color_low,
};

/// Complete MangoHud configuration managed by Irori.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MangoHudProfile {
    pub preset: HudPreset,
    /// Display order of GPU, CPU, frame pacing and runtime blocks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub metric_order: Vec<u8>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub value_colors: std::collections::BTreeMap<String, String>,
    pub ungrouped: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reading_order: Vec<u8>,
    /// Stable Next metric IDs, including temporarily hidden sensors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next_order: Vec<u8>,
    /// Flow horizontal Next groups onto additional rows at display width.
    pub next_auto_wrap: bool,

    // GPU group
    pub gpu_stats: bool,
    pub gpu_temp: bool,
    pub gpu_junction_temp: bool,
    pub gpu_mem_temp: bool,
    pub gpu_core_clock: bool,
    pub gpu_mem_clock: bool,
    pub gpu_power: bool,
    pub gpu_fan: bool,
    pub vram: bool,

    // CPU & Memory group
    pub cpu_stats: bool,
    pub core_load: bool,
    pub cpu_temp: bool,
    pub cpu_mhz: bool,
    pub cpu_power: bool,
    pub ram: bool,

    // FPS & Frame Pacing group
    pub fps: bool,
    pub fps_use_label: bool,
    pub fps_avg: bool,
    pub fps_1_low: bool,
    pub fps_0_1_low: bool,
    pub frametime: bool,
    pub frame_timing: bool,
    pub histogram: bool,
    pub present_mode: bool,

    // Runtime, Display & Battery group
    pub resolution: bool,
    pub refresh_rate: bool,
    pub wine: bool,
    pub winesync: bool,
    pub fsr: bool,
    pub hdr: bool,
    pub gamemode: bool,
    pub throttling_status: bool,
    pub device_battery: bool,
    pub gamepad_battery: bool,

    // Layout & Shortcut
    pub position: HudPosition,
    pub orientation: HudOrientation,
    pub round_corners: u8,
    pub hud_compact: bool,
    pub hud_no_margin: bool,
    pub font_scale: f32,
    pub background_alpha: f32,
    pub alpha: f32,
    pub toggle_hud: String,
    pub toggle_preset: String,
    pub no_display: bool,

    // Benchmark CSV logging
    pub benchmark_logging: bool,
    pub toggle_logging: String,
    pub log_output_folder: String,

    // Frame Limiter & VSync
    pub fps_limit: Option<u32>,
    pub fps_limit_method: FpsLimitMethod,
    pub vsync: HudVsync,

    // Colors & Theme
    pub palette: HudColorPalette,
    pub custom_colors: ThemeHudColors,
    pub fps_color_change: bool,
    #[serde(default = "default_fps_color_low")]
    pub fps_color_low: u32,
    #[serde(default = "default_fps_color_high")]
    pub fps_color_high: u32,

    // Hardware selection and labels
    pub gpu_selection: GpuSelection,
    pub gpu_label_override: String,
    pub cpu_label_override: String,

    // Linux OpenGL wrapper (`mangohud` LD_PRELOAD), enabled by default for both
    // native Linux and Wine/Proton games. Opt out per game if a title conflicts
    // with LD_PRELOAD.
    #[serde(default)]
    pub disable_opengl_wrapper: bool,
    pub mangohud_dlsym: bool,

    /// Last manual selection made under [`HudPreset::Custom`] (vertical).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_custom: Option<CustomPresetSnapshot>,
    /// Last manual selection made under [`HudPreset::CustomHorizontal`] (horizontal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_custom_horizontal: Option<CustomPresetSnapshot>,
}

impl Default for MangoHudProfile {
    fn default() -> Self {
        Self::from_preset(HudPreset::BalancedGaming)
    }
}

impl MangoHudProfile {
    /// Return each group once, including groups added after the saved profile.
    pub fn ordered_groups(&self) -> [usize; 4] {
        let mut order = [0; 4];
        let mut count = 0;
        for ix in self
            .metric_order
            .iter()
            .copied()
            .chain(0..4)
            .map(usize::from)
        {
            if ix < 4 && !order[..count].contains(&ix) {
                order[count] = ix;
                count += 1;
            }
        }
        order
    }
    /// Reading IDs 0..3 match group IDs. VRAM and RAM can move independently.
    pub fn ordered_readings(&self) -> Vec<u8> {
        let mut ids = Vec::with_capacity(6);
        if self.ungrouped {
            for &id in &self.reading_order {
                if id < 6 && !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        for g in self.ordered_groups() {
            for id in [g as u8, g as u8 + 4] {
                if id < 6 && !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        ids
    }
    pub fn move_reading(&mut self, from: u8, to: u8) {
        let group = |id: u8| if id >= 4 { id - 4 } else { id };
        let (mut order, from, to) = if self.ungrouped {
            (self.ordered_readings(), from, to)
        } else {
            (
                self.ordered_groups().map(|g| g as u8).to_vec(),
                group(from),
                group(to),
            )
        };
        if let (Some(i), Some(j)) = (
            order.iter().position(|v| *v == from),
            order.iter().position(|v| *v == to),
        ) {
            order.remove(i);
            order.insert(j, from);
            if self.ungrouped {
                self.reading_order = order;
            } else {
                self.metric_order = order;
            }
        }
    }
    pub fn from_preset(preset: HudPreset) -> Self {
        let mut profile = Self {
            preset,
            metric_order: Vec::new(),
            value_colors: Default::default(),
            ungrouped: false,
            reading_order: Vec::new(),
            next_order: Vec::new(),
            next_auto_wrap: false,
            gpu_stats: false,
            gpu_temp: false,
            gpu_junction_temp: false,
            gpu_mem_temp: false,
            gpu_core_clock: false,
            gpu_mem_clock: false,
            gpu_power: false,
            gpu_fan: false,
            vram: false,
            cpu_stats: false,
            core_load: false,
            cpu_temp: false,
            cpu_mhz: false,
            cpu_power: false,
            ram: false,
            fps: true,
            fps_use_label: false,
            fps_avg: false,
            fps_1_low: false,
            fps_0_1_low: false,
            frametime: false,
            frame_timing: false,
            histogram: false,
            present_mode: false,
            resolution: false,
            refresh_rate: false,
            wine: false,
            winesync: false,
            fsr: false,
            hdr: false,
            gamemode: false,
            throttling_status: false,
            device_battery: false,
            gamepad_battery: false,
            position: HudPosition::TopLeft,
            orientation: HudOrientation::Vertical,
            round_corners: 8,
            hud_compact: false,
            hud_no_margin: false,
            font_scale: 1.0,
            background_alpha: 0.5,
            alpha: 1.0,
            toggle_hud: DEFAULT_TOGGLE_HUD.into(),
            toggle_preset: DEFAULT_TOGGLE_PRESET.into(),
            no_display: false,
            benchmark_logging: false,
            toggle_logging: DEFAULT_TOGGLE_LOGGING.into(),
            log_output_folder: String::new(),
            fps_limit: None,
            fps_limit_method: FpsLimitMethod::Late,
            vsync: HudVsync::Default,
            palette: HudColorPalette::MangoHudDefault,
            custom_colors: ThemeHudColors::default(),
            fps_color_change: false,
            fps_color_low: DEFAULT_FPS_COLOR_LOW,
            fps_color_high: DEFAULT_FPS_COLOR_HIGH,
            gpu_selection: GpuSelection::AutoDedicated,
            gpu_label_override: String::new(),
            cpu_label_override: String::new(),
            disable_opengl_wrapper: false,
            mangohud_dlsym: true,
            saved_custom: None,
            saved_custom_horizontal: None,
        };
        profile.apply_preset(preset);
        profile
    }

    /// Whether Linux launches should wrap the game with the `mangohud` command
    /// (`LD_PRELOAD`) so OpenGL games (native Linux and Wine/Proton) also show
    /// the HUD alongside Vulkan/DXVK/VKD3D titles.
    pub const fn uses_opengl_wrapper(&self) -> bool {
        !self.disable_opengl_wrapper
    }

    /// Apply a preset's metric and layout toggles while preserving the user's
    /// hotkey, GPU selection, custom labels, palette and OpenGL wrapper choice.
    ///
    /// Leaving [`HudPreset::Custom`] or [`HudPreset::CustomHorizontal`] stores
    /// the current selection in its dedicated slot, and choosing it again
    /// restores that selection.
    pub fn apply_preset(&mut self, preset: HudPreset) {
        if self.preset == HudPreset::Custom && preset != HudPreset::Custom {
            let mut snapshot = self.custom_snapshot();
            snapshot.orientation = HudOrientation::Vertical;
            self.saved_custom = Some(snapshot);
        } else if self.preset == HudPreset::CustomHorizontal
            && preset != HudPreset::CustomHorizontal
        {
            let mut snapshot = self.custom_snapshot();
            snapshot.orientation = HudOrientation::Horizontal;
            self.saved_custom_horizontal = Some(snapshot);
        }

        if preset == HudPreset::Custom {
            self.preset = HudPreset::Custom;
            if let Some(mut snapshot) = self.saved_custom.clone() {
                snapshot.orientation = HudOrientation::Vertical;
                self.restore_custom_snapshot(&snapshot);
                self.saved_custom = Some(snapshot);
            } else {
                self.orientation = HudOrientation::Vertical;
                self.saved_custom = Some(self.custom_snapshot());
            }
            return;
        }

        if preset == HudPreset::CustomHorizontal {
            self.preset = HudPreset::CustomHorizontal;
            if let Some(mut snapshot) = self.saved_custom_horizontal.clone() {
                snapshot.orientation = HudOrientation::Horizontal;
                self.restore_custom_snapshot(&snapshot);
                self.saved_custom_horizontal = Some(snapshot);
            } else {
                self.reset_metric_toggles();
                self.apply_horizontal_compact_metrics();
                self.saved_custom_horizontal = Some(self.custom_snapshot());
            }
            return;
        }

        self.preset = preset;
        self.reset_metric_toggles();

        match preset {
            HudPreset::MinimalFps => {
                self.fps = true;
                self.frametime = true;
                self.orientation = HudOrientation::Vertical;
                self.hud_compact = true;
            }
            HudPreset::HorizontalCompact => {
                self.apply_horizontal_compact_metrics();
            }
            HudPreset::BalancedGaming => {
                self.gpu_stats = true;
                self.gpu_junction_temp = true;
                self.gpu_power = true;
                self.vram = true;
                self.cpu_stats = true;
                self.cpu_temp = true;
                self.ram = true;
                self.fps = true;
                self.fps_1_low = true;
                self.frametime = true;
                self.frame_timing = true;
                self.orientation = HudOrientation::Vertical;
                self.hud_compact = false;
            }
            HudPreset::FullDiagnostics => {
                self.gpu_stats = true;
                self.gpu_temp = true;
                self.gpu_junction_temp = true;
                self.gpu_mem_temp = true;
                self.gpu_core_clock = true;
                self.gpu_mem_clock = true;
                self.gpu_power = true;
                self.gpu_fan = true;
                self.vram = true;
                self.cpu_stats = true;
                self.cpu_temp = true;
                self.cpu_mhz = true;
                self.cpu_power = true;
                self.ram = true;
                self.fps = true;
                self.fps_avg = true;
                self.fps_1_low = true;
                self.frametime = true;
                self.frame_timing = true;
                self.present_mode = true;
                self.wine = true;
                self.winesync = true;
                self.fsr = true;
                self.hdr = true;
                self.gamemode = true;
                self.throttling_status = true;
                self.gamepad_battery = true;
                self.orientation = HudOrientation::Vertical;
                self.hud_compact = false;
            }
            HudPreset::Custom | HudPreset::CustomHorizontal => {}
        }
    }

    fn reset_metric_toggles(&mut self) {
        self.gpu_stats = false;
        self.gpu_temp = false;
        self.gpu_junction_temp = false;
        self.gpu_mem_temp = false;
        self.gpu_core_clock = false;
        self.gpu_mem_clock = false;
        self.gpu_power = false;
        self.gpu_fan = false;
        self.vram = false;
        self.cpu_stats = false;
        self.core_load = false;
        self.cpu_temp = false;
        self.cpu_mhz = false;
        self.cpu_power = false;
        self.ram = false;
        self.fps = false;
        self.fps_avg = false;
        self.fps_1_low = false;
        self.fps_0_1_low = false;
        self.frametime = false;
        self.frame_timing = false;
        self.histogram = false;
        self.present_mode = false;
        self.resolution = false;
        self.refresh_rate = false;
        self.wine = false;
        self.winesync = false;
        self.fsr = false;
        self.hdr = false;
        self.gamemode = false;
        self.throttling_status = false;
        self.device_battery = false;
        self.gamepad_battery = false;
    }

    fn apply_horizontal_compact_metrics(&mut self) {
        self.gpu_stats = true;
        self.gpu_junction_temp = true;
        self.vram = true;
        self.cpu_stats = true;
        self.cpu_temp = true;
        self.ram = true;
        self.fps = true;
        self.frametime = true;
        self.orientation = HudOrientation::Horizontal;
        self.hud_compact = true;
    }

    /// True when any GPU sub-sensor requires MangoHud's `gpu_stats` master flag.
    pub const fn gpu_stats_locked(&self) -> bool {
        self.gpu_temp
            || self.gpu_junction_temp
            || self.gpu_mem_temp
            || self.gpu_core_clock
            || self.gpu_mem_clock
            || self.gpu_power
            || self.gpu_fan
    }

    /// Effective `gpu_stats` state emitted to MangoHud and reflected in the UI.
    pub const fn effective_gpu_stats(&self) -> bool {
        self.gpu_stats || self.gpu_stats_locked()
    }

    /// True when any CPU sub-sensor requires MangoHud's `cpu_stats` master flag.
    pub const fn cpu_stats_locked(&self) -> bool {
        self.core_load || self.cpu_temp || self.cpu_mhz || self.cpu_power
    }

    /// Effective `cpu_stats` state emitted to MangoHud and reflected in the UI.
    pub const fn effective_cpu_stats(&self) -> bool {
        self.cpu_stats || self.cpu_stats_locked()
    }

    /// Whether the profile qualifies for MangoHud's `fps_only=1` minimal mode.
    pub const fn is_minimal_fps_only(&self) -> bool {
        matches!(self.preset, HudPreset::MinimalFps)
            && self.fps
            && !self.effective_gpu_stats()
            && !self.vram
            && !self.effective_cpu_stats()
            && !self.ram
            && !self.fps_avg
            && !self.fps_1_low
            && !self.fps_0_1_low
            && !self.frametime
            && !self.frame_timing
            && !self.histogram
            && !self.present_mode
            && !self.resolution
            && !self.refresh_rate
            && !self.wine
            && !self.winesync
            && !self.fsr
            && !self.hdr
            && !self.gamemode
            && !self.throttling_status
            && !self.device_battery
            && !self.gamepad_battery
    }

    /// Whether the profile is the compact Minimal preset showing only FPS and
    /// frametime without any graphics API or hardware label prefix.
    pub const fn is_minimal_fps_frametime(&self) -> bool {
        matches!(self.preset, HudPreset::MinimalFps)
            && self.fps
            && self.frametime
            && !self.effective_gpu_stats()
            && !self.vram
            && !self.effective_cpu_stats()
            && !self.ram
            && !self.fps_avg
            && !self.fps_1_low
            && !self.fps_0_1_low
            && !self.frame_timing
            && !self.histogram
            && !self.present_mode
            && !self.resolution
            && !self.refresh_rate
            && !self.wine
            && !self.winesync
            && !self.fsr
            && !self.hdr
            && !self.gamemode
            && !self.throttling_status
            && !self.device_battery
            && !self.gamepad_battery
    }

    /// Transition the preset indicator to [`HudPreset::Custom`] (vertical) or
    /// [`HudPreset::CustomHorizontal`] (horizontal) after a manual edit,
    /// saving the updated selection to its dedicated slot.
    pub fn mark_custom(&mut self) {
        if self.orientation == HudOrientation::Horizontal {
            self.preset = HudPreset::CustomHorizontal;
            self.saved_custom_horizontal = Some(self.custom_snapshot());
        } else {
            self.preset = HudPreset::Custom;
            self.orientation = HudOrientation::Vertical;
            self.saved_custom = Some(self.custom_snapshot());
        }
    }

    /// Switch layout orientation via the Layout tab buttons, routing to
    /// [`HudPreset::Custom`] (vertical) or [`HudPreset::CustomHorizontal`]
    /// (horizontal).
    ///
    /// Saves the active custom slot before switching. If the target slot
    /// already has a saved snapshot, it is restored without being overwritten;
    /// otherwise the current metrics are copied into the target slot with the
    /// requested orientation.
    pub fn set_orientation(&mut self, orientation: HudOrientation) {
        if self.preset == HudPreset::Custom {
            let mut snapshot = self.custom_snapshot();
            snapshot.orientation = HudOrientation::Vertical;
            self.saved_custom = Some(snapshot);
        } else if self.preset == HudPreset::CustomHorizontal {
            let mut snapshot = self.custom_snapshot();
            snapshot.orientation = HudOrientation::Horizontal;
            self.saved_custom_horizontal = Some(snapshot);
        }

        match orientation {
            HudOrientation::Vertical => {
                self.preset = HudPreset::Custom;
                if let Some(mut snapshot) = self.saved_custom.clone() {
                    snapshot.orientation = HudOrientation::Vertical;
                    self.restore_custom_snapshot(&snapshot);
                    self.saved_custom = Some(snapshot);
                } else {
                    self.orientation = HudOrientation::Vertical;
                    self.saved_custom = Some(self.custom_snapshot());
                }
            }
            HudOrientation::Horizontal => {
                self.preset = HudPreset::CustomHorizontal;
                if let Some(mut snapshot) = self.saved_custom_horizontal.clone() {
                    snapshot.orientation = HudOrientation::Horizontal;
                    self.restore_custom_snapshot(&snapshot);
                    self.saved_custom_horizontal = Some(snapshot);
                } else {
                    self.orientation = HudOrientation::Horizontal;
                    self.saved_custom_horizontal = Some(self.custom_snapshot());
                }
            }
        }
    }

    /// Hydrate this profile's custom preset slots from globally shared
    /// snapshots, also updating the live metric toggles when the active preset
    /// is [`HudPreset::Custom`] or [`HudPreset::CustomHorizontal`].
    pub(super) fn hydrate_global_customs(
        &mut self,
        vertical: Option<&CustomPresetSnapshot>,
        horizontal: Option<&CustomPresetSnapshot>,
    ) {
        if let Some(snap) = vertical {
            let mut snap = snap.clone();
            snap.orientation = HudOrientation::Vertical;
            if self.preset == HudPreset::Custom {
                self.restore_custom_snapshot(&snap);
            }
            self.saved_custom = Some(snap);
        }
        if let Some(snap) = horizontal {
            let mut snap = snap.clone();
            snap.orientation = HudOrientation::Horizontal;
            if self.preset == HudPreset::CustomHorizontal {
                self.restore_custom_snapshot(&snap);
            }
            self.saved_custom_horizontal = Some(snap);
        }
    }

    /// Whether this profile has a distinct vertical custom selection to include
    /// in MangoHud's in-game preset cycle (`[preset 5]`).
    pub const fn has_custom_preset(&self) -> bool {
        matches!(self.preset, HudPreset::Custom) || self.saved_custom.is_some()
    }

    /// Whether this profile has a distinct horizontal custom selection to
    /// include in MangoHud's in-game preset cycle (`[preset 6]`).
    pub const fn has_custom_horizontal_preset(&self) -> bool {
        matches!(self.preset, HudPreset::CustomHorizontal) || self.saved_custom_horizontal.is_some()
    }

    /// Normalized `(low, high)` FPS color thresholds guaranteed to satisfy
    /// `1 <= low < high <= 999`.
    pub fn effective_fps_color_thresholds(&self) -> (u32, u32) {
        let low = self
            .fps_color_low
            .clamp(MIN_FPS_COLOR_THRESHOLD, MAX_FPS_COLOR_THRESHOLD - 1);
        let high = self.fps_color_high.clamp(low + 1, MAX_FPS_COLOR_THRESHOLD);
        (low, high)
    }

    /// Update the low and high FPS color cutoffs, clamping so `1 <= low < high <= 999`.
    pub fn set_fps_color_thresholds(&mut self, low: u32, high: u32) {
        let low = low.clamp(MIN_FPS_COLOR_THRESHOLD, MAX_FPS_COLOR_THRESHOLD - 1);
        let high = high.clamp(low + 1, MAX_FPS_COLOR_THRESHOLD);
        self.fps_color_low = low;
        self.fps_color_high = high;
    }

    /// Ordered preset cycle starting with `self.preset` so MangoHud launches
    /// directly into the active preset and cycles cleanly through Irori's own
    /// presets on `toggle_preset`.
    pub fn preset_cycle(&self) -> Vec<HudPreset> {
        let mut cycle = Vec::with_capacity(6);
        cycle.extend_from_slice(&HudPreset::BUILTIN);
        if self.has_custom_preset() {
            cycle.push(HudPreset::Custom);
        }
        if self.has_custom_horizontal_preset() {
            cycle.push(HudPreset::CustomHorizontal);
        }
        if let Some(pos) = cycle.iter().position(|&p| p == self.preset) {
            cycle.rotate_left(pos);
        }
        cycle
    }

    /// Capture the toggles that presets overwrite.
    pub fn custom_snapshot(&self) -> CustomPresetSnapshot {
        CustomPresetSnapshot {
            gpu_stats: self.gpu_stats,
            gpu_temp: self.gpu_temp,
            gpu_junction_temp: self.gpu_junction_temp,
            gpu_mem_temp: self.gpu_mem_temp,
            gpu_core_clock: self.gpu_core_clock,
            gpu_mem_clock: self.gpu_mem_clock,
            gpu_power: self.gpu_power,
            gpu_fan: self.gpu_fan,
            vram: self.vram,
            cpu_stats: self.cpu_stats,
            core_load: self.core_load,
            cpu_temp: self.cpu_temp,
            cpu_mhz: self.cpu_mhz,
            cpu_power: self.cpu_power,
            ram: self.ram,
            fps: self.fps,
            fps_avg: self.fps_avg,
            fps_1_low: self.fps_1_low,
            fps_0_1_low: self.fps_0_1_low,
            frametime: self.frametime,
            frame_timing: self.frame_timing,
            histogram: self.histogram,
            present_mode: self.present_mode,
            resolution: self.resolution,
            refresh_rate: self.refresh_rate,
            wine: self.wine,
            winesync: self.winesync,
            fsr: self.fsr,
            hdr: self.hdr,
            gamemode: self.gamemode,
            throttling_status: self.throttling_status,
            device_battery: self.device_battery,
            gamepad_battery: self.gamepad_battery,
            orientation: self.orientation,
            hud_compact: self.hud_compact,
        }
    }

    /// Write a previously captured selection back into this profile.
    pub fn restore_custom_snapshot(&mut self, snapshot: &CustomPresetSnapshot) {
        self.gpu_stats = snapshot.gpu_stats;
        self.gpu_temp = snapshot.gpu_temp;
        self.gpu_junction_temp = snapshot.gpu_junction_temp;
        self.gpu_mem_temp = snapshot.gpu_mem_temp;
        self.gpu_core_clock = snapshot.gpu_core_clock;
        self.gpu_mem_clock = snapshot.gpu_mem_clock;
        self.gpu_power = snapshot.gpu_power;
        self.gpu_fan = snapshot.gpu_fan;
        self.vram = snapshot.vram;
        self.cpu_stats = snapshot.cpu_stats;
        self.core_load = snapshot.core_load;
        self.cpu_temp = snapshot.cpu_temp;
        self.cpu_mhz = snapshot.cpu_mhz;
        self.cpu_power = snapshot.cpu_power;
        self.ram = snapshot.ram;
        self.fps = snapshot.fps;
        self.fps_avg = snapshot.fps_avg;
        self.fps_1_low = snapshot.fps_1_low;
        self.fps_0_1_low = snapshot.fps_0_1_low;
        self.frametime = snapshot.frametime;
        self.frame_timing = snapshot.frame_timing;
        self.histogram = snapshot.histogram;
        self.present_mode = snapshot.present_mode;
        self.resolution = snapshot.resolution;
        self.refresh_rate = snapshot.refresh_rate;
        self.wine = snapshot.wine;
        self.winesync = snapshot.winesync;
        self.fsr = snapshot.fsr;
        self.hdr = snapshot.hdr;
        self.gamemode = snapshot.gamemode;
        self.throttling_status = snapshot.throttling_status;
        self.device_battery = snapshot.device_battery;
        self.gamepad_battery = snapshot.gamepad_battery;
        self.orientation = snapshot.orientation;
        self.hud_compact = snapshot.hud_compact;
    }
}

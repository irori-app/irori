//! Shared desktop and in-game metric controls, grouping and backend capabilities.
use irori_settings_schema::MangoHudProfile;
use irori_ui::i18n::t;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricGate {
    Always,
    GpuLocked,
    CpuLocked,
    Wine,
    MangoHudOnly,
    DeviceBattery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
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
    pub const fn id_and_key(self) -> (&'static str, &'static str) {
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

    pub const fn label_key(self) -> &'static str {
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

    pub const fn help_key(self) -> &'static str {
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

    pub const fn gate(self) -> MetricGate {
        match self {
            Self::GpuStats => MetricGate::GpuLocked,
            Self::CpuStats => MetricGate::CpuLocked,
            Self::Wine | Self::Winesync => MetricGate::Wine,
            Self::PresentMode | Self::Gamemode | Self::Fsr => MetricGate::MangoHudOnly,
            Self::DeviceBattery => MetricGate::DeviceBattery,
            _ => MetricGate::Always,
        }
    }

    pub fn matches_query(self, q: &str) -> bool {
        q.is_empty()
            || self.id_and_key().0.contains(q)
            || t(self.label_key()).to_lowercase().contains(q)
            || t(self.id_and_key().1).to_lowercase().contains(q)
            || (self == Self::GpuJunction && "junction hotspot".contains(q))
            || (self == Self::GpuMemTemp && "vram temp".contains(q))
    }
    pub fn get(self, p: &MangoHudProfile) -> bool {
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

    pub fn set(self, p: &mut MangoHudProfile, v: bool) {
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

pub type BandSpec = (
    &'static str,
    &'static str,
    &'static str,
    &'static [Metric],
    &'static [Metric],
);

pub const BAND_SPECS: [BandSpec; 4] = {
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

pub fn supported_metric(m: Metric, next: bool) -> bool {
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

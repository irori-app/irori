//! Pure domain option tables, stepping helpers, preset synchronization, and
//! untranslated brand-token formatters for HUD, Frame Generation, Gamescope,
//! and OptiScaler. Shared across Desktop settings and Big Picture Performance
//! Studio with zero UI/i18n dependencies.

use irori_core::{
    AfmfSettings, GlobalHudSettings, HudOrientation, HudPosition, HudPreset, HudVsync,
    LAYER_LSFG_VK, LAYER_MAKO, LsfgSettings, MangoHudProfile,
};

mod specs;
pub use specs::{
    BOOL_ROW_SPECS, BoolRowSpec, HUD_METRIC_ROW_SPECS, HudMetricId, HudMetricRowSpec,
    PERCENT_ROW_SPECS, PercentRowSpec, PerfBoolId, PerfPercentId, PerfStrChoiceId,
    STR_CHOICE_SPECS, StrChoiceSpec, find_bool_spec, find_hud_metric_spec, find_percent_spec,
    find_str_choice_spec,
};

/// Active frame-generation engine selected by a game or global settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameGenMethod {
    Off,
    LsfgVk,
    Mako,
    Afmf,
    SmoothMotion,
}

impl FrameGenMethod {
    /// Linux-focused Big Picture choices (without NVIDIA Smooth Motion).
    pub const LINUX_STUDIO: [Self; 4] = [Self::Off, Self::LsfgVk, Self::Mako, Self::Afmf];

    /// All supported frame-generation engines including NVIDIA Smooth Motion.
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::LsfgVk,
        Self::Mako,
        Self::Afmf,
        Self::SmoothMotion,
    ];

    /// Untranslated brand name, or `None` for [`Self::Off`] (caller supplies localized `"Off"`).
    pub fn brand_name(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::LsfgVk => Some("LSFG-VK"),
            Self::Mako => Some("MAKO"),
            Self::Afmf => Some("AFMF"),
            Self::SmoothMotion => Some("Smooth Motion"),
        }
    }
}

/// Detect the active frame-generation method from settings.
pub fn active_frame_gen_method(
    lsfg: &LsfgSettings,
    afmf: &AfmfSettings,
    smooth_motion: bool,
) -> FrameGenMethod {
    if smooth_motion {
        FrameGenMethod::SmoothMotion
    } else if afmf.enabled {
        FrameGenMethod::Afmf
    } else if lsfg.enabled {
        if lsfg.layer.trim() == LAYER_MAKO {
            FrameGenMethod::Mako
        } else {
            FrameGenMethod::LsfgVk
        }
    } else {
        FrameGenMethod::Off
    }
}

/// Apply `method` mutably across `lsfg`, `afmf`, and optional `smooth_motion`.
pub fn apply_frame_gen_method(
    lsfg: &mut LsfgSettings,
    afmf: &mut AfmfSettings,
    smooth_motion: Option<&mut bool>,
    method: FrameGenMethod,
) {
    if let Some(sm) = smooth_motion {
        *sm = method == FrameGenMethod::SmoothMotion;
    }
    match method {
        FrameGenMethod::Off | FrameGenMethod::SmoothMotion => {
            lsfg.enabled = false;
            afmf.enabled = false;
        }
        FrameGenMethod::LsfgVk => {
            afmf.enabled = false;
            lsfg.enabled = true;
            lsfg.layer = LAYER_LSFG_VK.into();
            if lsfg.multiplier < 2 {
                lsfg.multiplier = 2;
            }
        }
        FrameGenMethod::Mako => {
            afmf.enabled = false;
            lsfg.enabled = true;
            lsfg.layer = LAYER_MAKO.into();
            if lsfg.multiplier < 2 {
                lsfg.multiplier = 2;
            }
            if lsfg.target_fps == 0 {
                lsfg.target_fps = 120;
            }
        }
        FrameGenMethod::Afmf => {
            lsfg.enabled = false;
            afmf.enabled = true;
        }
    }
}

/// Filter frame-generation choices to those relevant for the detected GPUs
/// while keeping `current` visible if already enabled.
pub fn visible_frame_gen_methods(
    has_amd_gpu: bool,
    has_nvidia_gpu: bool,
    include_smooth_motion: bool,
    current: FrameGenMethod,
) -> Vec<FrameGenMethod> {
    let base: &[FrameGenMethod] = if include_smooth_motion {
        &FrameGenMethod::ALL
    } else {
        &FrameGenMethod::LINUX_STUDIO
    };
    base.iter()
        .copied()
        .filter(|&m| match m {
            FrameGenMethod::Afmf => has_amd_gpu || current == FrameGenMethod::Afmf,
            FrameGenMethod::SmoothMotion => {
                has_nvidia_gpu || current == FrameGenMethod::SmoothMotion
            }
            _ => true,
        })
        .collect()
}

/// Active OptiScaler FSR 4 path (`Off`, `RDNA 4 (FP8)`, `RDNA 2/3 (INT8)`, `INT8 Lite`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptiFsr4Mode {
    Off,
    Rdna4,
    Rdna23,
    Int8Lite,
}

impl OptiFsr4Mode {
    pub const ALL: [Self; 4] = [Self::Off, Self::Rdna4, Self::Rdna23, Self::Int8Lite];

    pub fn step(self, delta: isize) -> Self {
        step_slice(&Self::ALL, self, delta)
    }

    /// Untranslated brand label, or `None` for [`Self::Off`].
    pub fn brand_name(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Rdna4 => Some("RDNA 4 (FP8)"),
            Self::Rdna23 => Some("RDNA 2/3 (INT8)"),
            Self::Int8Lite => Some("INT8 Lite"),
        }
    }
}

pub fn active_opti_fsr4(
    rdna4: bool,
    rdna23_env: bool,
    opti_i8: bool,
    gpu_mode: u8,
) -> OptiFsr4Mode {
    if gpu_mode == 4 {
        OptiFsr4Mode::Int8Lite
    } else if rdna23_env || opti_i8 || gpu_mode == 2 || gpu_mode == 3 {
        OptiFsr4Mode::Rdna23
    } else if rdna4 || gpu_mode == 1 {
        OptiFsr4Mode::Rdna4
    } else {
        OptiFsr4Mode::Off
    }
}

pub fn apply_opti_fsr4(mode: OptiFsr4Mode) -> (bool, bool, bool, u8) {
    match mode {
        OptiFsr4Mode::Off => (false, false, false, 0),
        OptiFsr4Mode::Rdna4 => (true, false, false, 1),
        OptiFsr4Mode::Rdna23 => (false, true, true, 2),
        OptiFsr4Mode::Int8Lite => (false, true, true, 4),
    }
}

/// Mark a [`MangoHudProfile`] as custom for its current orientation and update
/// its corresponding saved custom snapshot.
pub fn mark_custom_preset(p: &mut MangoHudProfile) {
    if p.orientation == HudOrientation::Horizontal {
        p.preset = HudPreset::CustomHorizontal;
        p.saved_custom_horizontal = Some(p.custom_snapshot());
    } else {
        p.preset = HudPreset::Custom;
        p.saved_custom = Some(p.custom_snapshot());
    }
}

/// Mirror `saved_custom` / `saved_custom_horizontal` snapshots into the shared
/// global Desktop slots (`GlobalHudSettings.custom_preset` and
/// `custom_horizontal_preset`), returning `true` when either slot changed.
pub fn mirror_custom_presets(
    global: &mut GlobalHudSettings,
    profile: &mut MangoHudProfile,
) -> bool {
    let mut changed = false;
    if let Some(mut v) = profile.saved_custom.clone() {
        v.orientation = HudOrientation::Vertical;
        profile.saved_custom = Some(v.clone());
        if global.custom_preset.as_ref() != Some(&v) {
            global.custom_preset = Some(v);
            changed = true;
        }
    }
    if let Some(mut h) = profile.saved_custom_horizontal.clone() {
        h.orientation = HudOrientation::Horizontal;
        profile.saved_custom_horizontal = Some(h.clone());
        if global.custom_horizontal_preset.as_ref() != Some(&h) {
            global.custom_horizontal_preset = Some(h);
            changed = true;
        }
    }
    changed
}

// ---------------------------------------------------------------------------
// Canonical option tables
// ---------------------------------------------------------------------------

pub const PERF_FPS_CAPS: [Option<u32>; 12] = [
    None,
    Some(30),
    Some(40),
    Some(45),
    Some(60),
    Some(72),
    Some(90),
    Some(120),
    Some(144),
    Some(165),
    Some(180),
    Some(240),
];

/// FPS limit choices inserting any non-standard active cap (e.g. `171` from
/// Desktop) in ascending order so it is never hidden or lost.
pub fn fps_cap_options(current: Option<u32>) -> Vec<Option<u32>> {
    let mut caps = PERF_FPS_CAPS.to_vec();
    if let Some(val) = current.filter(|&v| v > 0)
        && !caps.contains(&Some(val))
    {
        let pos = caps
            .iter()
            .position(|c| c.is_some_and(|n| n > val))
            .unwrap_or(caps.len());
        caps.insert(pos, Some(val));
    }
    caps
}

pub const HUD_POSITIONS_SIX: [HudPosition; 6] = [
    HudPosition::TopLeft,
    HudPosition::TopCenter,
    HudPosition::TopRight,
    HudPosition::BottomLeft,
    HudPosition::BottomCenter,
    HudPosition::BottomRight,
];

pub const HUD_PRESETS_ALL: [HudPreset; 6] = [
    HudPreset::MinimalFps,
    HudPreset::HorizontalCompact,
    HudPreset::BalancedGaming,
    HudPreset::FullDiagnostics,
    HudPreset::Custom,
    HudPreset::CustomHorizontal,
];

pub const LSFG_MULTIPLIERS: [u8; 3] = [2, 3, 4];
pub const MAKO_TARGET_FPS: [u16; 6] = [60, 90, 120, 144, 165, 240];
pub const MAKO_SCALERS: [&str; 4] = ["", "fsr", "nis", "sgsm"];
pub const AFMF_MODES: [&str; 3] = ["", "quality", "performance"];
pub const AFMF_SEARCH: [&str; 3] = ["", "standard", "high"];
pub const AFMF_MIN_FPS: [u16; 4] = [0, 30, 40, 60];
pub const GAMESCOPE_SCALERS: [&str; 5] = ["", "fsr", "nis", "integer", "stretch"];
pub const GAMESCOPE_WINDOWS: [&str; 3] = ["fullscreen", "borderless", "windowed"];
pub const GAMESCOPE_RESOLUTIONS: [(&str, &str); 5] = [
    ("", ""),
    ("1280", "720"),
    ("1600", "900"),
    ("1920", "1080"),
    ("2560", "1440"),
];
pub const OPTI_PROXY_DLLS: [&str; 8] = [
    "dxgi.dll",
    "version.dll",
    "dbghelp.dll",
    "d3d12.dll",
    "wininet.dll",
    "winhttp.dll",
    "winmm.dll",
    "OptiScaler.asi",
];
pub const OPTI_DX12_UPSCALERS: [&str; 6] = ["auto", "xess", "fsr31", "fsr22", "fsr21", "dlss"];
pub const OPTI_DX11_UPSCALERS: [&str; 5] = ["auto", "xess", "fsr31", "fsr22", "dlss"];
pub const OPTI_LOW_LATENCY: [&str; 5] = ["auto", "antiLagVk", "antiLag2", "latencyFlex", "xell"];
pub const OPTI_SPOOF_STATES: [Option<bool>; 3] = [None, Some(true), Some(false)];
pub const OPTI_FG_INPUTS: [&str; 6] = ["auto", "nofg", "dlssg", "fsrfg", "xefg", "nukems"];
pub const OPTI_FG_OUTPUTS: [&str; 5] = ["auto", "nofg", "optifg", "fsrfg", "nukems"];
pub const OPTI_LATENCY_FLEX_SLOTS: [(bool, u8); 3] = [(false, 0), (true, 0), (true, 1)];

// ---------------------------------------------------------------------------
// Pure stepping helpers
// ---------------------------------------------------------------------------

pub fn step_slice<T: Copy + PartialEq>(slice: &[T], current: T, delta: isize) -> T {
    let ix = slice.iter().position(|v| *v == current).unwrap_or(0) as isize;
    let len = slice.len() as isize;
    slice[(ix + delta).rem_euclid(len) as usize]
}

pub fn step_str_slice<'a>(slice: &[&'a str], current: &str, delta: isize) -> &'a str {
    let trimmed = current.trim();
    let ix = slice
        .iter()
        .position(|v| v.eq_ignore_ascii_case(trimmed))
        .unwrap_or(0) as isize;
    let len = slice.len() as isize;
    slice[(ix + delta).rem_euclid(len) as usize]
}

pub fn str_slice_index(slice: &[&str], current: &str) -> usize {
    let trimmed = current.trim();
    slice
        .iter()
        .position(|v| v.eq_ignore_ascii_case(trimmed))
        .unwrap_or(0)
}

pub fn step_perf_fps_limit(current: Option<u32>, delta: isize) -> Option<u32> {
    step_slice(&PERF_FPS_CAPS, current, delta)
}

pub fn step_hud_position_six(current: HudPosition, delta: isize) -> HudPosition {
    step_slice(&HUD_POSITIONS_SIX, current, delta)
}

pub fn step_hud_preset_all(current: HudPreset, delta: isize) -> HudPreset {
    step_slice(&HUD_PRESETS_ALL, current, delta)
}

pub fn step_hud_orientation(current: HudOrientation) -> HudOrientation {
    match current {
        HudOrientation::Vertical => HudOrientation::Horizontal,
        HudOrientation::Horizontal => HudOrientation::Vertical,
    }
}

pub fn step_vsync(current: HudVsync, delta: isize) -> HudVsync {
    step_slice(&HudVsync::ALL, current, delta)
}

pub fn step_font_scale(current: f32, delta: isize) -> f32 {
    const SLOTS: [f32; 6] = [0.75, 0.90, 1.0, 1.15, 1.30, 1.50];
    let nearest = SLOTS
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - current).abs().total_cmp(&(*b - current).abs()))
        .map(|(i, _)| i)
        .unwrap_or(2) as isize;
    SLOTS[(nearest + delta).clamp(0, (SLOTS.len() - 1) as isize) as usize]
}

pub fn step_bg_alpha(current: f32, delta: isize) -> f32 {
    let pct = (current * 100.0).round() as i32;
    let next = (pct + (delta as i32) * 10).clamp(0, 100);
    (next as f32) / 100.0
}

pub fn step_lsfg_multiplier(current: u8, delta: isize) -> u8 {
    step_slice(&LSFG_MULTIPLIERS, current.clamp(2, 4), delta)
}

pub fn step_flow_scale(current: u8, delta: isize) -> u8 {
    let cur = if current == 0 { 100 } else { current } as i32;
    (cur + (delta as i32) * 5).clamp(25, 100) as u8
}

pub fn step_percent_clamped(current: u8, step: i32, delta: isize) -> u8 {
    (i32::from(current) + (delta as i32) * step).clamp(0, 100) as u8
}

pub fn step_gamescope_resolution(
    width: &str,
    height: &str,
    delta: isize,
) -> (&'static str, &'static str) {
    let w = width.trim();
    let h = height.trim();
    let ix = GAMESCOPE_RESOLUTIONS
        .iter()
        .position(|&(rw, rh)| rw == w && rh == h)
        .unwrap_or(0) as isize;
    let len = GAMESCOPE_RESOLUTIONS.len() as isize;
    GAMESCOPE_RESOLUTIONS[(ix + delta).rem_euclid(len) as usize]
}

pub fn step_opti_latency_flex(enabled: bool, mode: u8, delta: isize) -> (bool, u8) {
    let cur = if !enabled {
        0
    } else if mode == 1 {
        2
    } else {
        1
    };
    step_slice(
        &OPTI_LATENCY_FLEX_SLOTS,
        OPTI_LATENCY_FLEX_SLOTS[cur],
        delta,
    )
}

// ---------------------------------------------------------------------------
// Untranslated brand-token formatters
// ---------------------------------------------------------------------------

/// Untranslated upscaler brand name, or `None` when the token represents `"auto"`.
pub fn upscaler_brand(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "xess" => Some("XeSS"),
        "fsr21" => Some("FSR 2.1"),
        "fsr22" => Some("FSR 2.2"),
        "fsr31" => Some("FSR 3.1"),
        "dlss" => Some("DLSS"),
        _ => None,
    }
}

/// Untranslated low-latency backend brand name, or `None` for `"auto"`.
pub fn low_latency_brand(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "antilagvk" | "anti_lag_vk" | "5" => Some("Anti-Lag Vk"),
        "antilag2" | "anti_lag_2" | "3" => Some("Anti-Lag 2"),
        "latencyflex" | "lfx" | "2" => Some("LatencyFlex"),
        "xell" | "4" => Some("XeLL"),
        _ => None,
    }
}

/// Untranslated OptiFG input brand name (`None` for `"auto"` or `"nofg"`).
pub fn fg_input_brand(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dlssg" => Some("DLSS-G"),
        "nvngxfg" => Some("NvngxFG"),
        "fsrfg" => Some("FSR FG"),
        "xefg" => Some("XeFG"),
        "nukems" => Some("Nukems"),
        _ => None,
    }
}

/// Untranslated OptiFG output brand name (`None` for `"auto"` or `"nofg"`).
pub fn fg_output_brand(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "optifg" => Some("OptiFG"),
        "fsrfg" => Some("FSR FG"),
        "nukems" => Some("Nukems"),
        _ => None,
    }
}

/// Known Gamescope resolution preset label, or `None` for auto/custom.
pub fn gamescope_resolution_preset(width: &str, height: &str) -> Option<&'static str> {
    match (width.trim(), height.trim()) {
        ("1280", "720") => Some("720p (1280×720)"),
        ("1600", "900") => Some("900p (1600×900)"),
        ("1920", "1080") => Some("1080p (1920×1080)"),
        ("2560", "1440") => Some("1440p (2560×1440)"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_gen_method_round_trips_and_filters_by_gpu() {
        let mut lsfg = LsfgSettings::default();
        let mut afmf = AfmfSettings::default();
        let mut sm = false;

        assert_eq!(
            active_frame_gen_method(&lsfg, &afmf, sm),
            FrameGenMethod::Off
        );

        apply_frame_gen_method(&mut lsfg, &mut afmf, Some(&mut sm), FrameGenMethod::Mako);
        assert_eq!(
            active_frame_gen_method(&lsfg, &afmf, sm),
            FrameGenMethod::Mako
        );
        assert_eq!(lsfg.multiplier, 2);
        assert_eq!(lsfg.target_fps, 120);

        apply_frame_gen_method(
            &mut lsfg,
            &mut afmf,
            Some(&mut sm),
            FrameGenMethod::SmoothMotion,
        );
        assert_eq!(
            active_frame_gen_method(&lsfg, &afmf, sm),
            FrameGenMethod::SmoothMotion
        );
        assert!(!lsfg.enabled && !afmf.enabled && sm);

        let amd_only = visible_frame_gen_methods(true, false, true, FrameGenMethod::Off);
        assert!(amd_only.contains(&FrameGenMethod::Afmf));
        assert!(!amd_only.contains(&FrameGenMethod::SmoothMotion));

        let keep_current = visible_frame_gen_methods(false, false, false, FrameGenMethod::Afmf);
        assert!(keep_current.contains(&FrameGenMethod::Afmf));
    }

    #[test]
    fn fps_cap_options_preserves_custom_caps_sorted() {
        let caps = fps_cap_options(Some(171));
        let pos_165 = caps.iter().position(|c| *c == Some(165)).expect("165");
        let pos_171 = caps.iter().position(|c| *c == Some(171)).expect("171");
        let pos_180 = caps.iter().position(|c| *c == Some(180)).expect("180");
        assert!(pos_165 < pos_171 && pos_171 < pos_180);
    }

    #[test]
    fn opti_fsr4_round_trips_all_modes() {
        for mode in OptiFsr4Mode::ALL {
            let (r4, r23, i8, gm) = apply_opti_fsr4(mode);
            assert_eq!(active_opti_fsr4(r4, r23, i8, gm), mode);
        }
    }

    #[test]
    fn mirror_custom_presets_syncs_and_detects_no_op() {
        let mut global = GlobalHudSettings::default();
        let mut profile = MangoHudProfile::default();
        mark_custom_preset(&mut profile);
        assert!(mirror_custom_presets(&mut global, &mut profile));
        assert!(global.custom_preset.is_some());
        assert!(!mirror_custom_presets(&mut global, &mut profile));
    }
}

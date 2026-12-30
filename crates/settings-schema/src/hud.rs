//! Native Performance HUD domain model (MangoHud on Linux, Metal HUD on macOS,
//! RTSS on Windows).
//!
//! All types in this module compile unconditionally on every target OS so
//! cross-platform validation (`cargo check`, `cargo test`) covers Linux, macOS
//! and Windows code paths together. Only [`HudBackend::current`] branches on
//! `target_os`.

pub mod rtss;
pub use rtss::{RtssFramePacing, RtssLimiterOptions, RtssLocalState, RtssSettings};
mod mangohud;
pub use irori_core::paths::sanitize_game_id_for_filename;
pub use mangohud::MangoHudProfile;

use serde::{Deserialize, Serialize};

/// Default MangoHud toggle shortcut matching MangoHud's factory default.
pub const DEFAULT_TOGGLE_HUD: &str = "Shift_R+F12";

/// Default MangoHud preset cycling shortcut matching MangoHud's factory default.
pub const DEFAULT_TOGGLE_PRESET: &str = "Shift_R+F10";

/// Default MangoHud benchmark CSV logging shortcut matching MangoHud's factory default.
pub const DEFAULT_TOGGLE_LOGGING: &str = "Shift_L+F2";

/// Default lower FPS threshold (red up to this value) for `fps_color_change`.
pub const DEFAULT_FPS_COLOR_LOW: u32 = 30;

/// Default upper FPS threshold (yellow up to this value, green above) for `fps_color_change`.
pub const DEFAULT_FPS_COLOR_HIGH: u32 = 60;

/// Minimum allowed FPS color threshold value.
pub const MIN_FPS_COLOR_THRESHOLD: u32 = 1;

/// Maximum allowed FPS color threshold value.
pub const MAX_FPS_COLOR_THRESHOLD: u32 = 999;

pub(crate) const fn default_fps_color_low() -> u32 {
    DEFAULT_FPS_COLOR_LOW
}

pub(crate) const fn default_fps_color_high() -> u32 {
    DEFAULT_FPS_COLOR_HIGH
}

/// Active HUD backend for the host operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HudBackend {
    MangoHud,
    MetalHud,
    Rtss,
    Unsupported,
}

impl HudBackend {
    /// Backend supported on the current host OS.
    pub const fn current() -> Self {
        #[cfg(target_os = "linux")]
        {
            Self::MangoHud
        }
        #[cfg(target_os = "macos")]
        {
            Self::MetalHud
        }
        #[cfg(target_os = "windows")]
        {
            Self::Rtss
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            Self::Unsupported
        }
    }

    /// Whether the host platform supports a native Performance HUD.
    pub const fn is_supported(self) -> bool {
        !matches!(self, Self::Unsupported)
    }

    /// Whether the backend uses the rich Irori HUD studio profile
    /// (`MangoHudProfile` shared across Linux MangoHud and Windows RTSS).
    pub const fn uses_rich_profile(self) -> bool {
        matches!(self, Self::MangoHud | Self::Rtss)
    }
}

/// Global HUD policy configured in application Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlobalHudMode {
    /// Do not inject or remove any HUD environment variables.
    #[default]
    Off,
    /// Apply Irori's managed profile (MangoHud.conf on Linux, Metal HUD on macOS).
    /// Older settings saved as `systemDefault` load as this mode.
    #[serde(alias = "systemDefault")]
    IroriProfile,
    /// Linux: enable MangoHud using the user's own config files
    /// (`~/.config/MangoHud/MangoHud.conf`, `<game>.conf`, `presets.conf`).
    MangoHudUserConfig,
}

/// Per-game HUD override mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GameHudMode {
    /// Follow the global Performance HUD configuration.
    #[default]
    InheritGlobal,
    /// Use a custom profile stored specifically for this game.
    /// Older settings saved as `systemDefault` load as this mode.
    #[serde(alias = "systemDefault")]
    Custom,
    /// Linux: enable MangoHud using the user's own config files
    /// (`~/.config/MangoHud/MangoHud.conf`, `<game>.conf`, `presets.conf`).
    MangoHudUserConfig,
    /// Explicitly disable the HUD for this game (`DISABLE_MANGOHUD=1` / `MTL_HUD_ENABLED=0`).
    Disabled,
}

/// Quick one-click presets for MangoHud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HudPreset {
    MinimalFps,
    HorizontalCompact,
    #[default]
    BalancedGaming,
    FullDiagnostics,
    Custom,
    CustomHorizontal,
}

impl HudPreset {
    /// Built-in Irori presets in their canonical in-game cycle order.
    pub const BUILTIN: [Self; 4] = [
        Self::MinimalFps,
        Self::HorizontalCompact,
        Self::BalancedGaming,
        Self::FullDiagnostics,
    ];

    /// Stable numeric identifier written to MangoHud `presets.conf` (`[preset N]`).
    pub const fn mangohud_preset_id(self) -> u8 {
        match self {
            Self::MinimalFps => 1,
            Self::HorizontalCompact => 2,
            Self::BalancedGaming => 3,
            Self::FullDiagnostics => 4,
            Self::Custom => 5,
            Self::CustomHorizontal => 6,
        }
    }
}

/// Screen anchor position for MangoHud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HudPosition {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    TopCenter,
    BottomCenter,
    MiddleLeft,
    MiddleRight,
}

impl HudPosition {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
        Self::TopCenter,
        Self::BottomCenter,
        Self::MiddleLeft,
        Self::MiddleRight,
    ];

    pub const fn as_mangohud_value(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::TopRight => "top-right",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
            Self::TopCenter => "top-center",
            Self::BottomCenter => "bottom-center",
            Self::MiddleLeft => "middle-left",
            Self::MiddleRight => "middle-right",
        }
    }
}

/// Vertical or horizontal layout for MangoHud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HudOrientation {
    #[default]
    Vertical,
    Horizontal,
}

/// MangoHud frame limiter pacing method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FpsLimitMethod {
    #[default]
    Late,
    Early,
}

impl FpsLimitMethod {
    pub const fn as_mangohud_value(self) -> &'static str {
        match self {
            Self::Late => "late",
            Self::Early => "early",
        }
    }
}

/// MangoHud VSync override across Vulkan (`vsync`) and OpenGL (`gl_vsync`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HudVsync {
    /// Leave VSync untouched (game / driver default).
    #[default]
    Default,
    /// Force VSync off (`vsync=1`, `gl_vsync=0`).
    Off,
    /// Fast / Mailbox VSync (`vsync=2`, `gl_vsync=0`).
    Mailbox,
    /// Adaptive VSync (`vsync=0`, `gl_vsync=-1`).
    Adaptive,
    /// Force VSync on (`vsync=3`, `gl_vsync=1`).
    On,
}

impl HudVsync {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Off,
        Self::Mailbox,
        Self::Adaptive,
        Self::On,
    ];

    /// `(vulkan_vsync, opengl_vsync)` values for `MangoHud.conf`, or `None` for Default.
    pub const fn as_mangohud_values(self) -> Option<(u8, i8)> {
        match self {
            Self::Default => None,
            Self::Off => Some((1, 0)),
            Self::Mailbox => Some((2, 0)),
            Self::Adaptive => Some((0, -1)),
            Self::On => Some((3, 1)),
        }
    }
}

/// Color palette selection for MangoHud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HudColorPalette {
    #[default]
    MangoHudDefault,
    SyncIroriTheme,
    Monochrome,
    Custom,
}

/// Left or right modifier side for X11 keysyms (`Shift_L` vs `Shift_R`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModifierSide {
    #[default]
    Left,
    Right,
}

/// Resilient GPU selection persisted without fragile raw PCI bus addresses.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GpuSelection {
    #[default]
    AutoDedicated,
    AllGpus,
    ByHardwareId {
        #[serde(default)]
        vendor_id: String,
        #[serde(default)]
        device_id: String,
        #[serde(default)]
        subvendor_id: Option<String>,
        #[serde(default)]
        subdevice_id: Option<String>,
    },
}

/// Hardware vendor identified deterministically from Linux PCI vendor IDs
/// (`1002`, `10de`, `8086`) or x86 CPUID `vendor_id` (`GenuineIntel`,
/// `AuthenticAMD`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HardwareVendor {
    Amd,
    Nvidia,
    Intel,
    #[default]
    Unknown,
}

impl HardwareVendor {
    /// Whether the vendor was positively identified.
    pub const fn is_known(self) -> bool {
        !matches!(self, Self::Unknown)
    }

    /// Official brand-aligned 6-digit uppercase hex color legible on dark HUDs.
    const fn brand_hex(self, fallback: &'static str) -> &'static str {
        match self {
            Self::Amd => "ED1C24",
            Self::Nvidia => "76B900",
            Self::Intel => "0095FF",
            Self::Unknown => fallback,
        }
    }
}

/// Pure RGB hex color palette decoupled from GPUI types.
///
/// Every field holds a 6-digit uppercase hexadecimal `RRGGBB` string without a
/// leading `#` and without an alpha suffix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ThemeHudColors {
    pub background_color: String,
    pub text_color: String,
    pub gpu_color: String,
    pub cpu_color: String,
    pub vram_color: String,
    pub ram_color: String,
    pub engine_color: String,
    pub frametime_color: String,
    pub io_color: String,
    pub battery_color: String,
    pub accent_color: String,
}

impl Default for ThemeHudColors {
    fn default() -> Self {
        Self {
            background_color: "020202".into(),
            text_color: "FFFFFF".into(),
            gpu_color: "2E9762".into(),
            cpu_color: "2E97CB".into(),
            vram_color: "AD64C1".into(),
            ram_color: "C26693".into(),
            engine_color: "EB5B5B".into(),
            frametime_color: "00FF00".into(),
            io_color: "A491D3".into(),
            battery_color: "FF9078".into(),
            accent_color: "EB5B5B".into(),
        }
    }
}

impl ThemeHudColors {
    /// Clean monochrome palette (high-contrast white/silver on near-black).
    pub fn monochrome() -> Self {
        Self {
            background_color: "0B0B0C".into(),
            text_color: "F2F2F2".into(),
            gpu_color: "D4D4D8".into(),
            cpu_color: "D4D4D8".into(),
            vram_color: "A1A1AA".into(),
            ram_color: "A1A1AA".into(),
            engine_color: "E4E4E7".into(),
            frametime_color: "F4F4F5".into(),
            io_color: "A1A1AA".into(),
            battery_color: "D4D4D8".into(),
            accent_color: "FFFFFF".into(),
        }
    }

    /// Hardware-aware default palette tinting GPU/VRAM and CPU labels by their
    /// detected silicon vendors (AMD red, NVIDIA green, Intel blue).
    pub fn for_hardware(gpu: HardwareVendor, cpu: HardwareVendor) -> Self {
        let gpu_hex = gpu.brand_hex("2E9762");
        let cpu_hex = cpu.brand_hex("2E97CB");
        Self {
            background_color: "000000".into(),
            text_color: "FFFFFF".into(),
            gpu_color: gpu_hex.into(),
            cpu_color: cpu_hex.into(),
            vram_color: gpu_hex.into(),
            ram_color: "00C23D".into(),
            engine_color: "FFFFFF".into(),
            frametime_color: "00FF00".into(),
            io_color: "A491D3".into(),
            battery_color: "00FF00".into(),
            accent_color: gpu_hex.into(),
        }
    }
}

/// Metric and layout toggles that presets overwrite, saved so switching back
/// to [`HudPreset::Custom`] restores the user's own selection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomPresetSnapshot {
    pub gpu_stats: bool,
    pub gpu_temp: bool,
    pub gpu_junction_temp: bool,
    pub gpu_mem_temp: bool,
    pub gpu_core_clock: bool,
    pub gpu_mem_clock: bool,
    pub gpu_power: bool,
    pub gpu_fan: bool,
    pub vram: bool,
    pub cpu_stats: bool,
    pub core_load: bool,
    pub cpu_temp: bool,
    pub cpu_mhz: bool,
    pub cpu_power: bool,
    pub ram: bool,
    pub fps: bool,
    pub fps_avg: bool,
    pub fps_1_low: bool,
    pub fps_0_1_low: bool,
    pub frametime: bool,
    pub frame_timing: bool,
    pub histogram: bool,
    pub present_mode: bool,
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
    pub orientation: HudOrientation,
    pub hud_compact: bool,
}

/// Corner alignment for Apple's Metal Performance HUD (`MTL_HUD_ALIGNMENT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MetalHudAlignment {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

impl MetalHudAlignment {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    /// Exact hyphen-free value expected by `MTL_HUD_ALIGNMENT`.
    pub const fn as_env_value(self) -> &'static str {
        match self {
            Self::TopLeft => "topleft",
            Self::TopRight => "topright",
            Self::BottomLeft => "bottomleft",
            Self::BottomRight => "bottomright",
        }
    }
}

/// Configuration for Apple's Metal Performance HUD on macOS.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MetalHudSettings {
    pub alignment: MetalHudAlignment,
}

/// Global HUD settings stored in [`crate::AppSettings`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GlobalHudSettings {
    pub mode: GlobalHudMode,
    #[serde(default)]
    pub last_source: GlobalHudMode,
    #[serde(default)]
    pub use_next: bool,
    pub mangohud: MangoHudProfile,
    pub metal: MetalHudSettings,
    /// Windows RTSS backend preferences (syncable; machine-local install state
    /// lives in `<data>/state/rtss-install.json`).
    #[serde(default)]
    pub rtss: RtssSettings,
    /// Last theme palette extracted on the UI thread so headless/CLI launches
    /// still honor `SyncIroriTheme` without depending on GPUI.
    pub cached_theme_colors: Option<ThemeHudColors>,
    /// Globally shared vertical custom preset (`[preset 5]`), available across
    /// global and per-game HUD profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_preset: Option<CustomPresetSnapshot>,
    /// Globally shared horizontal custom preset (`[preset 6]`), available
    /// across global and per-game HUD profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_horizontal_preset: Option<CustomPresetSnapshot>,
}

impl GlobalHudSettings {
    pub fn restored_source(&self) -> GlobalHudMode {
        if self.last_source == GlobalHudMode::MangoHudUserConfig {
            self.last_source
        } else {
            GlobalHudMode::IroriProfile
        }
    }
    /// Shared vertical custom preset snapshot, falling back to legacy
    /// `mangohud.saved_custom` when `custom_preset` has not been written yet.
    fn effective_custom_preset(&self) -> Option<CustomPresetSnapshot> {
        self.custom_preset
            .clone()
            .or_else(|| self.mangohud.saved_custom.clone())
            .or_else(|| {
                (self.mangohud.preset == HudPreset::Custom).then(|| self.mangohud.custom_snapshot())
            })
            .map(|mut snapshot| {
                snapshot.orientation = HudOrientation::Vertical;
                snapshot
            })
    }

    /// Shared horizontal custom preset snapshot, falling back to
    /// `mangohud.saved_custom_horizontal` when `custom_horizontal_preset` has
    /// not been written yet.
    fn effective_custom_horizontal_preset(&self) -> Option<CustomPresetSnapshot> {
        self.custom_horizontal_preset
            .clone()
            .or_else(|| self.mangohud.saved_custom_horizontal.clone())
            .or_else(|| {
                (self.mangohud.preset == HudPreset::CustomHorizontal)
                    .then(|| self.mangohud.custom_snapshot())
            })
            .map(|mut snapshot| {
                snapshot.orientation = HudOrientation::Horizontal;
                snapshot
            })
    }

    /// Hydrate `profile` with the latest shared vertical and horizontal custom
    /// snapshots from global settings.
    pub fn hydrate_profile(&self, profile: &mut MangoHudProfile) {
        let vertical = self.effective_custom_preset();
        let horizontal = self.effective_custom_horizontal_preset();
        profile.hydrate_global_customs(vertical.as_ref(), horizontal.as_ref());
    }
}

/// Per-game HUD override stored in [`crate::GameSettings`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameHudSettings {
    pub mode: GameHudMode,
    #[serde(default)]
    pub last_mode: GameHudMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_next: Option<bool>,
    pub custom_mangohud: Option<MangoHudProfile>,
    pub custom_metal: Option<MetalHudSettings>,
}

impl GameHudSettings {
    /// Ensure custom profiles are initialized from `global` when switching to
    /// [`GameHudMode::Custom`].
    pub fn ensure_custom_from(&mut self, global: &GlobalHudSettings) {
        if self.custom_mangohud.is_none() {
            let mut profile = global.mangohud.clone();
            global.hydrate_profile(&mut profile);
            self.custom_mangohud = Some(profile);
        } else if let Some(profile) = self.custom_mangohud.as_mut() {
            global.hydrate_profile(profile);
        }
        if self.custom_metal.is_none() {
            self.custom_metal = Some(global.metal.clone());
        }
    }

    /// Replace this game's custom HUD profiles with a fresh copy of `global`.
    pub fn restore_from_global(&mut self, global: &GlobalHudSettings) {
        let mut profile = global.mangohud.clone();
        global.hydrate_profile(&mut profile);
        self.custom_mangohud = Some(profile);
        self.custom_metal = Some(global.metal.clone());
    }
}

/// Final resolved HUD state for a specific game launch.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedHud {
    /// Do not inject or remove any HUD variables.
    Off,
    /// Explicitly suppress HUD for this game (`DISABLE_MANGOHUD=1` / `MTL_HUD_ENABLED=0`).
    Disabled,
    /// Linux: enable MangoHud with a specific Irori-managed profile.
    MangoHudProfile(Box<MangoHudProfile>),
    /// Linux: enable MangoHud using the user's own config files without
    /// writing or exporting `MANGOHUD_CONFIGFILE` / `MANGOHUD_PRESETSFILE`.
    MangoHudUserConfig,
    /// macOS: enable Metal Performance HUD with the selected corner alignment.
    MetalHud(MetalHudSettings),
    /// Windows: enable RTSS with the shared Irori HUD profile.
    RtssProfile(Box<MangoHudProfile>),
}

/// Resolve the effective HUD behavior combining global settings, per-game
/// overrides, and backwards-compatible legacy toggles (`showMangohud` on Linux,
/// `showFps` on macOS).
pub fn resolve_effective_hud(
    global: &GlobalHudSettings,
    game: &GameHudSettings,
    legacy_show_mangohud: bool,
    legacy_show_fps: bool,
    backend: HudBackend,
) -> ResolvedHud {
    let hydrate = |mut profile: MangoHudProfile| {
        global.hydrate_profile(&mut profile);
        Box::new(profile)
    };
    match backend {
        HudBackend::Unsupported => ResolvedHud::Off,
        HudBackend::MangoHud => match game.mode {
            GameHudMode::Disabled => {
                // Honor per-game FPS cap or VSync overrides even when the
                // visual overlay is disabled by running MangoHud headless.
                if let Some(custom) = game.custom_mangohud.as_ref()
                    && (custom.fps_limit.is_some() || custom.vsync != HudVsync::Default)
                {
                    let mut profile = hydrate(custom.clone());
                    profile.no_display = true;
                    ResolvedHud::MangoHudProfile(profile)
                } else {
                    ResolvedHud::Disabled
                }
            }
            GameHudMode::Custom => ResolvedHud::MangoHudProfile(hydrate(
                game.custom_mangohud
                    .clone()
                    .unwrap_or_else(|| global.mangohud.clone()),
            )),
            GameHudMode::MangoHudUserConfig => ResolvedHud::MangoHudUserConfig,
            GameHudMode::InheritGlobal => match global.mode {
                GlobalHudMode::IroriProfile => {
                    ResolvedHud::MangoHudProfile(hydrate(global.mangohud.clone()))
                }
                GlobalHudMode::MangoHudUserConfig => ResolvedHud::MangoHudUserConfig,
                GlobalHudMode::Off if legacy_show_mangohud => {
                    ResolvedHud::MangoHudProfile(hydrate(global.mangohud.clone()))
                }
                GlobalHudMode::Off => ResolvedHud::Off,
            },
        },
        HudBackend::MetalHud => match game.mode {
            GameHudMode::Disabled => ResolvedHud::Disabled,
            GameHudMode::Custom => ResolvedHud::MetalHud(
                game.custom_metal
                    .clone()
                    .unwrap_or_else(|| global.metal.clone()),
            ),
            GameHudMode::MangoHudUserConfig => ResolvedHud::Off,
            GameHudMode::InheritGlobal => match global.mode {
                GlobalHudMode::IroriProfile => ResolvedHud::MetalHud(global.metal.clone()),
                GlobalHudMode::Off | GlobalHudMode::MangoHudUserConfig if legacy_show_fps => {
                    ResolvedHud::MetalHud(global.metal.clone())
                }
                GlobalHudMode::Off | GlobalHudMode::MangoHudUserConfig => ResolvedHud::Off,
            },
        },
        HudBackend::Rtss => match game.mode {
            GameHudMode::Disabled => {
                // Honor per-game FPS cap even when the visual overlay is
                // disabled by running RTSS headless (no OSD slot output).
                if let Some(custom) = game.custom_mangohud.as_ref()
                    && custom.fps_limit.is_some()
                {
                    let mut profile = hydrate(custom.clone());
                    profile.no_display = true;
                    ResolvedHud::RtssProfile(profile)
                } else {
                    ResolvedHud::Disabled
                }
            }
            GameHudMode::Custom => ResolvedHud::RtssProfile(hydrate(
                game.custom_mangohud
                    .clone()
                    .unwrap_or_else(|| global.mangohud.clone()),
            )),
            GameHudMode::MangoHudUserConfig => ResolvedHud::Off,
            GameHudMode::InheritGlobal => match global.mode {
                GlobalHudMode::IroriProfile => {
                    ResolvedHud::RtssProfile(hydrate(global.mangohud.clone()))
                }
                GlobalHudMode::Off | GlobalHudMode::MangoHudUserConfig => ResolvedHud::Off,
            },
        },
    }
}

/// Maximum character length for MangoHud `gpu_text` / `cpu_text` labels so
/// they stay inside column 1 of MangoHud's 3-column vertical ImGui table
/// without overlapping column 2 values (even at `100%` or with `hud_compact`).
const MAX_HUD_LABEL_CHARS: usize = 11;

/// Strip MangoHud config delimiters and control characters from custom GPU/CPU labels.
pub fn sanitize_hud_label(label: &str) -> String {
    label
        .chars()
        .filter(|&c| !matches!(c, '#' | '=' | ',' | ';' | '+' | '\r' | '\n'))
        .collect::<String>()
        .trim()
        .to_string()
}

/// Truncate a sanitized HUD hardware label to at most `MAX_HUD_LABEL_CHARS`
/// characters, appending ASCII `"..."` (MangoHud's default font atlas omits
/// Unicode `U+2026`) and trimming dangling separators before the ellipsis.
pub fn truncate_hud_label(label: &str) -> String {
    const ELLIPSIS: &str = "...";
    const PREFIX_CHARS: usize = MAX_HUD_LABEL_CHARS - ELLIPSIS.len();

    let trimmed = label.trim();
    if trimmed.chars().count() <= MAX_HUD_LABEL_CHARS {
        return trimmed.to_string();
    }

    let raw_prefix: String = trimmed.chars().take(PREFIX_CHARS).collect();
    let clean_prefix = raw_prefix.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '/' | '\\' | '-' | '_' | ':' | '.' | '(' | '[')
    });
    let prefix = if clean_prefix.is_empty() {
        raw_prefix.as_str()
    } else {
        clean_prefix
    };
    format!("{prefix}{ELLIPSIS}")
}

/// Normalize a hex color string to 6 uppercase ASCII hex digits (`RRGGBB`),
/// dropping any leading `#` and any trailing alpha digits (`RRGGBBAA`).
pub fn sanitize_hex6(input: &str, fallback: &str) -> String {
    let stripped = input.trim().trim_start_matches('#');
    let hex_only: String = stripped
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(6)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if hex_only.len() == 6 {
        hex_only
    } else {
        fallback.trim_start_matches('#').to_ascii_uppercase()
    }
}

#[cfg(test)]
mod tests;

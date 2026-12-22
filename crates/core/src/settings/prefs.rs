//! Subsystem preference schemas (backups, multi-device sync, Sunshine, sandbox,
//! web downloads, overlays).
//!
//! These structs serialize into plain `config.json`: credentials and tokens must
//! never be stored here (store them in `irori-secrets`), and backup/sync scopes
//! must never copy store login files.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How often Irori backs up on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupSchedule {
    Off,
    Daily,
    #[default]
    Weekly,
}

/// Maximum automatic snapshots retained per Wine/Proton prefix.
pub const MAX_PREFIX_SNAPSHOTS: u32 = 10;

/// Scheduled backups: when, where, how many and what goes in. Store
/// sign-ins never do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupPrefs {
    pub schedule: BackupSchedule,
    /// Where backups go ("" = the `backups` folder in Irori's data folder).
    pub folder: String,
    /// How many scheduled backups to keep; older ones are removed.
    pub keep: u32,
    /// Back up before a new version of Irori first runs.
    pub before_updates: bool,
    pub settings: bool,
    pub game_settings: bool,
    pub library: bool,
    pub playtime: bool,
    /// Where store games are installed, so a restore attaches them again.
    pub installs: bool,
    /// Copy the downloaded game art too (large; it can be downloaded again).
    pub art: bool,
    /// Automatically snapshot a Wine/Proton prefix before Winetricks or Protontricks runs.
    pub prefix_snapshots_before_tools: bool,
    /// Automatically snapshot a Wine/Proton prefix when switching a game's Wine/Proton version.
    pub prefix_snapshots_before_wine_change: bool,
    /// How many automatic snapshots to keep per prefix (`1..=MAX_PREFIX_SNAPSHOTS`).
    pub prefix_snapshots_keep: u32,
}

impl Default for BackupPrefs {
    fn default() -> Self {
        Self {
            schedule: BackupSchedule::Weekly,
            folder: String::new(),
            keep: 10,
            before_updates: true,
            settings: true,
            game_settings: true,
            library: true,
            playtime: true,
            installs: true,
            art: false,
            prefix_snapshots_before_tools: false,
            prefix_snapshots_before_wine_change: false,
            prefix_snapshots_keep: 3,
        }
    }
}

/// Where the library syncs with Irori on other computers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    #[default]
    Off,
    /// A folder something else keeps in sync (Syncthing, Dropbox, a share).
    Folder,
    /// A WebDAV server; the login is kept with `irori_secrets`.
    Webdav,
    /// A remote of the user's own rclone (`rcloneRemote`); rclone keeps the
    /// account.
    Rclone,
}

/// How custom and added-game artwork travels over Library Sync
/// (`iroriSync.artwork`). Values a newer Irori writes read as
/// [`SyncArtworkMode::LinksOnly`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncArtworkMode {
    /// Never send or apply synced artwork.
    Off,
    /// Sync public `http(s)://` artwork URLs only; local files stay on this computer.
    #[default]
    LinksOnly,
    /// Sync `http(s)://` URLs and copy local image files to sync storage.
    LinksAndFiles,
}

impl<'de> Deserialize<'de> for SyncArtworkMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value.as_str().unwrap_or_default() {
            "off" => SyncArtworkMode::Off,
            "links_and_files" => SyncArtworkMode::LinksAndFiles,
            _ => SyncArtworkMode::LinksOnly,
        })
    }
}

/// Library sync between computers.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncPrefs {
    pub mode: SyncMode,
    pub folder: String,
    /// The WebDAV folder's address, without the login.
    pub webdav_url: String,
    /// What other computers call this one ("" = its host name).
    pub device_name: String,
    /// The rclone remote, with an optional folder (`gdrive:Games`).
    pub rclone_remote: String,
    /// The rclone program; empty finds it on `PATH`.
    pub rclone_path: String,
    /// Cloud copies of backups, Ludusavi's saves and screenshots at the
    /// sync target.
    pub copies: CopyPrefs,
    /// Exchange only playtime and sessions: this computer's favourites,
    /// categories and statuses stay here, and the others' don't change it.
    pub playtime_only: bool,
    /// Whether custom and added-game artwork syncs: off, web links only, or
    /// links plus local image files copied into sync storage.
    pub artwork: SyncArtworkMode,
}

/// When a kind of cloud copy is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyMode {
    #[default]
    Off,
    /// Only when the user asks ("Send now").
    Manual,
    /// On its own, every so often, never while a game runs.
    Automatic,
}

/// What goes to the sync target besides the library.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CopyPrefs {
    /// Irori's scheduled backups (never the store sign-ins).
    pub backups: CopyMode,
    /// Ludusavi's backup folder.
    pub saves: CopyMode,
    /// The screenshots Irori finds (not clips).
    pub screenshots: CopyMode,
}

/// Which of Irori's games Sunshine lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SunshineGames {
    /// Every installed game the library shows.
    #[default]
    Installed,
    /// Installed favourites only.
    Favourites,
}

/// How unlocks show while a game runs (`iroriAchievementToast`), with
/// `iroriAchievementNotices` on: a card in a corner above the game, with
/// the achievement's name and the lines chosen here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AchievementToastPrefs {
    /// Show the card above the game. Off, or where nothing can show above
    /// it, unlocks are announced as a notice (on the desktop while Irori is
    /// in the background).
    pub over_game: bool,
    /// The game's title.
    pub show_game: bool,
    pub show_description: bool,
    /// The share of players who have it.
    pub show_rarity: bool,
    /// How many of the game's achievements are unlocked now.
    pub show_progress: bool,
    /// What it is worth, for stores whose achievements have points.
    pub show_points: bool,
}

impl Default for AchievementToastPrefs {
    fn default() -> Self {
        Self {
            over_game: true,
            show_game: false,
            show_description: true,
            show_rarity: true,
            show_progress: true,
            show_points: false,
        }
    }
}

/// Single-button action triggered by holding Guide and pressing a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverlayChordAction {
    Screenshot,
    Clip,
    Moment,
    Osk,
}

impl OverlayChordAction {
    pub const ALL: [Self; 4] = [Self::Screenshot, Self::Clip, Self::Moment, Self::Osk];

    /// Stable key in [`OverlayPrefs::chords`].
    pub const fn key(self) -> &'static str {
        match self {
            Self::Screenshot => "screenshot",
            Self::Clip => "clip",
            Self::Moment => "moment",
            Self::Osk => "osk",
        }
    }

    /// Default button id (`PadButton::id`) for this action.
    pub const fn default_button(self) -> &'static str {
        match self {
            Self::Screenshot => "right_shoulder",
            Self::Clip => "west",
            Self::Moment => "north",
            Self::Osk => "left_shoulder",
        }
    }
}

/// Pair of buttons used with Guide held to adjust system volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VolumeChordMode {
    DPadVertical,
    DPadHorizontal,
    Shoulders,
}

impl VolumeChordMode {
    pub const ALL: [Self; 3] = [Self::DPadVertical, Self::DPadHorizontal, Self::Shoulders];

    /// Stable id stored under `chords["volume"]`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::DPadVertical => "dpad_vertical",
            Self::DPadHorizontal => "dpad_horizontal",
            Self::Shoulders => "shoulders",
        }
    }

    /// Parse a stored volume chord mode id.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "dpad_vertical" => Some(Self::DPadVertical),
            "dpad_horizontal" => Some(Self::DPadHorizontal),
            "shoulders" => Some(Self::Shoulders),
            _ => None,
        }
    }
}

/// Sentinel stored in [`OverlayPrefs::chords`] when a chord is turned off.
pub const CHORD_NONE: &str = "none";

/// Controller shortcut that opens and closes the in-game overlay while a game runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OverlayToggleTrigger {
    /// Short tap on Guide / Home / Xbox / PS (falls back to `SelectStart` in Steam Game Mode).
    #[default]
    Guide,
    /// `Select + Start` (`Back + Start` / `View + Menu`) chord.
    SelectStart,
}

/// The in-game overlay (`iroriOverlay`): Guide over a game Irori started
/// opens it instead of Big Picture. Off by default while it is in beta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OverlayPrefs {
    pub enabled: bool,
    /// Where the panel sits on the screen.
    pub side: OverlaySide,
    /// Controller trigger that opens and closes the in-game overlay (`toggleTrigger`).
    pub toggle_trigger: OverlayToggleTrigger,
    /// Guide + RB (R1) takes a screenshot (or custom button in `chords`).
    pub screenshot_chord: bool,
    /// Windows and macOS: Ctrl+Shift+S (⌃⇧S) takes a screenshot while a game
    /// Irori started runs, with or without the overlay.
    pub screenshot_key: bool,
    /// Guide + Up/Down change the system's volume (or custom pair in `chords`).
    pub volume_chords: bool,
    /// Guide + Y (Triangle) marks the moment: a screenshot and a journal
    /// note to write later (`momentChord`, or custom button in `chords`).
    pub moment_chord: bool,
    /// How far one press of a volume control moves a volume, in percent
    /// (see [`Self::volume_step`]).
    pub volume_step: u32,
    /// After Guide + Up/Down the new level shows over the game for a moment.
    pub level_notice: bool,
    /// Back + Start (View + Menu) together open and close the overlay where
    /// Guide can't be read while a game has the focus (Windows' XInput).
    pub back_start: bool,
    /// Custom Guide + button bindings (`chords`): maps `"screenshot"`, `"clip"`,
    /// `"moment"` to a button id (`"right_shoulder"`, `"west"`, `"north"`, etc.)
    /// or `"none"`, and `"volume"` to `"dpad_vertical"`, `"dpad_horizontal"`,
    /// or `"shoulders"`. Missing keys use the defaults above.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chords: BTreeMap<String, String>,
}

impl Default for OverlayPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            side: OverlaySide::Right,
            toggle_trigger: OverlayToggleTrigger::Guide,
            screenshot_chord: true,
            screenshot_key: true,
            volume_chords: true,
            moment_chord: true,
            volume_step: 5,
            level_notice: true,
            back_start: true,
            chords: BTreeMap::new(),
        }
    }
}

impl OverlayPrefs {
    /// Effective in-game overlay trigger, forcing [`OverlayToggleTrigger::SelectStart`]
    /// inside Steam Game Mode / Big Picture where SteamOS consumes the Guide button.
    pub fn effective_toggle_trigger(&self, in_steam_gamepad_ui: bool) -> OverlayToggleTrigger {
        if in_steam_gamepad_ui {
            OverlayToggleTrigger::SelectStart
        } else {
            self.toggle_trigger
        }
    }

    /// [`Self::volume_step`] within the offered range, 1 to 25 percent.
    pub fn volume_step(&self) -> i32 {
        self.volume_step.clamp(1, 25) as i32
    }

    /// Effective button id for a single-button Guide chord, or `None` if off.
    pub fn chord_button(&self, action: OverlayChordAction) -> Option<&str> {
        let enabled = match action {
            OverlayChordAction::Screenshot => self.screenshot_chord,
            OverlayChordAction::Moment => self.moment_chord,
            OverlayChordAction::Clip | OverlayChordAction::Osk => true,
        };
        if !enabled {
            return None;
        }
        match self.chords.get(action.key()).map(String::as_str) {
            Some(CHORD_NONE) => None,
            Some(id) if !id.is_empty() => Some(id),
            _ => Some(action.default_button()),
        }
    }

    /// Assign a button id to a single-button Guide chord, or turn it off (`None`).
    /// Swaps cleanly if another single-button chord already uses `button`, and
    /// avoids shoulder conflicts with volume chords.
    pub fn set_chord_button(&mut self, action: OverlayChordAction, button: Option<&str>) {
        let previous = self.chord_button(action).map(str::to_owned);
        match button {
            None => match action {
                OverlayChordAction::Screenshot => self.screenshot_chord = false,
                OverlayChordAction::Moment => self.moment_chord = false,
                OverlayChordAction::Clip | OverlayChordAction::Osk => {
                    self.chords
                        .insert(action.key().to_owned(), CHORD_NONE.to_owned());
                }
            },
            Some(btn) => {
                if let Some(other) = OverlayChordAction::ALL
                    .into_iter()
                    .find(|&other| other != action && self.chord_button(other) == Some(btn))
                {
                    if let Some(prev) = previous.as_deref() {
                        self.store_chord_button(other, prev);
                    } else {
                        self.set_chord_button(other, None);
                    }
                }
                if matches!(btn, "left_shoulder" | "right_shoulder")
                    && self.volume_chord_mode() == Some(VolumeChordMode::Shoulders)
                {
                    self.chords.remove("volume");
                }
                self.store_chord_button(action, btn);
            }
        }
    }

    fn store_chord_button(&mut self, action: OverlayChordAction, btn: &str) {
        match action {
            OverlayChordAction::Screenshot => self.screenshot_chord = true,
            OverlayChordAction::Moment => self.moment_chord = true,
            OverlayChordAction::Clip | OverlayChordAction::Osk => {}
        }
        if btn == action.default_button() {
            self.chords.remove(action.key());
        } else {
            self.chords.insert(action.key().to_owned(), btn.to_owned());
        }
    }

    /// Effective volume chord pair, or `None` if volume chords are off.
    pub fn volume_chord_mode(&self) -> Option<VolumeChordMode> {
        if !self.volume_chords {
            return None;
        }
        match self.chords.get("volume").map(String::as_str) {
            Some(CHORD_NONE) => None,
            Some(id) => Some(VolumeChordMode::from_id(id).unwrap_or(VolumeChordMode::DPadVertical)),
            None => Some(VolumeChordMode::DPadVertical),
        }
    }

    /// Set the volume chord pair, or turn volume chords off (`None`).
    pub fn set_volume_chord_mode(&mut self, mode: Option<VolumeChordMode>) {
        let Some(mode) = mode else {
            self.volume_chords = false;
            return;
        };
        self.volume_chords = true;
        if mode == VolumeChordMode::Shoulders {
            for action in OverlayChordAction::ALL {
                if matches!(
                    self.chord_button(action),
                    Some("left_shoulder" | "right_shoulder")
                ) {
                    self.set_chord_button(action, None);
                }
            }
        }
        if mode == VolumeChordMode::DPadVertical {
            self.chords.remove("volume");
        } else {
            self.chords
                .insert("volume".to_owned(), mode.id().to_owned());
        }
    }
}

/// What applies a game's frame limit (`iroriFpsLimiter`). Values a newer
/// Irori writes read as [`FpsLimiter::Auto`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FpsLimiter {
    /// gamescope, else a shown MangoHud, else DXVK, else a hidden MangoHud.
    #[default]
    Auto,
    Gamescope,
    #[serde(rename = "mangohud")]
    MangoHud,
    Dxvk,
}

impl<'de> Deserialize<'de> for FpsLimiter {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "gamescope" => FpsLimiter::Gamescope,
            "mangohud" => FpsLimiter::MangoHud,
            "dxvk" => FpsLimiter::Dxvk,
            _ => FpsLimiter::Auto,
        })
    }
}

/// Which build the Wine manager installs where a source publishes one for
/// x86-64-v3 processors beside the baseline one (`iroriProtonCpuLevel`).
/// Values a newer Irori writes read as [`ProtonCpuLevel::Auto`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtonCpuLevel {
    /// The x86-64-v3 build when this processor runs it.
    #[default]
    Auto,
    /// Always the baseline x86-64 build.
    Baseline,
    /// Always the x86-64-v3 build.
    V3,
}

impl<'de> Deserialize<'de> for ProtonCpuLevel {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "baseline" => ProtonCpuLevel::Baseline,
            "v3" => ProtonCpuLevel::V3,
            _ => ProtonCpuLevel::Auto,
        })
    }
}

/// Where the in-game overlay's panel sits. Values a newer Irori writes read
/// as [`OverlaySide::Center`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlaySide {
    #[default]
    Center,
    /// Along the left edge, the height of the screen.
    Left,
    /// Along the right edge, the height of the screen.
    Right,
}

impl<'de> Deserialize<'de> for OverlaySide {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "left" => OverlaySide::Left,
            "right" => OverlaySide::Right,
            _ => OverlaySide::Center,
        })
    }
}

/// Irori's games in Sunshine (`iroriSunshine`). Sunshine's own login is
/// kept with `irori_secrets`, not here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SunshinePrefs {
    /// Keep Irori's games among Sunshine's applications.
    pub enabled: bool,
    pub games: SunshineGames,
    /// Add an application that opens Big Picture.
    pub big_picture: bool,
    /// Sunshine's web UI port; 0 reads it from Sunshine's configuration.
    pub port: u16,
    /// Sunshine on another computer: its web UI's address (`htpc.local`,
    /// `192.168.1.20:47990`); empty for this computer.
    pub address: String,
    /// Games in gamescope take the Moonlight client's resolution, frame rate
    /// and HDR when a stream starts them, unless the game sets its own.
    pub match_client: bool,
}

impl Default for SunshinePrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            games: SunshineGames::Installed,
            big_picture: true,
            port: 0,
            address: String::new(),
            match_client: true,
        }
    }
}

/// Global defaults inherited by per-game OptiScaler setups (`iroriOptiscaler`).
/// Stored as plain strings/flags to avoid coupling `irori-core` to `irori-reshade`.
/// Irori-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OptiscalerDefaults {
    /// Release channel: `"stable"` or `"nightly"`.
    pub channel: String,
    /// GPU driver mode: `"mesaAuto"` or `"nvidia"`.
    pub gpu_driver: String,
    /// Proxy file name (`"dxgi.dll"`, `"version.dll"`, `"winmm.dll"`, `"OptiScaler.asi"`, ...).
    pub proxy_dll: String,
    /// Install `plugins/OptiPatcher.asi` and enable `LoadAsiPlugins=true`.
    pub enable_optipatcher: bool,
    /// Default `[Menu] ShortcutKey` Windows VK hex code (e.g. `"0x2E"`, `"0x24"`),
    /// or empty for OptiScaler's default (`auto` / Insert).
    pub shortcut_key: String,
    /// Force NVIDIA Reflex state (`0` = follow game, `1` = force disable, `2` = force enable).
    pub force_reflex: u8,
    /// Force LatencyFlex low-latency limiter (`true` / `false`).
    pub force_latency_flex: bool,
    /// LatencyFlex mode (`0` = Conservative, `1` = Aggressive, `2` = Reflex frame IDs).
    pub latency_flex_mode: u8,
    /// Force FSR 4 INT8 path (for RDNA 3 / older GPUs).
    pub force_fsr4_i8: bool,
    /// Force Machine Learning Frame Generation on RDNA 3 GPUs.
    pub force_mlfg_rdna3: bool,
    /// `[fakenvapi] LowLatencyOutput` preference (`""`/`"auto"`, `"antiLagVk"`,
    /// `"antiLag2"`, `"latencyFlex"`, `"xell"`).
    pub low_latency_output: String,
    /// `[FSR] Fsr4GpuSupport` mode (`0` = Auto, `1` = FP8, `2` = INT8, `4` = INT8 Lite).
    pub fsr4_gpu_mode: u8,
    /// Preferred DirectX 12 upscaler (`"auto"`, `"xess"`, `"fsr21"`, `"fsr22"`, `"fsr31"`, `"dlss"`).
    pub dx12_upscaler: String,
    /// Preferred DirectX 11 / Vulkan upscaler (`"auto"`, `"xess"`, `"fsr22"`, `"fsr31"`, `"dlss"`).
    pub dx11_upscaler: String,
    /// `[FrameGen] FGInput` preference (`"auto"`, `"nofg"`, `"dlssg"`, `"fsrfg"`, `"xefg"`, `"nukems"`).
    pub fg_input: String,
    /// `[FrameGen] FGOutput` preference (`"auto"`, `"nofg"`, `"optifg"`, `"fsrfg"`, `"nukems"`).
    pub fg_output: String,
    /// `[Spoofing] Dxgi` override (`None` = `auto`, `Some(true)` = `true`, `Some(false)` = `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoof_dxgi: Option<bool>,
    /// `[Spoofing] StreamlineSpoofing` override (`None` = `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streamline_spoofing: Option<bool>,
}

impl Default for OptiscalerDefaults {
    fn default() -> Self {
        Self {
            channel: "stable".into(),
            gpu_driver: "mesaAuto".into(),
            proxy_dll: "dxgi.dll".into(),
            enable_optipatcher: false,
            shortcut_key: String::new(),
            force_reflex: 0,
            force_latency_flex: false,
            latency_flex_mode: 0,
            force_fsr4_i8: false,
            force_mlfg_rdna3: false,
            low_latency_output: String::new(),
            fsr4_gpu_mode: 0,
            dx12_upscaler: "auto".into(),
            dx11_upscaler: "auto".into(),
            fg_input: "auto".into(),
            fg_output: "auto".into(),
            spoof_dxgi: None,
            streamline_spoofing: None,
        }
    }
}

/// Which macOS Windows compatibility container holds the Windows Steam client
/// (`iroriMacSteamBottle.kind`). Irori-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MacSteamBottleKind {
    #[serde(alias = "crossover")]
    CrossOver,
    Whisky,
    #[default]
    Managed,
    Custom,
}

impl MacSteamBottleKind {
    /// Human-readable label for the bottle kind.
    pub fn label(self) -> &'static str {
        match self {
            Self::CrossOver => "CrossOver",
            Self::Whisky => "Whisky",
            Self::Managed => "Irori managed",
            Self::Custom => "Custom",
        }
    }
}

/// Configured macOS Windows Steam bottle (`iroriMacSteamBottle`). Irori-only.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MacSteamBottleConfig {
    pub kind: MacSteamBottleKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottle_name: Option<String>,
    pub prefix_path: std::path::PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wine_bin: Option<std::path::PathBuf>,
    pub enabled: bool,
}

impl MacSteamBottleConfig {
    /// Whether the bottle is enabled and points at a non-empty prefix path.
    pub fn is_active(&self) -> bool {
        self.enabled && !self.prefix_path.as_os_str().is_empty()
    }

    /// `prefix_path` with a leading `~` expanded.
    pub fn expanded_prefix_path(&self) -> std::path::PathBuf {
        crate::paths::expand_home(&self.prefix_path.to_string_lossy())
    }

    /// `wine_bin` with a leading `~` expanded, when configured and non-empty.
    pub fn expanded_wine_bin(&self) -> Option<std::path::PathBuf> {
        let bin = self.wine_bin.as_ref()?;
        let text = bin.to_string_lossy();
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| crate::paths::expand_home(trimmed))
    }

    /// Short display name for UI badges and selectors.
    pub fn display_label(&self) -> String {
        if let Some(name) = self
            .bottle_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            return name.to_string();
        }
        self.prefix_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| self.kind.label().to_string())
    }
}

/// Custom data folders for external game launchers (`iroriLauncherPaths`),
/// used when a launcher is portable, installed on another drive, or uses a
/// non-standard config path. Empty strings fall back to automatic discovery.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LauncherPaths {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub heroic: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lutris: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bottles: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub faugus: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub playnite: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub scummvm: String,
}

impl LauncherPaths {
    fn non_empty(raw: &str) -> Option<std::path::PathBuf> {
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| crate::paths::expand_home(trimmed))
    }

    pub fn heroic_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.heroic)
    }

    pub fn lutris_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.lutris)
    }

    pub fn bottles_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.bottles)
    }

    pub fn faugus_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.faugus)
    }

    pub fn playnite_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.playnite)
    }

    pub fn scummvm_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.scummvm)
    }

    pub fn for_id(&self, id: &str) -> Option<std::path::PathBuf> {
        match id {
            "heroic" => self.heroic_path(),
            "lutris" => self.lutris_path(),
            "bottles" => self.bottles_path(),
            "faugus" => self.faugus_path(),
            "playnite" => self.playnite_path(),
            "scummvm" => self.scummvm_path(),
            _ => None,
        }
    }

    pub fn set_for_id(&mut self, id: &str, value: Option<String>) {
        let next = value.unwrap_or_default();
        match id {
            "heroic" => self.heroic = next,
            "lutris" => self.lutris = next,
            "bottles" => self.bottles = next,
            "faugus" => self.faugus = next,
            "playnite" => self.playnite = next,
            "scummvm" => self.scummvm = next,
            _ => {}
        }
    }
}

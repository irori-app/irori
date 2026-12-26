//! Big Picture preferences that belong to this computer rather than to a
//! theme (`iroriBigPicture`): navigation sounds and the idle screen.

use serde::{Deserialize, Serialize};

/// Big Picture's own preferences (`iroriBigPicture`). Irori-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BigPicturePrefs {
    /// Short tactile sounds when focus moves, something opens or closes
    /// (`sounds`, soft tactile console cues by default).
    pub sounds: NavSounds,
    /// Their loudness in percent (`soundVolume`, 1–100).
    pub sound_volume: u32,
    /// Minutes without input before the idle screen shows (`idleMinutes`,
    /// 0 = never, the default).
    pub idle_minutes: u32,
    /// What the idle screen shows (`idleScreen`).
    pub idle_screen: IdleScreen,
    /// Automatically mute a running game when minimized to Big Picture
    /// (`muteBackgroundGame`, on by default).
    pub mute_background_game: bool,
    /// Temporary MangoHud FPS cap while a game is minimized in the background
    /// (`backgroundFpsCap`, 10 FPS by default, 0 = disabled).
    pub background_fps_cap: u32,
    /// Pause Irori's session playtime counter while a game is minimized in the
    /// background (`pausePlaytimeWhenMinimized`, on by default).
    pub pause_playtime_when_minimized: bool,
    /// Startup splash and boot jingle when entering Big Picture (`startupIntro`).
    pub startup_intro: StartupIntroMode,
    /// The full-screen splash while a game launches from Play (`launchSplash`).
    pub launch_splash: LaunchSplashLayout,
    /// Preferred monitor/output identifier for Big Picture and `irori-session`
    /// (`preferredDisplay`: connector name like `"DP-1"` on Linux, display UUID
    /// or device name on Windows/macOS; `None` = follow primary/auto).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_display: Option<String>,
    /// Opt-in: pause offline single-player games with `SIGSTOP` when Linux
    /// suspends and resume with `SIGCONT` on wake (`pauseGameOnSleep`, default
    /// `false`; never freezes online or anti-cheat games).
    #[serde(default)]
    pub pause_game_on_sleep: bool,
    /// Optional Big Picture cover shape override (`"auto"`, `"portrait"`,
    /// `"square"`, `"landscape"`), saved directly without cloning theme files.
    #[serde(default)]
    pub cover_shape: Option<String>,
    /// Last 5 non-empty Big Picture search queries, most recent first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_searches: Vec<String>,
    /// Derive Big Picture's accent color dynamically from the focused game's
    /// artwork (`autoAccent`, contrast-clamped for dark and light themes).
    #[serde(default)]
    pub auto_accent: bool,
    /// Expand the focused cover toward a 16:9 banner on Home's Shelves layout
    /// when the game has wide cover or hero artwork (`expandFocusedCover`).
    #[serde(default)]
    pub expand_focused_cover: bool,
    /// Optional local folder containing custom UI navigation WAV cues
    /// (supports both Irori cue names and Steam Deck AudioLoader packs).
    #[serde(default)]
    pub custom_sound_pack: Option<String>,
    /// Play a declarative pack's bundled `sounds/ambient.*` background music
    /// as the lowest-priority ambient BGM slot (`packAmbientEnabled`, on by
    /// default).
    #[serde(default = "default_true")]
    pub pack_ambient_enabled: bool,
    /// Optional Big Picture game-artwork backdrop blur override (`"off"`,
    /// `"standard"`, `"soft"`; `None` preserves per-view / pack defaults).
    #[serde(default)]
    pub backdrop_blur: Option<String>,
    /// Optional Big Picture game-artwork backdrop opacity override (`0..=100`%;
    /// `None` preserves per-view / pack defaults).
    #[serde(default)]
    pub backdrop_opacity: Option<u8>,
}

fn default_true() -> bool {
    true
}

impl Default for BigPicturePrefs {
    fn default() -> Self {
        Self {
            sounds: NavSounds::Soft,
            sound_volume: 40,
            idle_minutes: 0,
            idle_screen: IdleScreen::Slideshow,
            mute_background_game: true,
            background_fps_cap: 10,
            pause_playtime_when_minimized: true,
            startup_intro: StartupIntroMode::VoiceAndChime,
            launch_splash: LaunchSplashLayout::Centred,
            preferred_display: None,
            pause_game_on_sleep: false,
            cover_shape: None,
            recent_searches: Vec::new(),
            auto_accent: false,
            expand_focused_cover: false,
            custom_sound_pack: None,
            pack_ambient_enabled: true,
            backdrop_blur: None,
            backdrop_opacity: None,
        }
    }
}

impl BigPicturePrefs {
    /// Maximum number of recent Big Picture search queries remembered.
    pub const MAX_RECENT_SEARCHES: usize = 5;

    /// [`Self::sound_volume`] as a factor, kept to 1–100 %.
    pub fn sound_gain(&self) -> f32 {
        self.sound_volume.clamp(1, 100) as f32 / 100.0
    }

    /// How long Big Picture waits before the idle screen, `None` for never.
    /// At most a day.
    pub fn idle_after(&self) -> Option<std::time::Duration> {
        (self.idle_minutes > 0)
            .then(|| std::time::Duration::from_secs(u64::from(self.idle_minutes.min(1440)) * 60))
    }

    /// Remember `query` at the front of [`Self::recent_searches`], skipping
    /// single-character queries, deduplicating case-insensitively, and capping
    /// at [`Self::MAX_RECENT_SEARCHES`]. Returns whether the list changed.
    pub fn record_recent_search(&mut self, query: &str) -> bool {
        let trimmed = query.trim();
        if trimmed.chars().count() < 2 {
            return false;
        }
        if self
            .recent_searches
            .first()
            .is_some_and(|first| first == trimmed)
        {
            return false;
        }
        self.recent_searches
            .retain(|existing| !existing.eq_ignore_ascii_case(trimmed));
        self.recent_searches.insert(0, trimmed.to_owned());
        self.recent_searches.truncate(Self::MAX_RECENT_SEARCHES);
        true
    }
}

/// Big Picture's navigation sounds (`sounds`). Values a newer Irori writes
/// read as [`NavSounds::Off`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NavSounds {
    #[default]
    Off,
    /// Rounded sine tones.
    Soft,
    /// Brighter, shorter blips, as older consoles made.
    Classic,
}

impl<'de> Deserialize<'de> for NavSounds {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "soft" => NavSounds::Soft,
            "classic" => NavSounds::Classic,
            _ => NavSounds::Off,
        })
    }
}

/// What Big Picture's idle screen shows (`idleScreen`). Values a newer
/// Irori writes read as [`IdleScreen::Slideshow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IdleScreen {
    /// The library's art, one game after another, with the clock.
    #[default]
    Slideshow,
    /// The screen darkened, with the clock.
    Dim,
}

impl<'de> Deserialize<'de> for IdleScreen {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "dim" => IdleScreen::Dim,
            _ => IdleScreen::Slideshow,
        })
    }
}

/// Startup splash and boot jingle mode when entering Big Picture
/// (`startupIntro`). Values a newer Irori writes read as
/// [`StartupIntroMode::VoiceAndChime`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupIntroMode {
    /// Animated logo splash with the "Irori" vocal + console chime.
    #[default]
    VoiceAndChime,
    /// Animated logo splash with the console chime only.
    ChimeOnly,
    /// Animated logo splash with no startup sound.
    VisualOnly,
    /// Skip the startup splash and boot jingle completely.
    Off,
}

impl<'de> Deserialize<'de> for StartupIntroMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "chime_only" => StartupIntroMode::ChimeOnly,
            "visual_only" => StartupIntroMode::VisualOnly,
            "off" => StartupIntroMode::Off,
            _ => StartupIntroMode::VoiceAndChime,
        })
    }
}

/// Where the launch splash puts the game's logo and the launch status
/// (`launchSplash`). Values a newer Irori writes read as
/// [`LaunchSplashLayout::Centred`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchSplashLayout {
    /// Logo in the middle, the status under it.
    #[default]
    Centred,
    /// Logo and status in the bottom-left corner, over a cinematic veil.
    Cinema,
    /// No splash: Big Picture stays as it is while the game starts.
    Off,
}

impl<'de> Deserialize<'de> for LaunchSplashLayout {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "cinema" => LaunchSplashLayout::Cinema,
            "off" => LaunchSplashLayout::Off,
            _ => LaunchSplashLayout::Centred,
        })
    }
}

#[cfg(test)]
mod tests;

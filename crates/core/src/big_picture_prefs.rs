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
    /// Play the focused game's own music (`gameMusic`, on by default; a game
    /// without songs stays silent).
    pub game_music: bool,
    /// Its loudness in percent (`musicVolume`, 1–100).
    pub music_volume: u32,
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
            game_music: true,
            music_volume: 50,
        }
    }
}

impl BigPicturePrefs {
    /// [`Self::sound_volume`] as a factor, kept to 1–100 %.
    pub fn sound_gain(&self) -> f32 {
        self.sound_volume.clamp(1, 100) as f32 / 100.0
    }

    /// [`Self::music_volume`] as a factor, kept to 1–100 %.
    pub fn music_gain(&self) -> f32 {
        self.music_volume.clamp(1, 100) as f32 / 100.0
    }

    /// How long Big Picture waits before the idle screen, `None` for never.
    /// At most a day.
    pub fn idle_after(&self) -> Option<std::time::Duration> {
        (self.idle_minutes > 0)
            .then(|| std::time::Duration::from_secs(u64::from(self.idle_minutes.min(1440)) * 60))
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
mod tests {
    use super::*;

    #[test]
    fn reads_leniently_and_keeps_the_volume_in_range() {
        let prefs: BigPicturePrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs, BigPicturePrefs::default());
        let prefs: BigPicturePrefs =
            serde_json::from_str(r#"{"sounds":"classic","soundVolume":400}"#).unwrap();
        assert_eq!(prefs.sounds, NavSounds::Classic);
        assert_eq!(prefs.sound_gain(), 1.0);
        let prefs: BigPicturePrefs = serde_json::from_str(r#"{"sounds":"chiptune"}"#).unwrap();
        assert_eq!(prefs.sounds, NavSounds::Off);
        assert_eq!(serde_json::to_value(NavSounds::Soft).unwrap(), "soft");
        assert_eq!(prefs.idle_after(), None, "off unless chosen");
        let prefs: BigPicturePrefs =
            serde_json::from_str(r#"{"idleMinutes":5,"idleScreen":"dim"}"#).unwrap();
        assert_eq!(
            prefs.idle_after(),
            Some(std::time::Duration::from_secs(300))
        );
        assert_eq!(prefs.idle_screen, IdleScreen::Dim);
        let prefs: BigPicturePrefs = serde_json::from_str(r#"{"idleScreen":"aquarium"}"#).unwrap();
        assert_eq!(prefs.idle_screen, IdleScreen::Slideshow);
        assert!(prefs.mute_background_game);
        assert_eq!(prefs.background_fps_cap, 10);
        assert!(prefs.pause_playtime_when_minimized);

        let custom: BigPicturePrefs = serde_json::from_str(
            r#"{"muteBackgroundGame":false,"backgroundFpsCap":15,"pausePlaytimeWhenMinimized":false,"startupIntro":"chime_only"}"#,
        )
        .unwrap();
        assert!(!custom.mute_background_game);
        assert_eq!(custom.background_fps_cap, 15);
        assert!(!custom.pause_playtime_when_minimized);
        assert_eq!(custom.startup_intro, StartupIntroMode::ChimeOnly);

        let fallback: BigPicturePrefs =
            serde_json::from_str(r#"{"startupIntro":"future_mode"}"#).unwrap();
        assert_eq!(fallback.startup_intro, StartupIntroMode::VoiceAndChime);
        assert_eq!(
            serde_json::to_value(StartupIntroMode::VisualOnly).unwrap(),
            "visual_only"
        );
        assert_eq!(serde_json::to_value(StartupIntroMode::Off).unwrap(), "off");
    }

    #[test]
    fn game_music_is_on_at_half_volume_unless_chosen() {
        let prefs: BigPicturePrefs = serde_json::from_str("{}").unwrap();
        assert!(prefs.game_music);
        assert_eq!(prefs.music_gain(), 0.5);
        let prefs: BigPicturePrefs =
            serde_json::from_str(r#"{"gameMusic":false,"musicVolume":0}"#).unwrap();
        assert!(!prefs.game_music);
        assert_eq!(prefs.music_gain(), 0.01);
    }

    #[test]
    fn the_launch_splash_is_centred_unless_chosen() {
        let prefs: BigPicturePrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.launch_splash, LaunchSplashLayout::Centred);
        for (raw, layout) in [
            ("cinema", LaunchSplashLayout::Cinema),
            ("off", LaunchSplashLayout::Off),
            ("centred", LaunchSplashLayout::Centred),
            ("hologram", LaunchSplashLayout::Centred),
        ] {
            let json = format!(r#"{{"launchSplash":"{raw}"}}"#);
            let prefs: BigPicturePrefs = serde_json::from_str(&json).unwrap();
            assert_eq!(prefs.launch_splash, layout, "{raw}");
        }
        assert_eq!(
            serde_json::to_value(LaunchSplashLayout::Cinema).unwrap(),
            "cinema"
        );
    }
}

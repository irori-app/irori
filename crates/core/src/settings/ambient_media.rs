//! Preferences for Big Picture video previews, collection/library/theme music
//! (`iroriAmbientMedia`), and optional ScreenScraper media downloads
//! (`iroriScreenScraper`). Both are strictly local to this computer
//! (`AppSettings` is never synced across devices).

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Preset preview start delays shown in Big Picture and Settings, in ms.
pub const PREVIEW_DELAY_PRESETS_MS: [u32; 7] = [500, 1000, 1500, 2000, 2500, 3000, 5000];

const MIN_DELAY_MS: u32 = 500;
const MAX_DELAY_MS: u32 = 10_000;

/// Supported local video file extensions (lowercase, without leading dot).
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "webm", "mkv", "mov", "m4v"];

/// Supported local audio file extensions (lowercase, without leading dot).
pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "ogg", "opus", "flac", "wav", "m4a", "aac"];

/// Whether `ext` (case-insensitive, without dot) is a supported video format.
pub fn is_video_extension(ext: &str) -> bool {
    VIDEO_EXTENSIONS
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
}

/// Whether `ext` (case-insensitive, without dot) is a supported audio format.
pub fn is_audio_extension(ext: &str) -> bool {
    AUDIO_EXTENSIONS
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
}

/// Where automatic music playback runs (`iroriAmbientMedia.scope`). Values a
/// newer Irori writes fall back leniently to [`AmbientMediaScope::Both`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbientMediaScope {
    Off,
    BigPictureOnly,
    DesktopOnly,
    #[default]
    Both,
}

impl AmbientMediaScope {
    pub const ALL: [AmbientMediaScope; 4] = [
        AmbientMediaScope::Off,
        AmbientMediaScope::BigPictureOnly,
        AmbientMediaScope::DesktopOnly,
        AmbientMediaScope::Both,
    ];

    pub fn allows_desktop(self) -> bool {
        matches!(self, Self::DesktopOnly | Self::Both)
    }

    pub fn allows_big_picture(self) -> bool {
        matches!(self, Self::BigPictureOnly | Self::Both)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::BigPictureOnly => "big_picture_only",
            Self::DesktopOnly => "desktop_only",
            Self::Both => "both",
        }
    }

    pub fn step(self, delta: isize) -> Self {
        let ix = Self::ALL.iter().position(|s| *s == self).unwrap_or(3) as isize;
        let len = Self::ALL.len() as isize;
        Self::ALL[(ix + delta).rem_euclid(len) as usize]
    }
}

impl<'de> Deserialize<'de> for AmbientMediaScope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "off" => Self::Off,
            "big_picture_only" => Self::BigPictureOnly,
            "desktop_only" => Self::DesktopOnly,
            _ => Self::Both,
        })
    }
}

/// Local preferences for previews and background music (`iroriAmbientMedia`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RawAmbientMediaPrefs", rename_all = "camelCase")]
pub struct AmbientMediaPrefs {
    /// Where automatic music playback is allowed.
    pub scope: AmbientMediaScope,
    /// Play video previews when focus rests on a game in Big Picture.
    pub game_previews: bool,
    /// Stream direct HTTPS store trailers in Big Screen when a game has no
    /// local or ScreenScraper video. On by default; can be toggled off in Big
    /// Screen Quick Access or Desktop Settings, and never runs in Offline mode.
    pub store_trailer_fallback: bool,
    /// One-time migration marker so installs that persisted
    /// `"storeTrailerFallback": false` under the old opt-in default are
    /// upgraded to `true` once while preserving any later opt-out.
    pub store_trailer_v2: bool,
    /// Delay before a Big Picture game preview starts, in milliseconds.
    pub preview_delay_ms: u32,
    /// Play preview audio in Big Picture (with 0.6s fade-in).
    pub preview_sound: bool,
    /// Big Picture preview audio volume in percent (0..=100).
    pub preview_volume: u32,
    /// Play per-collection music while viewing a collection (or a game page
    /// opened from it).
    pub collection_music: bool,
    /// Play per-game theme music on the game page, Focus view, or Big Picture.
    pub theme_music: bool,
    /// Collection, library, and theme music volume in percent (0..=100).
    pub music_volume: u32,
    /// Optional fallback audio file or folder played when outside a collection
    /// that has its own music.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_music: Option<String>,
    /// Last directory opened when picking a local preview video.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_video_dir: Option<String>,
    /// Last directory opened when picking local music or a music folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_music_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawAmbientMediaPrefs {
    scope: AmbientMediaScope,
    game_previews: bool,
    store_trailer_fallback: bool,
    store_trailer_v2: bool,
    preview_delay_ms: u32,
    preview_sound: bool,
    preview_volume: u32,
    collection_music: bool,
    theme_music: bool,
    music_volume: u32,
    global_music: Option<String>,
    last_video_dir: Option<String>,
    last_music_dir: Option<String>,
}

impl Default for RawAmbientMediaPrefs {
    fn default() -> Self {
        Self {
            scope: AmbientMediaScope::Both,
            game_previews: true,
            store_trailer_fallback: true,
            store_trailer_v2: false,
            preview_delay_ms: 500,
            preview_sound: true,
            preview_volume: 50,
            collection_music: true,
            theme_music: true,
            music_volume: 40,
            global_music: None,
            last_video_dir: None,
            last_music_dir: None,
        }
    }
}

impl From<RawAmbientMediaPrefs> for AmbientMediaPrefs {
    fn from(raw: RawAmbientMediaPrefs) -> Self {
        Self {
            scope: raw.scope,
            game_previews: raw.game_previews,
            store_trailer_fallback: !raw.store_trailer_v2 || raw.store_trailer_fallback,
            store_trailer_v2: true,
            preview_delay_ms: raw.preview_delay_ms,
            preview_sound: raw.preview_sound,
            preview_volume: raw.preview_volume,
            collection_music: raw.collection_music,
            theme_music: raw.theme_music,
            music_volume: raw.music_volume,
            global_music: raw.global_music,
            last_video_dir: raw.last_video_dir,
            last_music_dir: raw.last_music_dir,
        }
    }
}

impl Default for AmbientMediaPrefs {
    fn default() -> Self {
        Self::from(RawAmbientMediaPrefs::default())
    }
}

impl AmbientMediaPrefs {
    pub fn preview_delay(&self) -> Duration {
        Duration::from_millis(u64::from(
            self.preview_delay_ms.clamp(MIN_DELAY_MS, MAX_DELAY_MS),
        ))
    }

    pub fn preview_gain(&self) -> f32 {
        self.preview_volume.min(100) as f32 / 100.0
    }

    pub fn music_gain(&self) -> f32 {
        self.music_volume.min(100) as f32 / 100.0
    }

    pub fn global_music_path(&self) -> Option<&str> {
        self.global_music
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

fn default_true() -> bool {
    true
}

/// Optional ScreenScraper settings (`iroriScreenScraper`). User credentials
/// live exclusively in `<config>/screenscraper.json` via `irori_secrets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenScraperPrefs {
    /// Whether the ScreenScraper integration is turned on.
    pub enabled: bool,
    /// Prefer `video-normalized` (~480p with leveled audio) over original `video`.
    pub prefer_compact_video: bool,
    /// Automatically download videos, artwork, and game info for newly discovered ROMs.
    #[serde(default = "default_true")]
    pub auto_scrape_new_roms: bool,
    pub download_videos: bool,
}

impl Default for ScreenScraperPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            prefer_compact_video: false,
            auto_scrape_new_roms: true,
            download_videos: false,
        }
    }
}

#[cfg(test)]
#[path = "ambient_media_tests.rs"]
mod tests;

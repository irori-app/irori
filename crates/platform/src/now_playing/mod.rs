//! Event-driven native media mini-player service (MPRIS on Linux, system
//! bridges elsewhere) with `ytm-rs` detection and 1-click launch.
//!
//! Never polls in a loop: on Linux it subscribes to D-Bus `NameOwnerChanged`
//! and `PropertiesChanged` signals over `ashpd::zbus` (`async-io`), costing
//! 0% CPU while idle.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_os = "linux"))]
mod other;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(not(target_os = "linux"))]
use other as platform;

use std::sync::Arc;

use anyhow::Result;
use irori_core::{Event, EventBus};
use parking_lot::RwLock;

/// One active media player exposed by the desktop (e.g. `ytm-rs`, YouTube
/// Music browser tab, Spotify, Cider, VLC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaPlayerInfo {
    /// Stable identifier (D-Bus well-known name on Linux, app id elsewhere).
    pub id: String,
    /// Human-friendly player name (e.g. "ytm-rs", "Spotify", "Chromium").
    pub identity: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_url: Option<String>,
    /// Revision fingerprint for local `file://` artwork (derived from file
    /// mtime + size) so in-place temp file overwrites (e.g. KDE Plasma browser
    /// integration) reliably invalidate cached artwork.
    pub art_rev: u64,
    pub playing: bool,
    /// Player-level volume in percent (0..=100), independent of game audio.
    pub volume_percent: Option<u32>,
    pub duration_secs: u64,
}

/// Snapshot of system media playback shown in the Desktop sidebar, Big Picture
/// Quick Access, and the In-Game Overlay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NowPlayingState {
    pub players: Vec<MediaPlayerInfo>,
    /// User-selected player id, if pinned.
    pub selected: Option<String>,
    /// Whether `ytm-rs` is available on `PATH` for 1-click launch.
    pub ytm_rs_installed: bool,
}

impl NowPlayingState {
    /// Pick the player to display and control:
    /// 1. User-selected player if it is playing;
    /// 2. Any currently playing player (preferring `ytm-rs` if multiple play);
    /// 3. User-selected (or last-controlled) player if still alive when paused;
    /// 4. `ytm-rs` if open;
    /// 5. First discovered player.
    pub fn active_player(&self) -> Option<&MediaPlayerInfo> {
        if let Some(sel) = &self.selected
            && let Some(p) = self.players.iter().find(|p| &p.id == sel && p.playing)
        {
            return Some(p);
        }
        if let Some(p) = self.players.iter().find(|p| p.playing && is_ytm_player(p)) {
            return Some(p);
        }
        if let Some(p) = self.players.iter().find(|p| p.playing) {
            return Some(p);
        }
        if let Some(sel) = &self.selected
            && let Some(p) = self.players.iter().find(|p| &p.id == sel)
        {
            return Some(p);
        }
        if let Some(p) = self.players.iter().find(|p| is_ytm_player(p)) {
            return Some(p);
        }
        self.players.first()
    }

    /// Next player id when cycling through connected players.
    pub fn next_player_id(&self) -> Option<String> {
        if self.players.len() <= 1 {
            return self.players.first().map(|p| p.id.clone());
        }
        let current = self.active_player().map(|p| p.id.as_str());
        let ix = current
            .and_then(|id| self.players.iter().position(|p| p.id == id))
            .unwrap_or(0);
        let next = (ix + 1) % self.players.len();
        self.players.get(next).map(|p| p.id.clone())
    }
}

pub(crate) fn is_ytm_player(player: &MediaPlayerInfo) -> bool {
    let id = player.id.to_ascii_lowercase();
    let name = player.identity.to_ascii_lowercase();
    id.contains("ytm") || name.contains("ytm") || name.contains("youtube music")
}

/// Convert MPRIS float volume (`0.0..=1.0`) to clamped percent (`0..=100`).
pub(crate) fn volume_to_percent(vol: f64) -> u32 {
    if !vol.is_finite() {
        return 100;
    }
    (vol.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// Clamp and step a percent volume by `delta` (`-100..=100`) to `0.0..=1.0`.
pub(crate) fn step_volume_fraction(current_percent: u32, delta_percent: i32) -> f64 {
    let next = (current_percent as i32 + delta_percent).clamp(0, 100);
    f64::from(next) / 100.0
}

pub struct NowPlayingService {
    state: RwLock<NowPlayingState>,
}

impl Default for NowPlayingService {
    fn default() -> Self {
        Self {
            state: RwLock::new(NowPlayingState::default()),
        }
    }
}

impl NowPlayingService {
    pub fn snapshot(&self) -> NowPlayingState {
        self.state.read().clone()
    }

    pub fn update(&self, mutate: impl FnOnce(&mut NowPlayingState)) -> bool {
        let mut guard = self.state.write();
        let before = guard.clone();
        mutate(&mut guard);
        *guard != before
    }
    pub fn pin_active_player(&self) -> Option<MediaPlayerInfo> {
        let player = self.snapshot().active_player().cloned()?;
        self.update(|s| s.selected = Some(player.id.clone()));
        Some(player)
    }

    /// Start watching system media players and emit `Event::NowPlayingChanged`.
    pub async fn watch(self: Arc<Self>, bus: EventBus) {
        let ytm = irori_core_io::host::find_program("ytm-rs").await.is_some();
        if self.update(|s| s.ytm_rs_installed = ytm) {
            bus.emit(Event::NowPlayingChanged);
        }
        platform::watch(self, bus).await;
    }

    /// Toggle play/pause on the active media player.
    pub async fn play_pause(self: &Arc<Self>, bus: &EventBus) -> Result<()> {
        let Some(player) = self.pin_active_player() else {
            return Ok(());
        };
        platform::play_pause(&player.id, self, bus).await
    }

    /// Skip to the next track on the active media player.
    pub async fn next(self: &Arc<Self>, bus: &EventBus) -> Result<()> {
        let Some(player) = self.pin_active_player() else {
            return Ok(());
        };
        platform::next(&player.id, self, bus).await
    }

    /// Go to the previous track on the active media player.
    pub async fn previous(self: &Arc<Self>, bus: &EventBus) -> Result<()> {
        let Some(player) = self.pin_active_player() else {
            return Ok(());
        };
        platform::previous(&player.id, self, bus).await
    }

    /// Adjust the active media player's own volume by `delta_percent`.
    pub async fn step_volume(self: &Arc<Self>, bus: &EventBus, delta_percent: i32) -> Result<()> {
        let mut target = None;
        let changed = self.update(|s| {
            let Some(id) = s.active_player().map(|p| p.id.clone()) else {
                return;
            };
            s.selected = Some(id.clone());
            if let Some(p) = s.players.iter_mut().find(|p| p.id == id) {
                let current = p.volume_percent.unwrap_or(100);
                let next_frac = step_volume_fraction(current, delta_percent);
                let next_pct = volume_to_percent(next_frac);
                p.volume_percent = Some(next_pct);
                target = Some((id, next_frac));
            }
        });
        if changed {
            bus.emit(Event::NowPlayingChanged);
        }
        let Some((id, next)) = target else {
            return Ok(());
        };
        platform::set_volume(&id, next, self, bus).await
    }

    /// Cycle to the next discovered media player.
    pub fn cycle_player(&self, bus: &EventBus) {
        if self.update(|s| s.selected = s.next_player_id()) {
            bus.emit(Event::NowPlayingChanged);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, identity: &str, playing: bool) -> MediaPlayerInfo {
        MediaPlayerInfo {
            id: id.into(),
            identity: identity.into(),
            title: "Track".into(),
            artist: "Artist".into(),
            album: String::new(),
            art_url: None,
            art_rev: 0,
            playing,
            volume_percent: Some(80),
            duration_secs: 200,
        }
    }

    #[test]
    fn active_player_prefers_selected_then_playing_ytm_then_playing_then_ytm() {
        let mut state = NowPlayingState {
            players: vec![
                sample("org.mpris.MediaPlayer2.spotify", "Spotify", false),
                sample("org.mpris.MediaPlayer2.ytm-rs", "ytm-rs", false),
            ],
            selected: None,
            ytm_rs_installed: true,
        };
        assert_eq!(
            state.active_player().map(|p| p.identity.as_str()),
            Some("ytm-rs")
        );

        state.players[0].playing = true;
        assert_eq!(
            state.active_player().map(|p| p.identity.as_str()),
            Some("Spotify")
        );

        state.players[1].playing = true;
        assert_eq!(
            state.active_player().map(|p| p.identity.as_str()),
            Some("ytm-rs")
        );

        state.selected = Some("org.mpris.MediaPlayer2.spotify".into());
        assert_eq!(
            state.active_player().map(|p| p.identity.as_str()),
            Some("Spotify")
        );
        assert_eq!(
            state.next_player_id().as_deref(),
            Some("org.mpris.MediaPlayer2.ytm-rs")
        );
    }

    #[test]
    fn volume_helpers_clamp_cleanly() {
        assert_eq!(volume_to_percent(0.75), 75);
        assert_eq!(volume_to_percent(1.4), 100);
        assert_eq!(volume_to_percent(-0.2), 0);
        assert_eq!(volume_to_percent(f64::NAN), 100);
        assert!((step_volume_fraction(95, 10) - 1.0).abs() < 1e-6);
        assert!((step_volume_fraction(5, -10) - 0.0).abs() < 1e-6);
    }
}

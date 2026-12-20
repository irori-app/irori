//! A game's own music: the songs the user gives it, kept in a folder per
//! game under Irori's data (not its cache, as they are the user's copies),
//! the main one leading ([`songs`]), and playing them while Big Picture
//! has the game focused or its page is open ([`Backend::play_game_music`]).
//!
//! Irori links no audio library. ffmpeg decodes a song to raw samples,
//! Irori scales them for the volume and the fades ([`player`]), and the
//! system plays them: Windows through `waveOut` (`PlaySoundW`, which the
//! navigation sounds use, plays one sound at a time and would cut the
//! music), Linux and macOS through a second ffmpeg writing to the sound
//! output trailers use. Nothing runs while no music plays.

mod player;
mod songs;

#[cfg(windows)]
#[path = "music/waveout.rs"]
mod output;
#[cfg(not(windows))]
#[path = "music/ffmpeg_out.rs"]
mod output;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::process::CancellationToken;
use irori_core::{GameId, Paths};
use tokio::sync::watch;

use crate::Backend;
pub use songs::{SONG_SUFFIXES, Song, is_song};

/// Where a game's songs are kept.
pub fn folder(id: &GameId) -> PathBuf {
    folder_in(&Paths::get().data, id)
}

fn folder_in(data: &Path, id: &GameId) -> PathBuf {
    data.join("music")
        .join(id.runner.id())
        .join(irori_core::paths::sanitize(&id.app_name))
}

/// The game's music folder, created the first time so the user has
/// somewhere to drop songs. Touches the disk: call off the UI thread.
pub fn ensure_folder(id: &GameId) -> Result<PathBuf> {
    let folder = folder(id);
    std::fs::create_dir_all(&folder)
        .with_context(|| format!("couldn't create {}", folder.display()))?;
    Ok(folder)
}

/// The game's songs, the main one first. Touches the disk: call off the UI
/// thread.
pub fn game_songs(id: &GameId) -> Vec<Song> {
    songs::list(&folder(id))
}

/// Make `song` (a file name) the game's main song. Touches the disk.
pub fn set_main_song(id: &GameId, song: &str) -> Result<()> {
    songs::set_main(&folder(id), song)
}

/// Copy the songs among `sources` into the game's music folder, answering
/// how many. Touches the disk.
pub fn add_songs(id: &GameId, sources: &[PathBuf]) -> Result<usize> {
    songs::add(&folder(id), sources)
}

/// Move `song` (a file name) to the system's trash, or delete Irori's copy
/// where there is no trash. Touches the disk, and may wait a moment while
/// the song is still being read.
pub fn remove_song(id: &GameId, song: &str) -> Result<()> {
    songs::remove(&folder(id), song, crate::trash::trash)
}

/// What a playing game's music is told while it plays.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Control {
    /// 0 to 1.
    volume: f32,
    /// Faded out and waiting, to go on from there when resumed.
    paused: bool,
}

/// A game's music while it plays. Dropping it fades the music out for good.
#[derive(Debug)]
pub struct GameMusic {
    control: watch::Sender<Control>,
    stop: CancellationToken,
    now: watch::Receiver<Option<String>>,
}

/// Which song a game's music is on (its file name), to show it and to
/// hear when it changes. `None` before the first song starts.
#[derive(Debug, Clone)]
pub struct NowPlaying(watch::Receiver<Option<String>>);

impl NowPlaying {
    pub fn song(&self) -> Option<String> {
        self.0.borrow().clone()
    }

    /// Wait for the next song. `false` once the music has ended.
    pub async fn changed(&mut self) -> bool {
        self.0.changed().await.is_ok()
    }
}

impl GameMusic {
    /// Glide to `volume` (0 to 1).
    pub fn set_volume(&self, volume: f32) {
        self.control.send_if_modified(|c| {
            let changed = c.volume != volume;
            c.volume = volume;
            changed
        });
    }

    /// Fade out and wait (`true`), or fade back in from where the song was.
    pub fn set_paused(&self, paused: bool) {
        self.control.send_if_modified(|c| {
            let changed = c.paused != paused;
            c.paused = paused;
            changed
        });
    }

    pub fn now_playing(&self) -> NowPlaying {
        NowPlaying(self.now.clone())
    }
}

impl Drop for GameMusic {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Backend {
    /// Play `id`'s music at `volume` (0 to 1), fading in unless `paused`.
    /// `first` (a file name) plays first, else its main song, then the
    /// others at random. Nothing plays when the game has no songs or there
    /// is no ffmpeg that can play sound here.
    pub fn play_game_music(
        &self,
        id: &GameId,
        first: Option<String>,
        volume: f32,
        paused: bool,
    ) -> GameMusic {
        let stop = CancellationToken::new();
        let (control, receiver) = watch::channel(Control { volume, paused });
        let (song, now) = watch::channel(None);
        let (backend, folder, token) = (self.clone(), folder(id), stop.clone());
        self.spawn(async move {
            if let Err(e) = play(backend, folder, first, receiver, song, token).await {
                tracing::warn!("game music: {e:#}");
            }
        });
        GameMusic { control, stop, now }
    }
}

async fn play(
    backend: Backend,
    folder: PathBuf,
    first: Option<String>,
    control: watch::Receiver<Control>,
    song: watch::Sender<Option<String>>,
    stop: CancellationToken,
) -> Result<()> {
    let mut songs = backend
        .spawn_blocking(move || songs::playlist(&folder))
        .await?;
    if let Some(at) = first.and_then(|first| {
        songs
            .iter()
            .position(|p| p.file_name().is_some_and(|n| *n == *first))
    }) {
        let song = songs.remove(at);
        songs.insert(0, song);
    }
    if songs.is_empty() || stop.is_cancelled() {
        return Ok(());
    }
    let Some(ffmpeg) = crate::media::ffmpeg::find().await else {
        tracing::info!("game music needs ffmpeg, and there is none");
        return Ok(());
    };
    player::run(ffmpeg, songs, control, song, stop).await
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;

    use super::*;

    #[test]
    fn each_game_has_its_own_folder_under_data() {
        let data = Path::new("/r/data");
        let id = GameId::new(Runner::Legendary, "Game: The Sequel");
        assert_eq!(
            folder_in(data, &id),
            Path::new("/r/data/music/legendary/Game_ The Sequel")
        );
        // A name can't climb out of the store's folder.
        let escape = GameId::new(Runner::Sideload, "..");
        assert_eq!(
            folder_in(data, &escape),
            Path::new("/r/data/music/sideload/_")
        );
    }
}

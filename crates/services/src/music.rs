//! A game's own music: the songs the user gives it, kept in a folder per
//! game under Irori's data (not its cache, as they are the user's copies),
//! and playing them while Big Picture has the game focused
//! ([`Backend::play_game_music`]).
//!
//! Irori links no audio library. ffmpeg decodes a song to raw samples,
//! Irori scales them for the volume and the fades ([`player`]), and the
//! system plays them: Windows through `waveOut` (`PlaySoundW`, which the
//! navigation sounds use, plays one sound at a time and would cut the
//! music), Linux and macOS through a second ffmpeg writing to the sound
//! output trailers use. Nothing runs while no music plays.

mod player;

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

use crate::Backend;

/// The kinds of file played as music, by extension. ffmpeg decodes more,
/// but these are the ones people keep songs in.
const SONG_EXTENSIONS: &[&str] = &["mp3", "ogg", "opus", "flac", "wav", "m4a", "aac", "wma"];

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

/// The songs in `folder`, by name. A missing folder has none. Touches the
/// disk: call off the UI thread.
pub fn songs_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut songs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| is_song(path) && path.is_file())
        .collect();
    songs.sort_by_key(|path| path.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    songs
}

fn is_song(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SONG_EXTENSIONS.iter().any(|s| e.eq_ignore_ascii_case(s)))
}

/// A game's music while it plays. Dropping it fades the music out.
#[derive(Debug)]
pub struct GameMusic {
    stop: CancellationToken,
}

impl Drop for GameMusic {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Backend {
    /// Play `id`'s music at `volume` (0 to 1), fading in. Its first song
    /// plays, over and over. Nothing plays when the game has no songs or
    /// there is no ffmpeg that can play sound here.
    pub fn play_game_music(&self, id: &GameId, volume: f32) -> GameMusic {
        let stop = CancellationToken::new();
        let (backend, folder, token) = (self.clone(), folder(id), stop.clone());
        self.spawn(async move {
            if let Err(e) = play(backend, folder, volume, token).await {
                tracing::warn!("game music: {e:#}");
            }
        });
        GameMusic { stop }
    }
}

async fn play(
    backend: Backend,
    folder: PathBuf,
    volume: f32,
    stop: CancellationToken,
) -> Result<()> {
    let songs = backend.spawn_blocking(move || songs_in(&folder)).await?;
    let Some(song) = songs.into_iter().next() else {
        return Ok(());
    };
    if stop.is_cancelled() {
        return Ok(());
    }
    let Some(ffmpeg) = crate::media::ffmpeg::find().await else {
        tracing::info!("game music needs ffmpeg, and there is none");
        return Ok(());
    };
    player::run(ffmpeg, song, volume, stop).await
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

    #[test]
    fn only_song_files_count_sorted_by_name() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.OGG", "A.mp3", "cover.jpg", "notes.txt", "c.flac"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        std::fs::create_dir(dir.path().join("d.mp3")).unwrap();
        let names: Vec<String> = songs_in(dir.path())
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["A.mp3", "b.OGG", "c.flac"]);
        assert!(songs_in(&dir.path().join("missing")).is_empty());
    }
}

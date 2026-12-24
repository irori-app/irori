//! Media around a game beyond its store's own page: screenshots and
//! trailers from the Steam app a game of another store is linked to, poster
//! frames and lengths of the user's clips, and trailers played through the
//! computer's own ffmpeg.

pub(crate) mod ffmpeg;
pub mod ffmpeg_download;
pub use irori_media_hls as hls;
pub(crate) mod music_pcm;
pub mod posters;
pub(crate) mod preview;
pub(crate) mod steam;
pub mod trailer;
pub mod win_audio;
pub(crate) mod ytdlp;

use anyhow::{Context as _, Result};
use irori_core::process::CancellationToken;

use crate::Backend;
pub use music_pcm::{AudioControl, MusicEvent, MusicStream};
pub use preview::{LocalMedia, LocalMediaEvent, LocalMediaRequest, LocalMediaStop, MediaProbe};
pub use trailer::{Frame, Trailer, TrailerEvent, TrailerRequest, TrailerStop};
pub use ytdlp::{ResolvedStream, YtDlpError};

/// What this computer's ffmpeg allows, for the game page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FfmpegStatus {
    /// There is an ffmpeg to play trailers with.
    pub found: bool,
    /// It can play their sound.
    pub sound: bool,
    /// Irori can download one here (Windows).
    pub can_download: bool,
}

impl Backend {
    /// Whether trailers can play, looking for ffmpeg again with
    /// `look_again` (the user says they installed it).
    pub async fn ffmpeg_status(&self, look_again: bool) -> FfmpegStatus {
        let found = if look_again {
            ffmpeg::find_again().await
        } else {
            ffmpeg::find().await
        };
        FfmpegStatus {
            found: found.is_some(),
            sound: found.as_ref().is_some_and(|f| f.supports_sound()),
            can_download: ffmpeg_download::offered(),
        }
    }

    /// The ffmpeg download Irori would make here, to ask about first.
    pub async fn ffmpeg_download_offer(&self) -> Result<ffmpeg_download::Offer> {
        ffmpeg_download::offer(ffmpeg_download::SOURCE).await
    }

    /// Download ffmpeg (Windows), after the user agreed to `offer`.
    pub async fn download_ffmpeg(&self, offer: &ffmpeg_download::Offer) -> Result<()> {
        ffmpeg_download::install(
            ffmpeg_download::SOURCE,
            &offer.file,
            &ffmpeg::managed_dir(),
            &CancellationToken::new(),
        )
        .await?;
        ffmpeg::find_again()
            .await
            .map(|_| ())
            .context("The downloaded ffmpeg can't be started")
    }

    /// Start playing a trailer. Fails when the computer has no ffmpeg.
    pub async fn play_trailer(&self, request: TrailerRequest) -> Result<Trailer> {
        let ffmpeg = ffmpeg::find()
            .await
            .context("Trailers need ffmpeg, which isn't installed")?;
        trailer::play(ffmpeg, request)
    }

    /// Start playing a validated local preview video and/or audio file.
    pub async fn play_local_media(&self, request: LocalMediaRequest) -> Result<LocalMedia> {
        let ffmpeg = ffmpeg::find()
            .await
            .context("Previews and music need ffmpeg, which isn't installed")?;
        preview::play(ffmpeg, request).await
    }

    /// Start playing a local audio file through the PCM envelope engine.
    /// Safe to call from the UI thread (spawns onto the backend's Tokio runtime).
    pub fn play_music_pcm(
        &self,
        track: std::path::PathBuf,
        start: std::time::Duration,
        loop_single: bool,
        volume: f32,
        paused: bool,
    ) -> MusicStream {
        music_pcm::play_on(self.rt.handle(), track, start, loop_single, volume, paused)
    }

    /// Inspect a local video, audio file, or audio folder off the UI thread.
    pub async fn probe_local_media(&self, path: std::path::PathBuf) -> MediaProbe {
        preview::probe(path).await
    }

    /// List supported audio files inside `dir`, sorted by name.
    pub async fn list_audio_folder(&self, dir: std::path::PathBuf) -> Vec<std::path::PathBuf> {
        preview::list_audio_folder(dir).await
    }

    /// Return (or extract and cache) a JPEG poster frame for a local video file.
    pub async fn video_poster(&self, path: std::path::PathBuf) -> Result<std::path::PathBuf> {
        posters::poster(&path).await
    }

    /// Resolve direct HTTPS video (and optional DASH audio) stream URLs for a
    /// YouTube video via `yt-dlp`.
    pub async fn resolve_youtube_stream(&self, video_id: &str) -> Result<ResolvedStream> {
        ytdlp::resolve_youtube_stream(video_id).await
    }

    /// Clear any cached resolved YouTube stream URLs for `video_id`.
    pub fn invalidate_youtube_stream(&self, video_id: &str) {
        ytdlp::invalidate_cache(video_id);
    }

    /// Download and verify the official `yt-dlp` binary into Irori's tools folder.
    pub async fn install_ytdlp(&self, cancel: CancellationToken) -> Result<()> {
        ytdlp::install_managed(&cancel).await.map(|_| ())
    }
}

//! Native inline video player for Steam News announcements (`[video]` MP4/WebM
//! streams via `ffmpeg` and `[previewyoutube]` via optional `yt-dlp` + `ffmpeg`,
//! with 1-click browser fallback).

mod render;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, RenderImage, SharedString, Task, Window,
};
use irori_core::process::CancellationToken;
use irori_services::media::{
    FfmpegStatus, Frame, ResolvedStream, Trailer, TrailerEvent, TrailerRequest, TrailerStop,
    YtDlpError,
};

use crate::art::LruImageCache;
use crate::state::{backend, drop_render_image, run, run_infallible};

/// Maximum logical width of a 16:9 inline news video card (34 rem × 19.125 rem).
pub(super) const VIDEO_CARD_MAX_W_REM: f32 = 34.;
pub(super) const VIDEO_CARD_H_REM: f32 = 19.125;
/// Maximum logical width of the centered theater lightbox (scales up to 1080p
/// on 1080p/1440p/4K displays while keeping controls margin).
const THEATER_MAX_W_REM: f32 = 80.;
const THEATER_DECODE_MAX_WIDTH: u32 = 1920;
const THEATER_DECODE_MIN_WIDTH: u32 = 960;
const NEWS_VIDEO_THUMB_PX: u32 = 960;
const DEFAULT_DECODE_WIDTH: u32 = 720;
const DEFAULT_VOLUME: f32 = 0.7;
const UNSEEN_FOR: Duration = Duration::from_secs(1);

/// Media source played inside [`NewsVideoPlayer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewsVideoSource {
    /// Direct HTTPS MP4/WebM stream (from Steam `[video]` tags).
    Direct {
        stream_url: String,
        poster_url: Option<String>,
    },
    /// YouTube video resolved lazily via `yt-dlp` on explicit click.
    YouTube {
        video_id: String,
        watch_url: String,
        thumbnail_url: String,
        fallback_thumbnail_url: String,
    },
}

impl NewsVideoSource {
    fn external_url(&self) -> &str {
        match self {
            Self::Direct { stream_url, .. } => stream_url,
            Self::YouTube { watch_url, .. } => watch_url,
        }
    }

    fn is_youtube(&self) -> bool {
        matches!(self, Self::YouTube { .. })
    }

    fn backdrop_thumb_url(&self) -> Option<&str> {
        match self {
            Self::Direct { poster_url, .. } => poster_url.as_deref(),
            Self::YouTube {
                fallback_thumbnail_url,
                ..
            } => Some(fallback_thumbnail_url.as_str()),
        }
    }
}

/// Coordinates at most one active [`NewsVideoPlayer`] per News view so playing
/// a new video or switching posts immediately stops any previous `ffmpeg` task.
#[derive(Default)]
pub struct NewsVideoHost {
    active: Option<(String, Entity<NewsVideoPlayer>)>,
}

impl NewsVideoHost {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self::default()
    }

    /// The live inline player if `slot_key` is currently active.
    pub fn active_player(&self, slot_key: &str) -> Option<Entity<NewsVideoPlayer>> {
        self.active
            .as_ref()
            .filter(|(k, _)| k == slot_key)
            .map(|(_, player)| player.clone())
    }

    /// Start playing `source` in `slot_key`, stopping any previously active video.
    pub fn play(
        &mut self,
        slot_key: String,
        source: NewsVideoSource,
        image_cache: Option<Entity<LruImageCache>>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some((current, player)) = &self.active
            && current == &slot_key
        {
            player.update(cx, |p, cx| p.toggle(cx));
            return;
        }
        self.stop(window, cx);
        let host_weak = cx.weak_entity();
        let close_key = slot_key.clone();
        let player = cx.new(|cx| {
            NewsVideoPlayer::new(
                source,
                image_cache,
                Rc::new(move |window: &mut Window, cx: &mut App| {
                    let _ = host_weak.update(cx, |host, cx| {
                        if host.active.as_ref().is_some_and(|(k, _)| k == &close_key) {
                            host.stop(Some(window), cx);
                        }
                    });
                }),
                cx,
            )
        });
        self.active = Some((slot_key, player));
        cx.notify();
    }

    /// Stop any active inline video and release its `ffmpeg` process.
    pub fn stop(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some((_, player)) = self.active.take() {
            player.update(cx, |p, cx| p.halt_and_clear(window, cx));
            cx.notify();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PlayerState {
    Resolving,
    Starting,
    Playing,
    Paused,
    MissingYtDlp,
    InstallingYtDlp,
    MissingFfmpeg,
    Failed(SharedString),
}

type CloseFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// Inline 16:9 GPUI video player backed by Irori's `ffmpeg` trailer pipeline.
pub struct NewsVideoPlayer {
    source: NewsVideoSource,
    resolved_stream: Option<ResolvedStream>,
    image_cache: Option<Entity<LruImageCache>>,
    on_close: CloseFn,
    state: PlayerState,
    frame: Option<Arc<RenderImage>>,
    retired: Option<Arc<RenderImage>>,
    position: Duration,
    muted: bool,
    ffmpeg: Option<FfmpegStatus>,
    stop: Option<TrailerStop>,
    install_cancel: Option<CancellationToken>,
    pump: Option<Task<()>>,
    generation: u64,
    frames: u64,
    seen: Rc<Cell<Option<Instant>>>,
    width: Rc<Cell<u32>>,
    window_handle: Option<gpui_kit::AnyWindowHandle>,
    suspended: bool,
    theater: bool,
    theater_focus: FocusHandle,
}

impl NewsVideoPlayer {
    fn new(
        source: NewsVideoSource,
        image_cache: Option<Entity<LruImageCache>>,
        on_close: CloseFn,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this: &mut Self, cx| {
            this.halt_and_clear(None, cx);
        })
        .detach();

        let resolved_stream = match &source {
            NewsVideoSource::Direct { stream_url, .. } => Some(ResolvedStream {
                video_url: stream_url.clone(),
                audio_url: None,
            }),
            NewsVideoSource::YouTube { .. } => None,
        };
        let mut player = Self {
            source,
            resolved_stream,
            image_cache,
            on_close,
            state: PlayerState::Resolving,
            frame: None,
            retired: None,
            position: Duration::ZERO,
            muted: false,
            ffmpeg: None,
            stop: None,
            install_cancel: None,
            pump: None,
            generation: 0,
            frames: 0,
            seen: Rc::new(Cell::new(None)),
            width: Rc::new(Cell::new(DEFAULT_DECODE_WIDTH)),
            window_handle: None,
            suspended: false,
            theater: false,
            theater_focus: cx.focus_handle(),
        };
        player.begin(cx);
        player
    }

    fn playing(&self) -> bool {
        matches!(
            self.state,
            PlayerState::Resolving | PlayerState::Starting | PlayerState::Playing
        )
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.playing() {
            self.pause(cx);
        } else {
            self.suspended = false;
            self.begin(cx);
        }
    }

    fn pause(&mut self, cx: &mut Context<Self>) {
        self.halt();
        self.suspended = false;
        self.state = PlayerState::Paused;
        cx.notify();
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if !self.ffmpeg.is_some_and(|f| f.sound) {
            return;
        }
        self.muted = !self.muted;
        if matches!(self.state, PlayerState::Starting | PlayerState::Playing) {
            self.begin(cx);
        } else {
            cx.notify();
        }
    }

    fn enter_theater(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.theater {
            return;
        }
        self.theater = true;
        window.focus(&self.theater_focus, cx);
        // Upgrade decode resolution from the smaller inline box to the theater
        // lightbox's real physical width (up to 1080p) while resuming in place.
        let prev_width = self.width.get();
        let target_width =
            (f32::from(crate::style::visible_size(window).width) * window.scale_factor() * 0.78)
                .round()
                .clamp(
                    THEATER_DECODE_MIN_WIDTH as f32,
                    THEATER_DECODE_MAX_WIDTH as f32,
                ) as u32;
        self.width.set(target_width);
        if prev_width < target_width
            && matches!(self.state, PlayerState::Starting | PlayerState::Playing)
        {
            self.begin(cx);
        } else {
            cx.notify();
        }
    }

    fn exit_theater(&mut self, cx: &mut Context<Self>) {
        if !self.theater {
            return;
        }
        self.theater = false;
        cx.notify();
    }

    fn toggle_theater(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.theater {
            self.exit_theater(cx);
        } else {
            self.enter_theater(window, cx);
        }
    }

    fn halt(&mut self) {
        self.generation += 1;
        if let Some(cancel) = self.install_cancel.take() {
            cancel.cancel();
        }
        self.stop = None;
        self.pump = None;
    }

    fn install_ytdlp(&mut self, cx: &mut Context<Self>) {
        self.halt();
        let generation = self.generation;
        self.state = PlayerState::InstallingYtDlp;
        let cancel = CancellationToken::new();
        self.install_cancel = Some(cancel.clone());
        let b = backend(cx);
        let task = run(cx, async move { b.install_ytdlp(cancel).await });
        self.pump = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.install_cancel = None;
                match result {
                    Ok(()) => {
                        this.resolved_stream = None;
                        this.begin(cx);
                    }
                    Err(e) => {
                        this.fail(generation, PlayerState::Failed(format!("{e:#}").into()), cx);
                    }
                }
            });
        }));
        cx.notify();
    }

    fn halt_and_clear(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        self.halt();
        let handle = self.window_handle;
        for image in self.frame.take().into_iter().chain(self.retired.take()) {
            if let Some(win) = window.as_deref_mut() {
                cx.drop_image(image, Some(win));
            } else {
                drop_render_image(image, handle, cx);
            }
        }
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        self.halt();
        let generation = self.generation;
        self.frames = 0;
        self.state = if self.resolved_stream.is_some() {
            PlayerState::Starting
        } else {
            PlayerState::Resolving
        };
        let b = backend(cx);
        let source = self.source.clone();
        let cached_stream = self.resolved_stream.clone();
        let width = self.width.get();
        let start = self.position;
        let muted = self.muted;
        let known_ffmpeg = self.ffmpeg;

        let setup_task = run_infallible(cx, async move {
            let ff = match known_ffmpeg {
                Some(status) if status.found => status,
                _ => b.ffmpeg_status(false).await,
            };
            if !ff.found {
                return (ff, Err(SetupError::MissingFfmpeg));
            }
            let stream = match cached_stream {
                Some(s) => s,
                None => match source {
                    NewsVideoSource::Direct { stream_url, .. } => ResolvedStream {
                        video_url: stream_url,
                        audio_url: None,
                    },
                    NewsVideoSource::YouTube { video_id, .. } => {
                        match b.resolve_youtube_stream(&video_id).await {
                            Ok(s) => s,
                            Err(e) => {
                                if e.downcast_ref::<YtDlpError>() == Some(&YtDlpError::NotInstalled)
                                {
                                    return (ff, Err(SetupError::MissingYtDlp));
                                }
                                return (ff, Err(SetupError::Failed(format!("{e:#}"))));
                            }
                        }
                    }
                },
            };
            let request = TrailerRequest {
                url: stream.video_url.clone(),
                audio_url: stream.audio_url.clone(),
                width,
                start,
                volume: (ff.sound && !muted).then_some(DEFAULT_VOLUME),
                ..Default::default()
            };
            match b.play_trailer(request).await {
                Ok(trailer) => (ff, Ok((stream, trailer))),
                Err(e) => (ff, Err(SetupError::Failed(format!("{e:#}")))),
            }
        });

        let setup_task = setup_task.abort_on_drop();
        self.pump = Some(cx.spawn(async move |this, cx| {
            let Some((ff, outcome)) = setup_task.await else {
                return;
            };
            let (stream, Trailer { mut events, stop }) = match outcome {
                Ok(ready) => ready,
                Err(err) => {
                    let next = match err {
                        SetupError::MissingFfmpeg => PlayerState::MissingFfmpeg,
                        SetupError::MissingYtDlp => PlayerState::MissingYtDlp,
                        SetupError::Failed(msg) => PlayerState::Failed(msg.into()),
                    };
                    let _ = this.update(cx, |this, cx| {
                        this.ffmpeg = Some(ff);
                        this.fail(generation, next, cx);
                    });
                    return;
                }
            };

            let current = this
                .update(cx, move |this, cx| {
                    if this.generation != generation {
                        return false;
                    }
                    this.ffmpeg = Some(ff);
                    this.resolved_stream = Some(stream);
                    this.state = PlayerState::Starting;
                    this.stop = Some(stop);
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !current {
                return;
            }

            while let Some(event) = events.recv().await {
                let more = this
                    .update(cx, |this, cx| this.on_event(generation, event, cx))
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn fail(&mut self, generation: u64, state: PlayerState, cx: &mut Context<Self>) {
        if generation != self.generation {
            return;
        }
        self.halt();
        self.state = state;
        cx.notify();
    }

    fn on_event(&mut self, generation: u64, event: TrailerEvent, cx: &mut Context<Self>) -> bool {
        if generation != self.generation {
            return false;
        }
        match event {
            TrailerEvent::Failed(error) => {
                self.fail(generation, PlayerState::Failed(error.into()), cx);
                false
            }
            TrailerEvent::Frame(frame) => {
                self.show(frame, cx);
                self.frames += 1;
                if self.frames == 1 {
                    self.seen.set(Some(Instant::now()));
                }
                if self
                    .seen
                    .get()
                    .is_none_or(|t| Instant::now().saturating_duration_since(t) > UNSEEN_FOR)
                {
                    self.halt();
                    self.state = PlayerState::Paused;
                    self.suspended = true;
                    cx.notify();
                    return false;
                }
                true
            }
        }
    }

    fn show(&mut self, frame: Frame, cx: &mut Context<Self>) {
        self.position = frame.position;
        self.state = PlayerState::Playing;
        let Some(buffer) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra) else {
            return;
        };
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
        let win = self.window_handle;
        if let Some(old) = self.retired.take() {
            drop_render_image(old, win, cx);
        }
        self.retired = self.frame.replace(image);
        cx.notify();
    }
}

enum SetupError {
    MissingFfmpeg,
    MissingYtDlp,
    Failed(String),
}

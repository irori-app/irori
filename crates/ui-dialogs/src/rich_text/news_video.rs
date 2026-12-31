//! Native inline video player for Steam News announcements (`[video]` MP4/WebM
//! streams via `ffmpeg` and `[previewyoutube]` via optional `yt-dlp` + `ffmpeg`,
//! with 1-click browser fallback).

mod controls;
mod render;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, RenderImage, SharedString,
    Task, Window,
};
use irori_core::CancellationToken;
use irori_services::media::{
    FfmpegStatus, Frame, ResolvedStream, Trailer, TrailerEvent, TrailerRequest, TrailerStop,
    YtDlpError,
};

use irori_ui::art::LruImageCache;
use irori_ui::state::{backend, drop_render_image, run, run_infallible};

/// Maximum logical width of a 16:9 inline news video card (34 rem × 19.125 rem).
pub(super) const VIDEO_CARD_MAX_W_REM: f32 = 34.;
pub(super) const VIDEO_CARD_H_REM: f32 = 19.125;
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
    prepared: Cell<bool>,
    active: Option<(String, Entity<NewsVideoPlayer>)>,
}

impl NewsVideoHost {
    pub(super) fn prepare(&self, cx: &App) {
        if !self.prepared.replace(true) {
            let b = backend(cx);
            b.clone().spawn(async move {
                let _ = b.metadata.ffmpeg_status(false).await;
            });
        }
    }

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
        let mut window = window;
        self.stop(window.as_deref_mut(), cx);
        let host_weak = cx.weak_entity();
        let close_key = slot_key.clone();
        let player = cx.new(|cx| {
            let mut player = NewsVideoPlayer::new(
                source,
                image_cache,
                Rc::new(move |window: &mut Window, cx: &mut App| {
                    if let Err(error) = host_weak.update(cx, |host, cx| {
                        if host.active.as_ref().is_some_and(|(k, _)| k == &close_key) {
                            host.stop(Some(window), cx);
                        }
                    }) {
                        tracing::debug!("News view closed: {error}");
                    }
                }),
                cx,
            );
            player.begin(cx);
            player
        });
        if let Some(w) = window {
            player.read(cx).theater_focus.clone().focus(w, cx);
        }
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
    Ended,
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
    window_handle: Option<AnyWindowHandle>,
    suspended: bool,
    theater: bool,
    fullscreen_owned: bool,
    volume: f32,
    speed: f32,
    quality: u32,
    pending_seek: Option<f32>,
    dragging: Option<bool>,
    show_until: Instant,
    started: Instant,

    paused_seek: bool,
    elapsed_resolve: Duration,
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
                duration: None,
                height: None,
                available_heights: Vec::new(),
            }),
            NewsVideoSource::YouTube { .. } => None,
        };
        Self {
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
            fullscreen_owned: false,
            volume: DEFAULT_VOLUME,
            speed: 1.,
            quality: 0,
            pending_seek: None,
            dragging: None,
            show_until: Instant::now() + Duration::from_secs(3),
            started: Instant::now(),
            paused_seek: false,
            elapsed_resolve: Duration::ZERO,
            theater_focus: cx.focus_handle(),
        }
    }

    fn playing(&self) -> bool {
        matches!(
            self.state,
            PlayerState::Resolving | PlayerState::Starting | PlayerState::Playing
        )
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.wake(cx);
        if self.state == PlayerState::Playing
            && let Some(stop) = &self.stop
        {
            stop.pause(true);
            self.state = PlayerState::Paused;
        } else if self.state == PlayerState::Paused
            && let Some(stop) = &self.stop
        {
            self.seen.set(Some(Instant::now()));
            stop.pause(false);
            self.state = PlayerState::Playing;
        } else if self.playing() {
            self.halt();
            self.state = PlayerState::Paused;
        } else {
            if self.state == PlayerState::Ended {
                self.position = Duration::ZERO;
            }
            self.suspended = false;
            self.begin(cx);
        }
        cx.notify();
    }
    fn wake(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if now > self.show_until {
            cx.notify();
        }
        self.show_until = now + Duration::from_secs(3);
    }
    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if self.volume == 0. {
            self.volume = DEFAULT_VOLUME;
        }
        self.muted = !self.muted;
        self.send_volume(cx);
    }
    fn send_volume(&self, cx: &mut Context<Self>) {
        if let Some(stop) = &self.stop {
            stop.volume(if self.muted { 0. } else { self.volume });
        }
        cx.notify();
    }
    fn seek(&mut self, position: Duration, cx: &mut Context<Self>) {
        self.position = self.duration().map_or(position, |end| {
            position.min(end.saturating_sub(Duration::from_millis(200)))
        });
        self.paused_seek = self.state == PlayerState::Paused;
        self.begin(cx);
    }
    fn skip(&mut self, seconds: i32, cx: &mut Context<Self>) {
        let d = Duration::from_secs(seconds.unsigned_abs().into());
        let dest = if seconds < 0 {
            self.position.saturating_sub(d)
        } else {
            self.position.saturating_add(d)
        };
        self.seek(dest, cx);
    }
    fn duration(&self) -> Option<Duration> {
        self.resolved_stream.as_ref().and_then(|s| s.duration)
    }
    fn exit_theater(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.fullscreen_owned) && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.theater = false;
        self.wake(cx);
        cx.notify();
    }
    fn toggle_theater(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.theater {
            self.exit_theater(window, cx);
            return;
        }
        self.theater = true;
        self.fullscreen_owned = !window.is_fullscreen();
        if self.fullscreen_owned {
            window.toggle_fullscreen();
        }
        window.focus(&self.theater_focus, cx);
        let prev_width = self.width.get();
        let target_width = (f32::from(irori_ui::style::visible_size(window).width)
            * window.scale_factor())
        .round()
        .clamp(1280.0, 1920.0) as u32;
        self.width.set(target_width);
        if self.quality == 0
            && prev_width < target_width
            && matches!(self.state, PlayerState::Starting | PlayerState::Playing)
        {
            self.begin(cx);
        }
        self.wake(cx);
        cx.notify();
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
        let task = run(cx, async move { b.metadata.install_ytdlp(cancel).await });
        self.pump = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(error) = this.update(cx, |this, cx| {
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
            }) {
                tracing::debug!("News view closed: {error}");
            }
        }));
        cx.notify();
    }

    fn halt_and_clear(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        self.halt();
        if self.fullscreen_owned
            && let Some(w) = window.as_deref_mut()
            && w.is_fullscreen()
        {
            w.toggle_fullscreen();
        }
        self.fullscreen_owned = false;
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
        self.started = Instant::now();
        self.wake(cx);
        self.state = if self.resolved_stream.is_some() {
            PlayerState::Starting
        } else {
            PlayerState::Resolving
        };
        let b = backend(cx);
        let source = self.source.clone();
        let cached_stream = self.resolved_stream.clone();
        let quality = self.quality;
        let speed = self.speed;
        let volume = if self.muted { 0. } else { self.volume };
        let is_theater = self.theater;
        let preferred_width = self.width.get().clamp(720, 1920);
        let started = self.started;
        let start = self.position;

        let known_ffmpeg = self.ffmpeg;

        let setup_task = run_infallible(cx, async move {
            let check = async {
                match known_ffmpeg {
                    Some(status) if status.found => status,
                    _ => b.metadata.ffmpeg_status(false).await,
                }
            };
            let resolve = async {
                Ok(match cached_stream {
                    Some(s) => s,
                    None => match source {
                        NewsVideoSource::Direct { stream_url, .. } => ResolvedStream {
                            video_url: stream_url,
                            audio_url: None,
                            duration: None,
                            height: None,
                            available_heights: Vec::new(),
                        },
                        NewsVideoSource::YouTube { video_id, .. } => {
                            match irori_services::media::hls::ytdlp::resolve_quality(
                                &video_id, quality,
                            )
                            .await
                            {
                                Ok(s) => s,
                                Err(e) => {
                                    if e.downcast_ref::<YtDlpError>()
                                        == Some(&YtDlpError::NotInstalled)
                                    {
                                        return Err(SetupError::MissingYtDlp);
                                    }
                                    return Err(SetupError::Failed(format!("{e:#}")));
                                }
                            }
                        }
                    },
                })
            };
            let (ff, stream) = futures::join!(check, resolve);
            if !ff.found {
                return (ff, Err(SetupError::MissingFfmpeg));
            }
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) => return (ff, Err(error)),
            };
            let width = match quality {
                1080 => 1920,
                720 => 1280,
                _ if is_theater => preferred_width.max(1280),
                _ => preferred_width.min(1280),
            };
            let resolution = started.elapsed();
            let request = TrailerRequest {
                url: stream.video_url.clone(),
                audio_url: stream.audio_url.clone(),
                width,
                start,
                volume: ff.sound.then_some(volume),
                speed: Some(speed),
                ..Default::default()
            };
            match b.metadata.play_trailer(request).await {
                Ok(trailer) => (ff, Ok((stream, trailer, resolution))),
                Err(e) => (ff, Err(SetupError::Failed(format!("{e:#}")))),
            }
        });

        let setup_task = setup_task.abort_on_drop();
        self.pump = Some(cx.spawn(async move |this, cx| {
            let Some((ff, outcome)) = setup_task.await else {
                return;
            };
            let (stream, Trailer { mut events, stop }, resolution) = match outcome {
                Ok(ready) => ready,
                Err(err) => {
                    let next = match err {
                        SetupError::MissingFfmpeg => PlayerState::MissingFfmpeg,
                        SetupError::MissingYtDlp => PlayerState::MissingYtDlp,
                        SetupError::Failed(msg) => PlayerState::Failed(msg.into()),
                    };
                    if let Err(error) = this.update(cx, |this, cx| {
                        this.ffmpeg = Some(ff);
                        this.fail(generation, next, cx);
                    }) {
                        tracing::debug!("News view closed: {error}");
                    }
                    return;
                }
            };

            let current = this
                .update(cx, move |this, cx| {
                    if this.generation != generation {
                        return false;
                    }
                    this.elapsed_resolve = resolution;
                    this.ffmpeg = Some(ff);
                    this.resolved_stream = Some(stream);
                    this.state = PlayerState::Starting;
                    stop.volume(if this.muted { 0. } else { this.volume });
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
                    return;
                }
            }
            if let Err(error) = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.state = PlayerState::Ended;
                    this.stop = None;
                    this.position = this.duration().unwrap_or(this.position);
                    cx.notify();
                }
            }) {
                tracing::debug!("News view closed: {error}");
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
                if self.state == PlayerState::Paused {
                    return true;
                }
                self.show(frame, cx);
                self.frames += 1;
                if self.frames == 1 {
                    tracing::debug!(
                        resolve_ms = self.elapsed_resolve.as_millis(),
                        first_frame_ms = self.started.elapsed().as_millis(),
                        "News video startup"
                    );
                    self.wake(cx);
                    if std::mem::take(&mut self.paused_seek) {
                        self.toggle(cx);
                    }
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

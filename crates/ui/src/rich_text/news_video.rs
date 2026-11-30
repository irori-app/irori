//! Native inline video player for Steam News announcements (`[video]` MP4/WebM
//! streams via `ffmpeg` and `[previewyoutube]` via optional `yt-dlp` + `ffmpeg`,
//! with 1-click browser fallback).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnchoredPositionMode, AnyElement, App, AppContext as _, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ObjectFit, ParentElement as _, Render,
    RenderImage, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Task, Window, anchored, canvas, deferred, div, img, rems,
};
use irori_core::process::CancellationToken;
use irori_services::media::{
    FfmpegStatus, Frame, ResolvedStream, Trailer, TrailerEvent, TrailerRequest, TrailerStop,
    YtDlpError,
};

use crate::art::LruImageCache;
use crate::components::{ArtImage, art_image};
use crate::i18n::t;
use crate::state::{backend, run, run_infallible};

/// Maximum logical width of a 16:9 inline news video card (34 rem × 19.125 rem).
pub(super) const VIDEO_CARD_MAX_W_REM: f32 = 34.;
pub(super) const VIDEO_CARD_H_REM: f32 = 19.125;
const NEWS_VIDEO_THUMB_PX: u32 = 1280;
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
        cx: &mut Context<Self>,
    ) {
        if let Some((current, player)) = &self.active
            && current == &slot_key
        {
            player.update(cx, |p, cx| p.toggle(cx));
            return;
        }
        self.stop(cx);
        let host_weak = cx.weak_entity();
        let close_key = slot_key.clone();
        let player = cx.new(|cx| {
            NewsVideoPlayer::new(
                source,
                image_cache,
                Rc::new(move |cx: &mut App| {
                    let _ = host_weak.update(cx, |host, cx| {
                        if host.active.as_ref().is_some_and(|(k, _)| k == &close_key) {
                            host.stop(cx);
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
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some((_, player)) = self.active.take() {
            player.update(cx, |p, cx| p.halt_and_clear(cx));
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

type CloseFn = Rc<dyn Fn(&mut App)>;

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
    suspended: bool,
    fullscreen: bool,
    entered_os_fullscreen: bool,
    fullscreen_focus: FocusHandle,
}

impl NewsVideoPlayer {
    fn new(
        source: NewsVideoSource,
        image_cache: Option<Entity<LruImageCache>>,
        on_close: CloseFn,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this: &mut Self, cx| {
            this.halt_and_clear(cx);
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
            suspended: false,
            fullscreen: false,
            entered_os_fullscreen: false,
            fullscreen_focus: cx.focus_handle(),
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

    fn enter_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fullscreen {
            return;
        }
        self.fullscreen = true;
        if !window.is_fullscreen() {
            window.toggle_fullscreen();
            self.entered_os_fullscreen = true;
        }
        window.focus(&self.fullscreen_focus, cx);
        cx.notify();
    }

    fn exit_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.fullscreen {
            return;
        }
        self.fullscreen = false;
        if self.entered_os_fullscreen {
            self.entered_os_fullscreen = false;
            if window.is_fullscreen() {
                window.toggle_fullscreen();
            }
        }
        cx.notify();
    }

    fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fullscreen {
            self.exit_fullscreen(window, cx);
        } else {
            self.enter_fullscreen(window, cx);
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

    fn halt_and_clear(&mut self, cx: &mut App) {
        self.halt();
        for image in self.frame.take().into_iter().chain(self.retired.take()) {
            cx.drop_image(image, None);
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
            };
            match b.play_trailer(request).await {
                Ok(trailer) => (ff, Ok((stream, trailer))),
                Err(e) => (ff, Err(SetupError::Failed(format!("{e:#}")))),
            }
        });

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
        if let Some(old) = self.retired.take() {
            cx.drop_image(old, None);
        }
        self.retired = self.frame.replace(image);
        cx.notify();
    }

    fn render_still(&self, cx: &mut App) -> Option<AnyElement> {
        let img_el = match &self.source {
            NewsVideoSource::Direct { poster_url, .. } => poster_url.as_deref().and_then(|u| {
                match art_image(u, NEWS_VIDEO_THUMB_PX, false, cx) {
                    ArtImage::Ready(i) => Some(i),
                    _ => None,
                }
            }),
            NewsVideoSource::YouTube {
                thumbnail_url,
                fallback_thumbnail_url,
                ..
            } => match art_image(thumbnail_url, NEWS_VIDEO_THUMB_PX, false, cx) {
                ArtImage::Ready(i) => Some(i),
                ArtImage::Missing => {
                    match art_image(fallback_thumbnail_url, NEWS_VIDEO_THUMB_PX, false, cx) {
                        ArtImage::Ready(i) => Some(i),
                        _ => None,
                    }
                }
                ArtImage::Loading => None,
            },
        };
        img_el.map(|i| {
            let mut styled = i.size_full().object_fit(ObjectFit::Cover);
            if let Some(cache) = &self.image_cache {
                styled = styled.image_cache(cache);
            }
            styled.into_any_element()
        })
    }
}

enum SetupError {
    MissingFfmpeg,
    MissingYtDlp,
    Failed(String),
}

impl Render for NewsVideoPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.suspended {
            self.suspended = false;
            self.begin(cx);
        }

        let theme = cx.theme();
        let bg = theme.muted;
        let fs_bg = theme.background;
        let border = theme.border;
        let overlay_bg = fs_bg.opacity(0.85);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let radius = theme.radius;

        let seen = self.seen.clone();
        let width_cell = self.width.clone();
        let scale = window.scale_factor();

        let picture: AnyElement = if let Some(frame) = &self.frame {
            img(frame.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else if let Some(still) = self.render_still(cx) {
            still
        } else {
            div().size_full().bg(bg).into_any_element()
        };

        let status_overlay: Option<AnyElement> = match &self.state {
            PlayerState::Resolving | PlayerState::Starting | PlayerState::InstallingYtDlp => {
                let label = if self.state == PlayerState::InstallingYtDlp {
                    t("ui.news.installing_ytdlp")
                } else {
                    t("ui.news.video_loading")
                };
                Some(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(overlay_bg)
                        .border_1()
                        .border_color(border)
                        .child(Spinner::new().small())
                        .child(div().text_xs().text_color(fg).child(label))
                        .into_any_element(),
                )
            }
            PlayerState::Paused => Some(
                div()
                    .p_3()
                    .rounded_full()
                    .bg(overlay_bg)
                    .border_1()
                    .border_color(border)
                    .child(Icon::new(IconName::Play).large().text_color(fg))
                    .into_any_element(),
            ),
            PlayerState::MissingYtDlp => {
                let open_url = crate::web_url(self.source.external_url());
                Some(
                    v_flex()
                        .max_w(rems(28.))
                        .items_center()
                        .gap_2p5()
                        .p_4()
                        .rounded_md()
                        .bg(overlay_bg)
                        .border_1()
                        .border_color(border)
                        .child(
                            div()
                                .text_xs()
                                .text_color(fg)
                                .child(t("ui.news.ytdlp_missing")),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .child(
                                    Button::new("news-video-install-ytdlp")
                                        .small()
                                        .primary()
                                        .icon(IconName::Download)
                                        .label(t("ui.news.install_ytdlp"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.install_ytdlp(cx);
                                        })),
                                )
                                .when_some(open_url, |r, url| {
                                    r.child(
                                        Button::new("news-video-fallback-open")
                                            .small()
                                            .outline()
                                            .icon(IconName::ExternalLink)
                                            .label(t("ui.news.watch_youtube"))
                                            .on_click(move |_, _, cx| cx.open_url(&url)),
                                    )
                                }),
                        )
                        .into_any_element(),
                )
            }
            PlayerState::MissingFfmpeg | PlayerState::Failed(_) => {
                let message = match &self.state {
                    PlayerState::MissingFfmpeg => t("ui.news.ffmpeg_missing"),
                    PlayerState::Failed(err) => err.clone(),
                    _ => SharedString::default(),
                };
                let open_url = crate::web_url(self.source.external_url());
                let open_label = if self.source.is_youtube() {
                    t("ui.news.watch_youtube")
                } else {
                    t("ui.news.open_video")
                };
                Some(
                    v_flex()
                        .max_w(rems(28.))
                        .items_center()
                        .gap_2p5()
                        .p_4()
                        .rounded_md()
                        .bg(overlay_bg)
                        .border_1()
                        .border_color(border)
                        .child(div().text_xs().text_color(fg).child(message))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .when_some(open_url, |r, url| {
                                    r.child(
                                        Button::new("news-video-fallback-open")
                                            .small()
                                            .primary()
                                            .icon(IconName::ExternalLink)
                                            .label(open_label)
                                            .on_click(move |_, _, cx| cx.open_url(&url)),
                                    )
                                })
                                .child(
                                    Button::new("news-video-retry")
                                        .small()
                                        .outline()
                                        .label(t("ui.trailer.try_again"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.resolved_stream = None;
                                            this.begin(cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                )
            }
            PlayerState::Playing => None,
        };

        let is_playing = self.playing();
        let has_sound = self.ffmpeg.is_some_and(|f| f.sound);
        let muted_now = self.muted || !has_sound;
        let open_url = crate::web_url(self.source.external_url());
        let open_label = if self.source.is_youtube() {
            t("ui.news.watch_youtube")
        } else {
            t("ui.news.open_video")
        };
        let is_fullscreen = self.fullscreen;
        let on_close = self.on_close.clone();

        let stage = div()
            .id(if is_fullscreen {
                "news-video-stage-fullscreen"
            } else {
                "news-video-stage"
            })
            .relative()
            .w_full()
            .when(is_fullscreen, |d| d.flex_1().min_h_0())
            .when(!is_fullscreen, |d| {
                d.h(rems(VIDEO_CARD_H_REM))
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
            })
            .overflow_hidden()
            .bg(bg)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                if matches!(
                    this.state,
                    PlayerState::Playing | PlayerState::Paused | PlayerState::Starting
                ) {
                    this.toggle(cx);
                }
            }))
            .child(picture)
            .child(
                canvas(
                    move |bounds, _, _| {
                        seen.set(Some(Instant::now()));
                        let w = (f32::from(bounds.size.width) * scale).round() as u32;
                        if w > 0 {
                            width_cell.set(w);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .when_some(status_overlay, |stage, overlay| {
                stage.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(overlay),
                )
            });

        let controls = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new(if is_fullscreen {
                            "news-video-fs-toggle"
                        } else {
                            "news-video-toggle"
                        })
                        .xsmall()
                        .outline()
                        .icon(if is_playing {
                            IconName::Pause
                        } else {
                            IconName::Play
                        })
                        .label(if is_playing {
                            t("ui.trailer.pause")
                        } else {
                            t("ui.trailer.play")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.toggle(cx))),
                    )
                    .when(has_sound, |r| {
                        r.child(
                            Button::new(if is_fullscreen {
                                "news-video-fs-mute"
                            } else {
                                "news-video-mute"
                            })
                            .xsmall()
                            .ghost()
                            .icon(if muted_now {
                                IconName::VolumeOff
                            } else {
                                IconName::Volume2
                            })
                            .tooltip(if muted_now {
                                t("ui.trailer.unmute")
                            } else {
                                t("ui.trailer.mute")
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_mute(cx))),
                        )
                    })
                    .child(
                        Button::new(if is_fullscreen {
                            "news-video-fs-exit"
                        } else {
                            "news-video-fs-enter"
                        })
                        .xsmall()
                        .ghost()
                        .icon(if is_fullscreen {
                            IconName::Minimize
                        } else {
                            IconName::Maximize2
                        })
                        .tooltip(if is_fullscreen {
                            t("ui.news.video_exit_fullscreen")
                        } else {
                            t("ui.news.video_fullscreen")
                        })
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_fullscreen(window, cx)),
                        ),
                    )
                    .child(
                        Button::new(if is_fullscreen {
                            "news-video-fs-close"
                        } else {
                            "news-video-close"
                        })
                        .xsmall()
                        .ghost()
                        .icon(IconName::X)
                        .tooltip(t("ui.news.video_close"))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.exit_fullscreen(window, cx);
                                on_close(cx);
                            },
                        )),
                    ),
            )
            .when_some(open_url, |r, url| {
                r.child(
                    Button::new(if is_fullscreen {
                        "news-video-fs-open-ext"
                    } else {
                        "news-video-open-ext"
                    })
                    .xsmall()
                    .ghost()
                    .icon(IconName::ExternalLink)
                    .label(open_label)
                    .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            });

        if is_fullscreen {
            let frame = crate::style::visible_bounds(window);
            let overlay = deferred(
                anchored()
                    .position_mode(AnchoredPositionMode::Window)
                    .position(frame.origin)
                    .child(
                        v_flex()
                            .id("news-video-fullscreen-overlay")
                            .w(frame.size.width)
                            .h(frame.size.height)
                            .bg(fs_bg)
                            .occlude()
                            .track_focus(&self.fullscreen_focus)
                            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                                match ev.keystroke.key.as_str() {
                                    "escape" | "f" => {
                                        this.exit_fullscreen(window, cx);
                                        cx.stop_propagation();
                                    }
                                    "space" => {
                                        this.toggle(cx);
                                        cx.stop_propagation();
                                    }
                                    "m" => {
                                        this.toggle_mute(cx);
                                        cx.stop_propagation();
                                    }
                                    _ => {}
                                }
                            }))
                            .child(stage)
                            .child(
                                div()
                                    .w_full()
                                    .px_4()
                                    .py_2p5()
                                    .border_t_1()
                                    .border_color(border)
                                    .bg(fs_bg)
                                    .child(controls),
                            ),
                    ),
            )
            .with_priority(1);

            return v_flex()
                .w_full()
                .max_w(rems(VIDEO_CARD_MAX_W_REM))
                .h(rems(VIDEO_CARD_H_REM))
                .rounded(radius)
                .bg(bg)
                .child(overlay);
        }

        v_flex()
            .w_full()
            .max_w(rems(VIDEO_CARD_MAX_W_REM))
            .gap_1p5()
            .child(stage)
            .child(controls)
            .when(!has_sound && self.ffmpeg.is_some_and(|f| f.found), |v| {
                v.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("ui.trailer.no_sound")),
                )
            })
    }
}

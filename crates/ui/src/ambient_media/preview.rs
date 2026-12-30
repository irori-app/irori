//! Big Picture hover/focus video preview and local-file trailer helper.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Context, RenderImage, SharedString, Task};
use irori_core::GameId;
use irori_services::media::win_audio::GainControl;
use irori_services::media::{
    Frame, LocalMedia, LocalMediaEvent, LocalMediaRequest, LocalMediaStop, Trailer, TrailerEvent,
    TrailerRequest, TrailerStop,
};

use crate::state::{backend, drop_render_image, run, run_infallible};
use crate::style::reduce_motion;

use super::{
    AmbientMediaController, AuditionHandle, FADE_IN_MS, FFMPEG_PREWARM_LEAD_MS, IDLE_PREVIEW_STOP,
    REMOTE_WARM_SETTLE_MS, STORE_TRAILER_SKIP, Surface,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewTarget {
    pub id: GameId,
    pub label: SharedString,
    pub video_path: Option<PathBuf>,
    pub audio_path: Option<PathBuf>,
    /// Direct HTTPS store trailer URL (never YouTube), used only when opt-in is on.
    pub remote_url: Option<String>,
    /// Target decode width in physical pixels (clamped up to 1920).
    pub width: u32,
}

pub(super) enum PreviewStop {
    Local { _s: LocalMediaStop },
    Remote { _s: TrailerStop },
}

pub(super) struct ActivePreview {
    pub(super) id: GameId,
    pub(super) target: PreviewTarget,
    pub(super) is_remote: bool,
    pub(super) frame: Option<Arc<RenderImage>>,
    pub(super) retired: Option<Arc<RenderImage>>,
    pub(super) has_audio: bool,
    pub(super) reveal_at: Option<Instant>,
    pub(super) _stop: Option<PreviewStop>,
    pub(super) gain: Option<GainControl>,
    pub(super) _pump: Option<Task<()>>,
    pub(super) generation: u64,
    pub(super) frames_shown: u64,
}

/// Start a local video file and bridge its events to [`TrailerEvent`],
/// returning the stop handle and event receiver.
pub async fn play_local_trailer(
    b: irori_services::Backend,
    path: String,
    width: u32,
    start: Duration,
    volume: Option<f32>,
) -> anyhow::Result<(
    LocalMediaStop,
    tokio::sync::mpsc::Receiver<Option<TrailerEvent>>,
)> {
    let req = LocalMediaRequest {
        video_path: Some(PathBuf::from(path)),
        audio_path: None,
        width,
        start,
        volume,
        loop_single: true,
        fade_in_ms: 0,
        prewarm_silence_ms: 0,
    };
    let LocalMedia {
        mut events, stop, ..
    } = b.metadata.play_local_media(req).await?;
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    irori_core::task::spawn(async move {
        while let Some(ev) = events.recv().await {
            let mapped = match ev {
                LocalMediaEvent::Frame(f) => Some(TrailerEvent::Frame(f)),
                LocalMediaEvent::Failed(e) => Some(TrailerEvent::Failed(e)),
                LocalMediaEvent::Ended => None,
                LocalMediaEvent::AudioStarted => continue,
            };
            let ended = mapped.is_none();
            if tx.send(mapped).await.is_err() || ended {
                break;
            }
        }
    });
    Ok((stop, rx))
}

impl AmbientMediaController {
    /// Record the Big Screen window handle so retired 1080p preview frames are
    /// released immediately from that window's GPU atlas.
    pub fn set_preview_window(&mut self, handle: gpui_kit::AnyWindowHandle) {
        self.preview_window = Some(handle);
    }

    pub fn arm_game_preview(&mut self, target: PreviewTarget, cx: &mut Context<Self>) {
        if self.active_surface != Some(Surface::BigPicture) {
            return;
        }
        let now = Instant::now();
        let focused_at = match &self.focused_game_since {
            Some((id, at)) if *id == target.id => *at,
            _ => {
                self.focused_game_since = Some((target.id.clone(), now));
                now
            }
        };
        if self.preview_target.as_ref() == Some(&target) {
            return;
        }
        let prefs = Self::prefs(cx);
        let want_video = prefs.game_previews
            && !reduce_motion(cx)
            && (target.video_path.is_some()
                || (prefs.store_trailer_fallback && target.remote_url.is_some()));
        let want_audio = prefs.theme_music && prefs.preview_sound && target.audio_path.is_some();
        let had_theme = self.preview_theme_audio.is_some() || self.theme_handoff_hold;
        let keep_hold = had_theme && want_audio && self.surface_allows_music(&prefs);
        self.disarm_game_preview_inner(false, keep_hold, cx);
        if !want_video && !want_audio {
            return;
        }
        self.preview_target = Some(target.clone());
        let delay = prefs.preview_delay();
        let reveal_at = focused_at + delay;
        let is_remote = target.video_path.is_none() && target.remote_url.is_some();
        if is_remote {
            let settle = Duration::from_millis(REMOTE_WARM_SETTLE_MS).min(delay);
            let settle_at = focused_at + settle;
            let warm_url = target.remote_url.clone();
            let warm_width = target.width;
            let use_bgm_theme = self.surface_allows_music(&prefs)
                && prefs.theme_music
                && prefs.preview_sound
                && target.audio_path.is_some();
            let warm_audio = !use_bgm_theme && prefs.preview_sound && !self.audio_suppressed();
            self.preview_dwell = Some(cx.spawn(async move |this, cx| {
                let to_settle = settle_at.saturating_duration_since(Instant::now());
                if !to_settle.is_zero() {
                    cx.background_executor().timer(to_settle).await;
                }
                let lead_window = Duration::from_millis(FFMPEG_PREWARM_LEAD_MS).min(delay);
                let spawn_at = reveal_at.checked_sub(lead_window).unwrap_or(reveal_at);
                let to_spawn = spawn_at.saturating_duration_since(Instant::now());
                let warm_guard = if !to_spawn.is_zero() {
                    let guard = warm_url.map(|url| {
                        cx.update(|cx| {
                            run_infallible(cx, async move {
                                irori_services::media::hls::warm_preview(
                                    &url,
                                    warm_width,
                                    STORE_TRAILER_SKIP,
                                    warm_audio,
                                )
                                .await;
                            })
                        })
                        .abort_on_drop()
                    });
                    cx.background_executor().timer(to_spawn).await;
                    guard
                } else {
                    None
                };
                let remaining = reveal_at.saturating_duration_since(Instant::now());
                this.update(cx, |this, cx| {
                    this.start_preview(target, remaining, cx);
                })
                .ok();
                if !remaining.is_zero() {
                    cx.background_executor().timer(remaining).await;
                    this.update(cx, |this, cx| {
                        if let Some(p) = &mut this.preview {
                            p.reveal_at = None;
                        }
                        cx.notify();
                    })
                    .ok();
                }
                if let Some(guard) = warm_guard {
                    guard.await;
                }
            }));
            return;
        }
        let wait = reveal_at.saturating_duration_since(Instant::now());
        self.preview_dwell = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            this.update(cx, |this, cx| {
                this.start_preview(target, Duration::ZERO, cx);
            })
            .ok();
        }));
    }

    pub fn disarm_game_preview(&mut self, cx: &mut Context<Self>) {
        self.disarm_game_preview_inner(true, false, cx);
    }

    fn disarm_game_preview_inner(
        &mut self,
        clear_focus_clock: bool,
        keep_theme_hold: bool,
        cx: &mut Context<Self>,
    ) {
        self.preview_target = None;
        if clear_focus_clock {
            self.focused_game_since = None;
        }
        self.preview_dwell = None;
        self.preview_idle_timer = None;
        self.preview_gen += 1;
        let hold_changed = self.theme_handoff_hold != keep_theme_hold;
        self.theme_handoff_hold = keep_theme_hold;
        let had_theme = self.preview_theme_audio.take().is_some();
        let had_audio = self.preview.as_ref().is_some_and(|p| p.has_audio);
        self.drop_preview_images(cx);
        let had_preview = self.preview.take().is_some();
        if had_theme || had_audio || hold_changed {
            self.reconcile(cx);
        } else if had_preview {
            cx.notify();
        }
    }

    pub fn frame_for(&self, id: &GameId, cx: &App) -> Option<Arc<RenderImage>> {
        if reduce_motion(cx) {
            return None;
        }
        let p = self.preview.as_ref()?;
        if &p.id != id || p.reveal_at.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        p.frame.clone()
    }

    /// Monotonic generation of the currently visible preview for `id`, used to
    /// key a one-shot fade-in animation over the static hero artwork.
    pub fn preview_reveal_gen(&self, id: &GameId, cx: &App) -> Option<u64> {
        if reduce_motion(cx) {
            return None;
        }
        let p = self.preview.as_ref()?;
        if &p.id != id || p.frame.is_none() || p.reveal_at.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        Some(p.generation)
    }

    /// True once a remote preview for `id` has played smoothly for >= 1 s.
    pub fn preview_steady_for(&self, id: &GameId) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|p| p.id == *id && p.is_remote && p.frames_shown >= 30)
    }

    /// Reset the 3-minute idle auto-stop timer while a preview is running.
    pub(super) fn note_preview_activity(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &self.preview {
            let generation = p.generation;
            self.arm_preview_idle_timer(generation, cx);
        }
    }

    fn arm_preview_idle_timer(&mut self, generation: u64, cx: &mut Context<Self>) {
        self.preview_idle_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IDLE_PREVIEW_STOP).await;
            this.update(cx, |this, cx| this.clear_preview_gen(generation, cx))
                .ok();
        }));
    }

    pub(super) fn drop_preview_images(&mut self, cx: &mut App) {
        let win = self.preview_window;
        if let Some(p) = &mut self.preview {
            for img in p.frame.take().into_iter().chain(p.retired.take()) {
                drop_render_image(img, win, cx);
            }
        }
    }

    pub(super) fn sync_preview_audio(&mut self, cx: &mut Context<Self>) {
        let suppressed = self.audio_suppressed();
        let prefs = Self::prefs(cx);
        let Some(p) = &self.preview else {
            return;
        };
        let uses_bgm_theme =
            self.surface_allows_music(&prefs) && prefs.theme_music && p.target.audio_path.is_some();
        let want_audio = !uses_bgm_theme && prefs.preview_sound && !suppressed;
        if p.has_audio == want_audio {
            return;
        }
        if let Some(gain) = &p.gain {
            let v = if want_audio {
                prefs.preview_gain()
            } else {
                0.0
            };
            gain.set(v);
            if let Some(pm) = &mut self.preview {
                pm.has_audio = want_audio;
            }
            return;
        }
        let target = p.target.clone();
        self.start_preview(target, Duration::ZERO, cx);
    }

    pub(super) fn start_preview(
        &mut self,
        target: PreviewTarget,
        prewarm: Duration,
        cx: &mut Context<Self>,
    ) {
        self.theme_handoff_hold = false;
        if cfg!(test)
            || self.active_surface != Some(Surface::BigPicture)
            || self.is_blocked_by_scene()
            || self.is_auditioning()
        {
            return;
        }
        let prefs = Self::prefs(cx);
        let allow_video = prefs.game_previews && !reduce_motion(cx);
        let allow_sound = prefs.preview_sound && !self.audio_suppressed();

        // When the game has per-game Theme music (file or folder), hand audio
        // to the PCM `bgm` engine so folders work, fades are smooth, and video
        // loops never restart the theme track.
        let use_bgm_theme = self.surface_allows_music(&prefs)
            && prefs.theme_music
            && prefs.preview_sound
            && target.audio_path.is_some();
        if use_bgm_theme && let Some(audio_path) = target.audio_path.clone() {
            self.preview_theme_audio = Some((target.id.clone(), audio_path, target.label.clone()));
            self.reconcile(cx);
        }

        let vol = (!use_bgm_theme && allow_sound).then(|| prefs.preview_gain());
        let will_play_audio = vol.is_some();
        if will_play_audio {
            self.stop_bgm(true);
        }

        let video_path = allow_video.then_some(target.video_path.clone()).flatten();
        let remote_url = (allow_video && video_path.is_none())
            .then_some(target.remote_url.clone())
            .flatten();
        if video_path.is_none() && remote_url.is_none() {
            return;
        }

        let is_remote = video_path.is_none() && remote_url.is_some();
        self.preview_gen += 1;
        let generation = self.preview_gen;
        let reveal_at = (!prewarm.is_zero()).then(|| Instant::now() + prewarm);
        self.drop_preview_images(cx);
        self.preview = Some(ActivePreview {
            id: target.id.clone(),
            target: target.clone(),
            is_remote,
            frame: None,
            retired: None,
            has_audio: will_play_audio,
            reveal_at,
            _stop: None,
            gain: None,
            _pump: None,
            generation,
            frames_shown: 0,
        });
        self.arm_preview_idle_timer(generation, cx);

        let b = backend(cx);
        if let Some(url) = remote_url {
            let req = TrailerRequest {
                url,
                audio_url: None,
                width: target.width,
                start: STORE_TRAILER_SKIP,
                volume: vol,
                fade_in_ms: FADE_IN_MS,
                prewarm_silence_ms: prewarm.as_millis() as u32,
                speed: None,
            };
            let task = run(cx, async move { b.metadata.play_trailer(req).await }).abort_on_drop();
            let pump = cx.spawn(async move |this, cx| {
                let Trailer { mut events, stop } = match task.await {
                    Ok(trailer) => trailer,
                    Err(err) => {
                        tracing::warn!("big picture remote preview failed to start: {err:#}");
                        this.update(cx, |this, cx| this.clear_preview_gen(generation, cx))
                            .ok();
                        return;
                    }
                };
                if !this
                    .update(cx, |this, _| {
                        if let Some(p) = &mut this.preview
                            && p.generation == generation
                        {
                            p._stop = Some(PreviewStop::Remote { _s: stop });
                            return true;
                        }
                        false
                    })
                    .unwrap_or(false)
                {
                    return;
                }
                while let Some(ev) = events.recv().await {
                    let keep = this
                        .update(cx, |this, cx| match ev {
                            TrailerEvent::Frame(f) => this.push_preview_frame(generation, f, cx),
                            TrailerEvent::Failed(err) => {
                                tracing::warn!("big picture remote preview failed: {err}");
                                this.clear_preview_gen(generation, cx);
                                false
                            }
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
            });
            if let Some(p) = &mut self.preview {
                p._pump = Some(pump);
            }
            return;
        }

        let req = LocalMediaRequest {
            video_path,
            audio_path: None,
            width: target.width,
            start: Duration::ZERO,
            volume: vol,
            loop_single: true,
            fade_in_ms: FADE_IN_MS,
            prewarm_silence_ms: prewarm.as_millis() as u32,
        };
        let task = run(cx, async move { b.metadata.play_local_media(req).await }).abort_on_drop();
        let pump = cx.spawn(async move |this, cx| {
            let LocalMedia {
                mut events,
                stop,
                gain,
            } = match task.await {
                Ok(media) => media,
                Err(err) => {
                    tracing::warn!("big picture local preview failed to start: {err:#}");
                    this.update(cx, |this, cx| this.clear_preview_gen(generation, cx))
                        .ok();
                    return;
                }
            };
            if !this
                .update(cx, |this, _| {
                    if let Some(p) = &mut this.preview
                        && p.generation == generation
                    {
                        p._stop = Some(PreviewStop::Local { _s: stop });
                        p.gain = Some(gain);
                        return true;
                    }
                    false
                })
                .unwrap_or(false)
            {
                return;
            }
            while let Some(ev) = events.recv().await {
                let keep = this
                    .update(cx, |this, cx| match ev {
                        LocalMediaEvent::Frame(f) => this.push_preview_frame(generation, f, cx),
                        LocalMediaEvent::AudioStarted => true,
                        LocalMediaEvent::Ended => {
                            this.clear_preview_gen(generation, cx);
                            false
                        }
                        LocalMediaEvent::Failed(err) => {
                            tracing::warn!("big picture local preview failed: {err}");
                            this.clear_preview_gen(generation, cx);
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        });
        if let Some(p) = &mut self.preview {
            p._pump = Some(pump);
        }
    }

    fn push_preview_frame(
        &mut self,
        generation: u64,
        frame: Frame,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = &mut self.preview else {
            return false;
        };
        if p.generation != generation {
            return false;
        }
        let Some(buf) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra) else {
            return true;
        };
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
        let old = p.retired.take();
        p.retired = p.frame.replace(image);
        let should_notify = p.reveal_at.is_none_or(|at| Instant::now() >= at);
        if should_notify {
            p.frames_shown = p.frames_shown.saturating_add(1);
        }
        let win = self.preview_window;
        if let Some(old) = old {
            drop_render_image(old, win, cx);
        }
        if should_notify {
            cx.notify();
        }
        true
    }

    fn clear_preview_gen(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.generation == generation)
        {
            let had_audio = self.preview.as_ref().is_some_and(|p| p.has_audio);
            self.preview_idle_timer = None;
            self.drop_preview_images(cx);
            self.preview = None;
            if had_audio {
                self.reconcile(cx);
            } else {
                cx.notify();
            }
        }
    }

    pub(super) fn start_video_audition(
        &mut self,
        req: LocalMediaRequest,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = run(cx, async move { b.metadata.play_local_media(req).await }).abort_on_drop();
        self.audition_pump = Some(cx.spawn(async move |this, cx| {
            let LocalMedia {
                mut events, stop, ..
            } = match task.await {
                Ok(media) => media,
                Err(err) => {
                    tracing::warn!("ambient video audition failed to start: {err:#}");
                    this.update(cx, |this, cx| this.finish_audition(generation, cx))
                        .ok();
                    return;
                }
            };
            let ok = this
                .update(cx, |this, cx| {
                    if this.audition_gen == generation {
                        this.audition_handle = Some(AuditionHandle::Local { _s: stop });
                        cx.notify();
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
            if !ok {
                return;
            }
            while let Some(ev) = events.recv().await {
                let keep = this
                    .update(cx, |this, cx| match ev {
                        LocalMediaEvent::Frame(f) => this.push_audition_frame(generation, f, cx),
                        LocalMediaEvent::AudioStarted => true,
                        LocalMediaEvent::Ended => {
                            this.finish_audition(generation, cx);
                            false
                        }
                        LocalMediaEvent::Failed(err) => {
                            tracing::warn!("ambient video audition failed: {err}");
                            this.finish_audition(generation, cx);
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    pub(super) fn push_audition_frame(
        &mut self,
        generation: u64,
        frame: Frame,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.audition_gen != generation {
            return false;
        }
        let Some(buf) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra) else {
            return true;
        };
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
        let old = self.audition_retired.take();
        self.audition_retired = self.audition_frame.replace(image);
        if let Some(old) = old {
            drop_render_image(old, None, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn drop_audition_images(&mut self, cx: &mut App) {
        for img in self
            .audition_frame
            .take()
            .into_iter()
            .chain(self.audition_retired.take())
        {
            drop_render_image(img, None, cx);
        }
    }
}

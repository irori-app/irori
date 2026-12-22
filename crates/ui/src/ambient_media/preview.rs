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

use crate::state::{backend, run};
use crate::style::reduce_motion;

use super::{AmbientMediaController, FADE_IN_MS, PREWARM_LEAD_MS, Surface};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewTarget {
    pub id: GameId,
    pub label: SharedString,
    pub video_path: Option<PathBuf>,
    pub audio_path: Option<PathBuf>,
    /// Direct HTTPS store trailer URL (never YouTube), used only when opt-in is on.
    pub remote_url: Option<String>,
    /// Target decode width in physical pixels (clamped up to 1280).
    pub width: u32,
}

pub(super) enum PreviewStop {
    Local(LocalMediaStop),
    Remote(TrailerStop),
}

impl Drop for PreviewStop {
    fn drop(&mut self) {
        match self {
            Self::Local(_s) => {}
            Self::Remote(_s) => {}
        }
    }
}

pub(super) struct ActivePreview {
    pub(super) id: GameId,
    pub(super) target: PreviewTarget,
    pub(super) frame: Option<Arc<RenderImage>>,
    pub(super) retired: Option<Arc<RenderImage>>,
    pub(super) has_audio: bool,
    pub(super) reveal_at: Option<Instant>,
    pub(super) _stop: Option<PreviewStop>,
    pub(super) gain: Option<GainControl>,
    pub(super) _pump: Option<Task<()>>,
    pub(super) generation: u64,
}

/// Start a local video file and bridge its events to [`TrailerEvent`],
/// returning the stop handle and event receiver.
pub(crate) async fn play_local_trailer(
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
    } = b.play_local_media(req).await?;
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
    pub fn arm_game_preview(&mut self, target: PreviewTarget, cx: &mut Context<Self>) {
        if self.active_surface != Some(Surface::BigPicture) {
            return;
        }
        if self.preview_target.as_ref() == Some(&target) {
            return;
        }
        self.disarm_game_preview(cx);
        let prefs = Self::prefs(cx);
        let want_video = prefs.game_previews
            && !reduce_motion(cx)
            && (target.video_path.is_some()
                || (prefs.store_trailer_fallback && target.remote_url.is_some()));
        let want_audio = prefs.theme_music && prefs.preview_sound && target.audio_path.is_some();
        if !want_video && !want_audio {
            return;
        }
        self.preview_target = Some(target.clone());
        let delay = prefs.preview_delay();
        let is_remote = target.video_path.is_none() && target.remote_url.is_some();
        let lead = if is_remote && delay.as_millis() as u64 > PREWARM_LEAD_MS {
            Duration::from_millis(PREWARM_LEAD_MS)
        } else {
            Duration::ZERO
        };
        let wait = delay.saturating_sub(lead);
        self.preview_dwell = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                this.start_preview(target, lead, cx);
            })
            .ok();
            if !lead.is_zero() {
                cx.background_executor().timer(lead).await;
                this.update(cx, |this, cx| {
                    if let Some(p) = &mut this.preview {
                        p.reveal_at = None;
                    }
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    pub fn disarm_game_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_target = None;
        self.preview_dwell = None;
        self.preview_gen += 1;
        let had_theme = self.preview_theme_audio.take().is_some();
        let had_audio = self.preview.as_ref().is_some_and(|p| p.has_audio);
        self.drop_preview_images(cx);
        let had_preview = self.preview.take().is_some();
        if had_theme || had_audio {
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

    pub(super) fn drop_preview_images(&mut self, cx: &mut App) {
        if let Some(p) = &mut self.preview {
            for img in p.frame.take().into_iter().chain(p.retired.take()) {
                cx.drop_image(img, None);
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

        self.preview_gen += 1;
        let generation = self.preview_gen;
        let reveal_at = (!prewarm.is_zero()).then(|| Instant::now() + prewarm);
        self.drop_preview_images(cx);
        self.preview = Some(ActivePreview {
            id: target.id.clone(),
            target: target.clone(),
            frame: None,
            retired: None,
            has_audio: will_play_audio,
            reveal_at,
            _stop: None,
            gain: None,
            _pump: None,
            generation,
        });

        let b = backend(cx);
        if let Some(url) = remote_url {
            let req = TrailerRequest {
                url,
                audio_url: None,
                width: target.width,
                start: Duration::ZERO,
                volume: vol,
                fade_in_ms: FADE_IN_MS,
                prewarm_silence_ms: prewarm.as_millis() as u32,
            };
            let task = run(cx, async move { b.play_trailer(req).await });
            let pump = cx.spawn(async move |this, cx| {
                let Ok(Trailer { mut events, stop }) = task.await else {
                    this.update(cx, |this, cx| this.clear_preview_gen(generation, cx))
                        .ok();
                    return;
                };
                if !this
                    .update(cx, |this, _| {
                        if let Some(p) = &mut this.preview
                            && p.generation == generation
                        {
                            p._stop = Some(PreviewStop::Remote(stop));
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
                            TrailerEvent::Failed(_) => {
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
        let task = run(cx, async move { b.play_local_media(req).await });
        let pump = cx.spawn(async move |this, cx| {
            let Ok(LocalMedia {
                mut events,
                stop,
                gain,
            }) = task.await
            else {
                this.update(cx, |this, cx| this.clear_preview_gen(generation, cx))
                    .ok();
                return;
            };
            if !this
                .update(cx, |this, _| {
                    if let Some(p) = &mut this.preview
                        && p.generation == generation
                    {
                        p._stop = Some(PreviewStop::Local(stop));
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
                        LocalMediaEvent::Ended | LocalMediaEvent::Failed(_) => {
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
        if let Some(old) = old {
            cx.drop_image(old, None);
        }
        if p.reveal_at.is_none_or(|at| Instant::now() >= at) {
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
            self.drop_preview_images(cx);
            self.preview = None;
            if had_audio {
                self.reconcile(cx);
            } else {
                cx.notify();
            }
        }
    }
}

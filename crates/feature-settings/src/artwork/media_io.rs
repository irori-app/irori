//! State and I/O helpers for the per-game `Previews & music` Bento row in
//! `Game Settings -> Media`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, SharedString, Window};
use irori_services::media::{FfmpegStatus, LocalMediaRequest, MediaProbe};
use irori_settings_schema::{AUDIO_EXTENSIONS, VIDEO_EXTENSIONS};
use irori_ui::ambient_media;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::ArtworkPanel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MediaKind {
    Video,
    Audio,
}

impl MediaKind {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    pub(super) fn matches(self, path: &Path) -> bool {
        let allowed = match self {
            Self::Video => VIDEO_EXTENSIONS,
            Self::Audio => AUDIO_EXTENSIONS,
        };
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| allowed.iter().any(|a| a.eq_ignore_ascii_case(ext)))
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct SlotProbe {
    pub(super) path: String,
    pub(super) info: Option<MediaProbe>,
    pub(super) poster: Option<String>,
    pub(super) tracks: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct MediaState {
    pub(super) video: SlotProbe,
    pub(super) audio: SlotProbe,
    pub(super) ss_video: Option<String>,
    pub(super) ffmpeg: Option<FfmpegStatus>,
    pub(super) installing_ffmpeg: bool,
}

pub(super) fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub(super) fn track_count_label(count: usize) -> SharedString {
    let s = count.to_string();
    let key = if count == 1 {
        "settings.art.media.tracks_one"
    } else {
        "settings.art.media.tracks_other"
    };
    t_args(key, &[("count", s.as_str())])
}

pub(super) fn start_dir(kind: MediaKind, cx: &App) -> Option<PathBuf> {
    let prefs = &models(cx).settings.read(cx).app.ambient_media;
    let raw = match kind {
        MediaKind::Video => prefs.last_video_dir.as_deref(),
        MediaKind::Audio => prefs.last_music_dir.as_deref(),
    }?;
    let p = PathBuf::from(raw);
    p.is_dir().then_some(p)
}

pub(super) fn remember_dir(kind: MediaKind, picked: &Path, is_dir: bool, cx: &App) {
    let dir = if is_dir {
        Some(picked.to_path_buf())
    } else {
        picked.parent().map(Path::to_path_buf)
    };
    let Some(dir) = dir.map(|p| p.to_string_lossy().into_owned()) else {
        return;
    };
    let b = backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        b.settings.update_app(move |s| match kind {
            MediaKind::Video => s.ambient_media.last_video_dir = Some(dir),
            MediaKind::Audio => s.ambient_media.last_music_dir = Some(dir),
        });
    })
    .detach();
}

pub(super) fn toggle_audition(
    path: &str,
    main_track: Option<String>,
    label: SharedString,
    cx: &mut App,
) {
    let ctrl = ambient_media::controller(cx);
    let already = ctrl.read(cx).audition_label().is_some_and(|l| l == &label);
    if already {
        ambient_media::stop_audition(cx);
        return;
    }
    let vol = models(cx).settings.read(cx).app.ambient_media.music_gain();
    let req = LocalMediaRequest {
        video_path: None,
        audio_path: Some(PathBuf::from(path)),
        width: 0,
        start: Duration::ZERO,
        volume: Some(vol),
        loop_single: false,
        fade_in_ms: 200,
        prewarm_silence_ms: 0,
    };
    ctrl.update(cx, |this, cx| {
        this.start_audition_with_main_track(req, label, main_track, cx)
    });
}

pub(super) fn audition_label(kind: MediaKind, key: &str) -> SharedString {
    SharedString::from(format!("settings-art-{}-{key}", kind.id()))
}

impl ArtworkPanel {
    pub(super) fn init_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_media_probes(cx);
        let b = backend(cx);
        let ff_task =
            irori_ui::state::run_infallible(
                cx,
                async move { b.metadata.ffmpeg_status(false).await },
            );
        cx.spawn_in(window, async move |this, cx| {
            if let Some(st) = ff_task.await {
                this.update_in(cx, |this, _, cx| {
                    this.media.ffmpeg = Some(st);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn refresh_media_probes(&mut self, cx: &mut Context<Self>) {
        let overrides = self.overrides(cx);
        let ss_video = backend(cx)
            .metadata
            .screenscraper_video_for(&self.id)
            .map(|p| p.to_string_lossy().into_owned());
        self.media.ss_video = ss_video.clone();
        for kind in [MediaKind::Video, MediaKind::Audio] {
            let path = match kind {
                MediaKind::Video => overrides
                    .preview_video
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| ss_video.clone())
                    .unwrap_or_default(),
                MediaKind::Audio => overrides
                    .preview_audio
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_default(),
            };
            let slot = match kind {
                MediaKind::Video => &mut self.media.video,
                MediaKind::Audio => &mut self.media.audio,
            };
            if slot.path == path {
                continue;
            }
            slot.path = path.clone();
            slot.info = None;
            slot.poster = None;
            slot.tracks.clear();
            if path.is_empty() {
                continue;
            }
            let b = backend(cx);
            let p = PathBuf::from(path.clone());
            let task = irori_ui::state::run_infallible(cx, async move {
                let info = b.metadata.probe_local_media(p.clone()).await;
                let poster = if kind == MediaKind::Video && info.exists {
                    b.metadata
                        .video_poster(p.clone())
                        .await
                        .ok()
                        .map(|x| x.to_string_lossy().into_owned())
                } else {
                    None
                };
                let tracks = if kind == MediaKind::Audio && info.is_dir {
                    b.metadata
                        .list_audio_folder(p)
                        .await
                        .into_iter()
                        .filter_map(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()))
                        .collect()
                } else {
                    Vec::new()
                };
                (info, poster, tracks)
            });
            cx.spawn(async move |this, cx| {
                let Some((info, poster, tracks)) = task.await else {
                    return;
                };
                this.update(cx, |this, cx| {
                    let slot = match kind {
                        MediaKind::Video => &mut this.media.video,
                        MediaKind::Audio => &mut this.media.audio,
                    };
                    if slot.path == path {
                        (slot.info, slot.poster, slot.tracks) = (Some(info), poster, tracks);
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    pub(super) fn set_media(
        &mut self,
        kind: MediaKind,
        value: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.overrides(cx);
        let cleaned = value.and_then(|s| {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        });
        match kind {
            MediaKind::Video => next.preview_video = cleaned,
            MediaKind::Audio => next.set_preview_audio(cleaned),
        }
        let lbl = audition_label(kind, &self.id.key());
        if ambient_media::controller(cx)
            .read(cx)
            .audition_label()
            .is_some_and(|l| l == &lbl)
        {
            ambient_media::stop_audition(cx);
        }
        let b = backend(cx);
        let id = self.id.clone();
        irori_ui::state::run_infallible(cx, async move { b.set_game_overrides(&id, next).await })
            .detach();
        cx.notify();
    }

    pub(super) fn set_main_track(&mut self, value: Option<String>, cx: &mut Context<Self>) {
        let mut next = self.overrides(cx);
        next.set_preview_audio_main_track(value.as_deref());
        let b = backend(cx);
        let id = self.id.clone();
        irori_ui::state::run_infallible(cx, async move { b.set_game_overrides(&id, next).await })
            .detach();
        cx.notify();
    }

    pub(super) fn handle_media_drop(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.overrides(cx);
        let mut changed = false;
        for path in paths {
            if path.is_dir() {
                remember_dir(MediaKind::Audio, path, true, cx);
                next.set_preview_audio(Some(path.to_string_lossy().into_owned()));
                changed = true;
            } else if MediaKind::Video.matches(path) {
                remember_dir(MediaKind::Video, path, false, cx);
                next.preview_video = Some(path.to_string_lossy().into_owned());
                changed = true;
            } else if MediaKind::Audio.matches(path) {
                remember_dir(MediaKind::Audio, path, false, cx);
                next.set_preview_audio(Some(path.to_string_lossy().into_owned()));
                changed = true;
            }
        }
        if changed {
            let b = backend(cx);
            let id = self.id.clone();
            irori_ui::state::run_infallible(
                cx,
                async move { b.set_game_overrides(&id, next).await },
            )
            .detach();
            cx.notify();
        } else if !paths.is_empty() {
            window.push_notification(
                Notification::error(t("settings.art.media.unsupported_format"))
                    .title(t("settings.art.choose_failed")),
                cx,
            );
        }
    }
}

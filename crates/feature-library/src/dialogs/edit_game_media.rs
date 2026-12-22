//! Per-game ambient media methods (`Preview video`, `Theme music`, drag-and-drop,
//! probe/poster loading, and optional `ffmpeg` download) for [`EditGameDialog`].

use gpui_kit::{Context, Window};
use irori_ui::backend;
use irori_ui::i18n::t;

use super::super::media_picker::{
    MediaKind, apply_media_drop, pick_media_file, pick_music_folder, remember_dir,
};
use super::EditGameDialog;

impl EditGameDialog {
    pub(super) fn browse_media(
        &mut self,
        kind: MediaKind,
        folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if folder {
            let picked = pick_music_folder(t("library.media.pick_folder"), cx);
            cx.spawn_in(window, async move |this, cx| {
                let Some(path) = picked.await else { return };
                this.update_in(cx, |this, _, cx| {
                    remember_dir(MediaKind::Audio, &path, true, cx);
                    this.preview_audio = Some(path.to_string_lossy().into_owned());
                    this.refresh_media_probes(cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
            return;
        }
        let prompt = match kind {
            MediaKind::Video => t("library.media.pick_video"),
            MediaKind::Audio => t("library.media.pick_audio"),
        };
        let picked = pick_media_file(kind, prompt, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            this.update_in(cx, |this, _, cx| {
                remember_dir(kind, &path, false, cx);
                let val = path.to_string_lossy().into_owned();
                match kind {
                    MediaKind::Video => this.preview_video = Some(val),
                    MediaKind::Audio => this.preview_audio = Some(val),
                }
                this.refresh_media_probes(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn handle_media_drop(
        &mut self,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) {
        if apply_media_drop(paths, &mut self.preview_video, &mut self.preview_audio, cx) {
            self.refresh_media_probes(cx);
            cx.notify();
        }
    }

    pub(super) fn download_ffmpeg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing_ffmpeg {
            return;
        }
        self.installing_ffmpeg = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let offer = b.ffmpeg_download_offer().await?;
            b.download_ffmpeg(&offer).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.installing_ffmpeg = false;
                if let Err(e) = res {
                    irori_ui::toast::notify_error(
                        t("library.media.ffmpeg_download"),
                        &e,
                        window,
                        cx,
                    );
                } else {
                    let b = backend(cx);
                    let st_task =
                        irori_ui::state::run_infallible(
                            cx,
                            async move { b.ffmpeg_status(true).await },
                        );
                    cx.spawn(async move |this, cx| {
                        if let Some(st) = st_task.await {
                            this.update(cx, |this, cx| {
                                this.ffmpeg_status = Some(st);
                                cx.notify();
                            })
                            .ok();
                        }
                    })
                    .detach();
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn refresh_media_probes(&mut self, cx: &mut Context<Self>) {
        let ss_video = backend(cx)
            .screenscraper_video_for(&self.id)
            .map(|p| p.to_string_lossy().into_owned());
        for kind in [MediaKind::Video, MediaKind::Audio] {
            let path = match kind {
                MediaKind::Video => self
                    .preview_video
                    .clone()
                    .or_else(|| ss_video.clone())
                    .unwrap_or_default(),
                MediaKind::Audio => self.preview_audio.clone().unwrap_or_default(),
            };
            let slot = match kind {
                MediaKind::Video => &mut self.video_probe,
                MediaKind::Audio => &mut self.audio_probe,
            };
            if slot.path == path {
                continue;
            }
            slot.path = path.clone();
            slot.info = None;
            slot.poster = None;
            if path.is_empty() {
                continue;
            }
            let b = backend(cx);
            let p = std::path::PathBuf::from(path.clone());
            let task = irori_ui::state::run_infallible(cx, async move {
                let info = b.probe_local_media(p.clone()).await;
                let poster = if kind == MediaKind::Video && info.exists {
                    b.video_poster(p)
                        .await
                        .ok()
                        .map(|x| x.to_string_lossy().into_owned())
                } else {
                    None
                };
                (info, poster)
            });
            cx.spawn(async move |this, cx| {
                let Some((info, poster)) = task.await else {
                    return;
                };
                this.update(cx, |this, cx| {
                    let slot = match kind {
                        MediaKind::Video => &mut this.video_probe,
                        MediaKind::Audio => &mut this.audio_probe,
                    };
                    if slot.path == path {
                        slot.info = Some(info);
                        slot.poster = poster;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }
}

//! Local preview video playback pump for [`TrailerPlayer`].

use std::time::Duration;

use gpui_kit::{App, Context};
use parking_lot::Mutex;

use super::{ActiveStop, TrailerPlayer};
use irori_ui::state::{backend, run, run_infallible};

static LAST_WARMED_URL: Mutex<Option<String>> = Mutex::new(None);

impl TrailerPlayer {
    /// Lightweight prefetch of the active trailer's HLS `.m3u8` playlists
    /// (~20 KB text, zero video bytes) so clicking Play skips playlist RTT.
    pub(super) fn prefetch_current_hls(&self, cx: &App) {
        let Some(url) = self.videos.get(self.index).map(|v| v.url.clone()) else {
            return;
        };
        let b = backend(cx);
        if b.working_offline() || !irori_services::media::hls::is_hls_url(&url) {
            return;
        }
        let width = self.width.get().max(1920);
        run_infallible(cx, async move {
            irori_services::media::hls::prefetch_playlists(&url, width).await;
        })
        .detach();
    }

    /// Speculatively warm `init` + lead segment on Play-button hover so
    /// clicking Play decodes Frame 1 from RAM instead of waiting on CDN RTT.
    pub(super) fn warm_current_hls(&self, cx: &App) {
        if self.playing() || !self.ffmpeg.is_some_and(|f| f.found) {
            return;
        }
        let Some(url) = self.videos.get(self.index).map(|v| v.url.clone()) else {
            return;
        };
        let b = backend(cx);
        if b.working_offline() || !irori_services::media::hls::is_hls_url(&url) {
            return;
        }
        {
            let mut last = LAST_WARMED_URL.lock();
            if last.as_deref() == Some(url.as_str()) {
                return;
            }
            *last = Some(url.clone());
        }
        let width = self.width.get();
        let with_audio = !self.muted;
        run_infallible(cx, async move {
            irori_services::media::hls::warm_preview(&url, width, Duration::ZERO, with_audio).await;
        })
        .detach();
    }

    pub(super) fn check_ffmpeg(&mut self, look_again: bool, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = run_infallible(
            cx,
            async move { b.metadata.ffmpeg_status(look_again).await },
        );
        cx.spawn(async move |this, cx| {
            let status = task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                this.ffmpeg = Some(status);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn start_local(
        &mut self,
        url: String,
        generation: u64,
        width: u32,
        start: Duration,
        volume: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = run(
            cx,
            irori_ui::ambient_media::play_local_trailer(b, url, width, start, volume),
        )
        .abort_on_drop();
        self.pump = Some(cx.spawn(async move |this, cx| {
            let Ok((stop, mut rx)) = task.await else {
                this.update(cx, |t, cx| {
                    t.fail(generation, "local video failed".into(), cx)
                })
                .ok();
                return;
            };
            if !this
                .update(cx, |t, _| {
                    (t.generation == generation)
                        .then(|| t.stop = Some(ActiveStop::Local(stop)))
                        .is_some()
                })
                .unwrap_or(false)
            {
                return;
            }
            while let Some(ev) = rx.recv().await {
                let keep = this
                    .update(cx, |t, cx| match ev {
                        Some(m) => t.on_event(generation, m, cx),
                        None => {
                            t.position = Duration::ZERO;
                            t.start(cx);
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
        cx.notify();
    }
}

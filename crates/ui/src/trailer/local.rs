//! Local preview video playback pump for [`TrailerPlayer`].

use std::time::Duration;

use gpui_kit::Context;

use super::{ActiveStop, TrailerPlayer};
use crate::state::{backend, run};

impl TrailerPlayer {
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
            crate::ambient_media::play_local_trailer(b, url, width, start, volume),
        );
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

//! One silent, local preview on the selected desktop carousel card.
//! No polling when the selection is still. A spent preview stays spent until
//! another selection. Only the image entity is invalidated for each frame.
use super::*;
use irori_services::media::{LocalMediaEvent, LocalMediaRequest};
use irori_ui::nav::{Route, navigator};
use std::path::PathBuf;

const DWELL: Duration = Duration::from_millis(650);
const LIMIT: Duration = Duration::from_secs(10);

struct Clip {
    frames: [Option<Arc<RenderImage>>; 2],
    pump: Option<Task<()>>,
    window: gpui_kit::AnyWindowHandle,
}

fn request(path: PathBuf) -> LocalMediaRequest {
    LocalMediaRequest {
        video_path: Some(path),
        audio_path: None,
        volume: None,
        width: 512,
        start: Duration::ZERO,
        loop_single: false,
        fade_in_ms: 0,
        prewarm_silence_ms: 0,
    }
}

pub fn preview(id: GameId, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let prefs = &irori_ui::models(cx).settings.read(cx).app.ambient_media;
    if !prefs.game_previews
        || irori_ui::style::reduce_motion(cx)
        || !window.is_visible()
        || !window.is_window_active()
    {
        return None;
    }
    let delay = prefs.preview_delay().max(DWELL);
    let path = irori_ui::models(cx)
        .library
        .read(cx)
        .preview_media(&id)
        .0
        .map(PathBuf::from);
    // Key on selection, never on animation state. The old entity is released
    // before the next dwell can finish, even when scrubbing with the wheel.
    let key = SharedString::from(format!("arcade-preview-{}", id.key()));
    let slot = window.use_keyed_state(key, cx, |window, cx| {
        cx.new(|cx| Clip::start(id, path, delay, window, cx))
    });
    Some(slot.read(cx).clone().into_any_element())
}

impl Clip {
    fn start(
        id: GameId,
        path: Option<PathBuf>,
        delay: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let b = backend(cx);
        let task = run(cx, async move {
            tokio::time::sleep(delay).await;
            let Some(file) = path.or_else(|| b.metadata.screenscraper_video_for(&id)) else {
                return Ok(None);
            };
            b.metadata.play_local_media(request(file)).await.map(Some)
        })
        .abort_on_drop();
        let pump = cx.spawn(async move |this, cx| {
            let Ok(Some(mut player)) = task.await else {
                return;
            };
            let start = Instant::now();
            while let Some(LocalMediaEvent::Frame(frame)) = player.events.recv().await {
                if start.elapsed() >= LIMIT || frame.position >= LIMIT {
                    break;
                }
                let Some(pixels) =
                    image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
                else {
                    break;
                };
                let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
                if this
                    .update(cx, |this, cx| {
                        if let Some(old) = this.frames[1].take() {
                            drop_render_image(old, Some(this.window), cx);
                        }
                        this.frames[1] = this.frames[0].replace(image);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            drop(player);
            this.update(cx, |this, cx| {
                this.clear(cx);
                cx.notify();
            })
            .ok();
        });
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.stop(cx);
            }
        })
        .detach();
        cx.observe(&navigator(cx), |this, nav, cx| {
            if !matches!(nav.read(cx).current(), Route::Library) {
                this.stop(cx);
            }
        })
        .detach();
        cx.on_release(|this: &mut Self, cx| this.clear(cx)).detach();
        Self {
            frames: [None, None],
            pump: Some(pump),
            window: window.window_handle(),
        }
    }

    fn clear(&mut self, cx: &mut App) {
        for frame in self.frames.iter_mut().filter_map(Option::take) {
            drop_render_image(frame, Some(self.window), cx);
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.pump = None;
        self.clear(cx);
        cx.notify();
    }
}
impl Render for Clip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().absolute().inset_0().size_full().children(
            self.frames[0]
                .clone()
                .map(|f| img(f).size_full().rounded_md().object_fit(ObjectFit::Cover)),
        )
    }
}

#[cfg(test)]
#[test]
fn marquee_never_loops_or_requests_audio() {
    let req = request("local.mp4".into());
    assert_eq!(req.video_path, Some("local.mp4".into()));
    assert!(req.audio_path.is_none() && req.volume.is_none() && !req.loop_single);
    assert!(req.width <= 512);
}

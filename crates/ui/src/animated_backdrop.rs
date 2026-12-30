use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Global, ObjectFit, Pixels,
    RenderImage as Img, Task, Window,
};
use irori_core::settings::AnimatedArtworkMode;
pub use irori_packs::animated_backdrop::{BackdropOwner, BackdropPauseReason};
use irori_services_media_tuning::animated_art::{
    AnimatedArtEngine, SlotRequest, probe_animated_art, url_could_be_animated,
};
use irori_ui_kit::components::animated_frame_overlay;

/// Coalesce bursty multi-slot animated artwork redraws to at most one global
/// `ArtStore` notification per ~60 Hz frame while firing leading ticks at 0 ms.
const NOTIFY_COALESCE_INTERVAL: Duration = Duration::from_millis(16);

/// Drop a retired GPU [`Img`] from every open window's sprite atlas.
///
/// When called while a window is borrowed (such as inside `Render::render` or
/// a window observer), `cx.drop_image(img, None)` skips that window because
/// GPUI temporarily removes the borrowed window from `App::windows`. Passing
/// `Some(window)` evicts from all windows immediately; passing `None` defers
/// `cx.drop_image(img, None)` to `flush_effects` once all borrowed windows are
/// returned to `App::windows` (and safely skips any already-closed window).
fn drop_retired_image(image: Arc<Img>, window: Option<&mut Window>, cx: &mut App) {
    if let Some(window) = window {
        cx.drop_image(image, Some(window));
    } else {
        cx.defer(move |cx| cx.drop_image(image, None));
    }
}

pub struct AnimatedBackdropPlayer(pub BackdropOwner, pub Option<Arc<Img>>, Option<Task<()>>);
impl AnimatedBackdropPlayer {
    pub fn new(owner: BackdropOwner, cx: &mut Context<Self>) -> Self {
        let mut p = Self(owner, None, None);
        let rm = cx.has_global::<crate::Models>() && crate::style::reduce_motion(cx);
        p.set_paused(BackdropPauseReason::ReducedMotion, rm, cx);
        p
    }
    pub fn set_paused(&mut self, r: BackdropPauseReason, off: bool, cx: &mut Context<Self>) {
        if off {
            self.0.pause_and_cancel(r, &mut self.2);
            self.swap(None, cx);
        } else if let Some(s) = self.0.resume_session(r, self.2.is_none()) {
            self.2 = Some(cx.spawn(async move |this, cx| {
                while let Some((i, d)) = cx.background_executor().spawn(s.step_future()).await
                    && let Some(d) = this.update(cx, |p, cx| p.swap(Some(i), cx)).ok().and(d)
                {
                    cx.background_executor().timer(d).await;
                }
                drop(this.update(cx, |p, _| p.2 = None));
            }));
        }
    }
    fn swap(&mut self, i: Option<image::Frame>, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.1, i.map(|i| Arc::new(Img::new(vec![i]))));
        if let Some(o) = old {
            drop_retired_image(o, None, cx);
        }
        cx.notify();
    }
}

/// Global GPUI host for optional animated game artwork backed by [`AnimatedArtEngine`].
pub struct AnimatedArtHub {
    engine: AnimatedArtEngine,
    frames: HashMap<String, Arc<Img>>,
    tasks: HashMap<String, Task<()>>,
    mode: AnimatedArtworkMode,
    last_notify: Option<Instant>,
    notify_scheduled: bool,
    notify_task: Option<Task<()>>,
}

#[derive(Clone)]
struct HubGlobal(Entity<AnimatedArtHub>);
impl Global for HubGlobal {}

pub(crate) fn install(cx: &mut App) {
    let e = cx.new(|_| AnimatedArtHub {
        engine: AnimatedArtEngine::new(),
        frames: HashMap::new(),
        tasks: HashMap::new(),
        mode: AnimatedArtworkMode::Off,
        last_notify: None,
        notify_scheduled: false,
        notify_task: None,
    });
    cx.set_global(HubGlobal(e));
}

fn hub(cx: &App) -> Option<Entity<AnimatedArtHub>> {
    cx.try_global::<HubGlobal>().map(|g| g.0.clone())
}

fn flush_art_store_notify(cx: &mut App) {
    if let Some(store) = crate::art::try_art_store(cx) {
        store.update(cx, |_, cx| cx.notify());
    }
}

pub fn animated_art_frame(
    url: &str,
    max_size: (u32, u32),
    active: bool,
    cx: &mut App,
) -> Option<Arc<Img>> {
    request_art_frame(url, max_size, active, cx)?.frame
}

/// A granted playback slot counts against the caller's limit even while the
/// first frame is decoding. Pending probes and static images have no slot.
pub struct ActiveArtwork {
    pub frame: Option<Arc<Img>>,
}

pub fn request_art_frame(
    url: &str,
    max_size: (u32, u32),
    active: bool,
    cx: &mut App,
) -> Option<ActiveArtwork> {
    if !url_could_be_animated(url)
        || (cx.has_global::<crate::Models>() && crate::style::reduce_motion(cx))
    {
        return None;
    }
    hub(cx)?.update(cx, |h, cx| {
        let mode = if cx.has_global::<crate::Models>() {
            crate::models(cx).settings.read(cx).app.ui.animated_artwork
        } else {
            h.mode
        };
        if !mode.animates(active) {
            return None;
        }
        match h.engine.request_slot(url, max_size, active) {
            SlotRequest::None => None,
            SlotRequest::StartProbe => {
                if let Some(b) = crate::state::try_backend(cx) {
                    let key = url.to_owned();
                    let req = key.clone();
                    let j = b.spawn(async move { probe_animated_art(&req).await });
                    cx.spawn(async move |this, cx| {
                        let res = j.await.ok().and_then(|r| r.ok());
                        drop(this.update(cx, |h, cx| {
                            if h.engine.finish_probe(key, res) {
                                cx.notify();
                                h.schedule_notify_views(cx);
                            }
                        }));
                    })
                    .detach();
                }
                None
            }
            SlotRequest::Active {
                key,
                start_step,
                finished,
                evicted,
            } => {
                for k in evicted {
                    h.drop_slot(&k, None, cx);
                }
                if !finished && (start_step || !h.tasks.contains_key(&key)) {
                    h.spawn_slot(key.clone(), cx);
                }
                Some(ActiveArtwork {
                    frame: h.frames.get(&key).cloned(),
                })
            }
        }
    })
}

pub fn animated_art_overlay(
    url: &str,
    max_size: (u32, u32),
    active: bool,
    radius: Pixels,
    fit: ObjectFit,
    opacity: f32,
    cx: &mut App,
) -> Option<AnyElement> {
    animated_art_frame(url, max_size, active, cx)
        .map(|f| animated_frame_overlay(f, radius, fit, opacity))
}

fn update_hub(cx: &mut App, f: impl FnOnce(&mut AnimatedArtHub, &mut Context<AnimatedArtHub>)) {
    if let Some(e) = hub(cx) {
        e.update(cx, f);
    }
}

pub fn set_paused(reason: BackdropPauseReason, paused: bool, cx: &mut App) {
    update_hub(cx, |h, cx| h.set_paused(reason, paused, None, cx));
}

pub fn set_paused_in(reason: BackdropPauseReason, paused: bool, window: &mut Window, cx: &mut App) {
    update_hub(cx, |h, cx| h.set_paused(reason, paused, Some(window), cx));
}

pub fn sync_settings(reduced_motion: bool, mode: AnimatedArtworkMode, cx: &mut App) {
    sync_settings_inner(reduced_motion, mode, None, cx);
}

pub fn sync_settings_in(
    reduced_motion: bool,
    mode: AnimatedArtworkMode,
    window: &mut Window,
    cx: &mut App,
) {
    sync_settings_inner(reduced_motion, mode, Some(window), cx);
}

fn sync_settings_inner(
    reduced_motion: bool,
    mode: AnimatedArtworkMode,
    mut window: Option<&mut Window>,
    cx: &mut App,
) {
    update_hub(cx, |h, cx| {
        h.mode = mode;
        if mode == AnimatedArtworkMode::Off {
            h.evict_all(window.as_deref_mut(), cx);
        }
        h.set_paused(
            BackdropPauseReason::ReducedMotion,
            reduced_motion || mode == AnimatedArtworkMode::Off,
            window,
            cx,
        );
    });
}

pub fn evict_active_slots(cx: &mut App) {
    update_hub(cx, |h, cx| h.evict_all(None, cx));
}

pub fn evict_active_slots_in(window: &mut Window, cx: &mut App) {
    update_hub(cx, |h, cx| h.evict_all(Some(window), cx));
}

pub fn forget_urls(urls: &[String], cx: &mut App) {
    update_hub(cx, |h, cx| {
        for k in h.engine.forget_urls(urls) {
            h.drop_slot(&k, None, cx);
        }
    });
}

pub fn clear_cache(cx: &mut App) {
    update_hub(cx, |h, cx| {
        h.evict_all(None, cx);
        h.engine.clear_cache();
    });
}

impl AnimatedArtHub {
    fn schedule_notify_views(&mut self, cx: &mut Context<Self>) {
        if self.notify_scheduled {
            return;
        }
        let now = Instant::now();
        let remaining = self.last_notify.and_then(|prev| {
            NOTIFY_COALESCE_INTERVAL.checked_sub(now.saturating_duration_since(prev))
        });
        self.notify_scheduled = true;
        if let Some(delay) = remaining
            && !delay.is_zero()
        {
            self.notify_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                drop(this.update(cx, |h, cx| {
                    h.notify_scheduled = false;
                    h.notify_task = None;
                    h.last_notify = Some(Instant::now());
                    cx.notify();
                    cx.defer(flush_art_store_notify);
                }));
            }));
        } else {
            self.last_notify = Some(now);
            let weak = cx.entity().downgrade();
            cx.defer(move |cx| {
                drop(weak.update(cx, |h, _| {
                    h.notify_scheduled = false;
                }));
                flush_art_store_notify(cx);
            });
        }
    }

    fn cancel_notify_coalesce(&mut self) {
        self.notify_scheduled = false;
        self.notify_task = None;
    }

    fn spawn_slot(&mut self, key: String, cx: &mut Context<Self>) {
        let pool = self.engine.pool.clone();
        let slot = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let mut first = true;
            while let Some((frame, delay)) = cx
                .background_executor()
                .spawn(pool.step_slot_future(slot.clone()))
                .await
            {
                let keep = this
                    .update(cx, |h, cx| {
                        if !h.engine.record_tick(&slot, first) {
                            h.drop_slot(&slot, None, cx);
                            return false;
                        }
                        if let Some(old) = h
                            .frames
                            .insert(slot.clone(), Arc::new(Img::new(vec![frame])))
                        {
                            drop_retired_image(old, None, cx);
                        }
                        cx.notify();
                        h.schedule_notify_views(cx);
                        true
                    })
                    .unwrap_or(false);
                first = false;
                if !keep {
                    break;
                }
                let Some(d) = delay else { break };
                cx.background_executor().timer(d).await;
            }
            drop(this.update(cx, |h, _| h.tasks.remove(&slot)));
        });
        self.tasks.insert(key, task);
    }

    fn drop_slot(&mut self, key: &str, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.tasks.remove(key);
        if let Some(old) = self.frames.remove(key) {
            drop_retired_image(old, window, cx);
        }
    }

    fn evict_all(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.engine.evict_all();
        self.release_frames(window, cx);
    }

    fn release_frames(&mut self, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        let had_active = !self.tasks.is_empty() || !self.frames.is_empty();
        self.cancel_notify_coalesce();
        self.tasks.clear();
        for (_, old) in self.frames.drain() {
            drop_retired_image(old, window.as_deref_mut(), cx);
        }
        if had_active {
            cx.notify();
            cx.defer(flush_art_store_notify);
        }
    }

    fn set_paused(
        &mut self,
        reason: BackdropPauseReason,
        paused: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if paused {
            self.engine.set_paused(reason, true);
            self.release_frames(window, cx);
        } else {
            for k in self.engine.set_paused(reason, false) {
                self.spawn_slot(k, cx);
            }
        }
    }
}

#[cfg(test)]
#[path = "animated_backdrop_tests.rs"]
mod tests;

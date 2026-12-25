use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Global, ObjectFit, Pixels,
    RenderImage as Img, Task,
};
use irori_core::settings::AnimatedArtworkMode;
pub use irori_packs::animated_backdrop::{BackdropOwner, BackdropPauseReason};
use irori_services_media_tuning::animated_art::{
    AnimatedArtEngine, SlotRequest, probe_animated_art, url_could_be_animated,
};
use irori_ui_kit::components::animated_frame_overlay;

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
        old.into_iter().for_each(|o| cx.drop_image(o, None));
        cx.notify();
    }
}

/// Global GPUI host for optional animated game artwork backed by [`AnimatedArtEngine`].
pub struct AnimatedArtHub {
    engine: AnimatedArtEngine,
    frames: HashMap<String, Arc<Img>>,
    tasks: HashMap<String, Task<()>>,
    mode: AnimatedArtworkMode,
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
    });
    cx.set_global(HubGlobal(e));
}

fn hub(cx: &App) -> Option<Entity<AnimatedArtHub>> {
    cx.try_global::<HubGlobal>().map(|g| g.0.clone())
}

fn notify_views(cx: &mut App) {
    cx.defer(|cx| {
        if let Some(store) = crate::art::try_art_store(cx) {
            store.update(cx, |_, cx| cx.notify());
        }
    });
}

pub fn animated_art_frame(
    url: &str,
    max_size: (u32, u32),
    active: bool,
    cx: &mut App,
) -> Option<Arc<Img>> {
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
                                notify_views(cx);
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
                    h.drop_slot(&k, cx);
                }
                if !finished && (start_step || !h.tasks.contains_key(&key)) {
                    h.spawn_slot(key.clone(), cx);
                }
                h.frames.get(&key).cloned()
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

pub fn set_paused(reason: BackdropPauseReason, paused: bool, cx: &mut App) {
    if let Some(e) = hub(cx) {
        e.update(cx, |h, cx| h.set_paused(reason, paused, cx));
    }
}

pub fn sync_settings(reduced_motion: bool, mode: AnimatedArtworkMode, cx: &mut App) {
    if let Some(e) = hub(cx) {
        e.update(cx, |h, cx| {
            h.mode = mode;
            if mode == AnimatedArtworkMode::Off {
                h.evict_all(cx);
            }
            h.set_paused(
                BackdropPauseReason::ReducedMotion,
                reduced_motion || mode == AnimatedArtworkMode::Off,
                cx,
            );
        });
    }
}

pub fn evict_active_slots(cx: &mut App) {
    if let Some(e) = hub(cx) {
        e.update(cx, |h, cx| h.evict_all(cx));
    }
}

pub fn forget_urls(urls: &[String], cx: &mut App) {
    if let Some(e) = hub(cx) {
        e.update(cx, |h, cx| {
            for k in h.engine.forget_urls(urls) {
                h.drop_slot(&k, cx);
            }
        });
    }
}

pub fn clear_cache(cx: &mut App) {
    if let Some(e) = hub(cx) {
        e.update(cx, |h, cx| {
            h.evict_all(cx);
            h.engine.clear_cache();
        });
    }
}

impl AnimatedArtHub {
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
                            h.drop_slot(&slot, cx);
                            return false;
                        }
                        if let Some(old) = h
                            .frames
                            .insert(slot.clone(), Arc::new(Img::new(vec![frame])))
                        {
                            cx.drop_image(old, None);
                        }
                        cx.notify();
                        notify_views(cx);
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

    fn drop_slot(&mut self, key: &str, cx: &mut Context<Self>) {
        self.tasks.remove(key);
        if let Some(old) = self.frames.remove(key) {
            cx.drop_image(old, None);
        }
    }

    fn evict_all(&mut self, cx: &mut Context<Self>) {
        self.tasks.clear();
        self.engine.evict_all();
        for (_, old) in self.frames.drain() {
            cx.drop_image(old, None);
        }
        cx.notify();
        notify_views(cx);
    }

    fn set_paused(&mut self, reason: BackdropPauseReason, paused: bool, cx: &mut Context<Self>) {
        if paused {
            self.tasks.clear();
            self.engine.set_paused(reason, true);
            for (_, old) in self.frames.drain() {
                cx.drop_image(old, None);
            }
            cx.notify();
            notify_views(cx);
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

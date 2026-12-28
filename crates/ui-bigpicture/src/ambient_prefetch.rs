//! Big Picture owns each lookup and drops it when the viewport changes.
//! Only completed requests enter the cache. An interrupted request is not
//! evidence that a title has no trailer.

use gpui_kit::{App, Context, Task};
use irori_core::{GameId, activity::Speculation};
use irori_services::media::hls;
use irori_ui::{
    ambient_media, backend,
    state::{AbortOnDrop, run_infallible},
};
use std::collections::HashMap;
use std::time::Duration;

const MAX_URL_CACHE: usize = 256;
static PREFETCH_SEM: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

#[derive(Debug)]
enum Cached {
    NeighborMiss,
    Resolved(Option<String>),
}

struct Lookup {
    serial: u64,
    focused: bool,
    _task: Task<()>,
}

#[derive(Default)]
pub struct Trailers {
    done: HashMap<GameId, Cached>,
    pending: HashMap<GameId, Lookup>,
    serial: u64,
    warm: Option<AbortOnDrop<Option<()>>>,
}

impl Trailers {
    pub fn cancel(&mut self) {
        self.pending.clear();
        self.warm = None;
    }

    pub fn cached(&self, id: &GameId) -> Option<&str> {
        match self.done.get(id) {
            Some(Cached::Resolved(Some(url))) => Some(url),
            _ => None,
        }
    }

    fn needs_lookup(&self, id: &GameId, focused: bool) -> bool {
        match self.done.get(id) {
            Some(Cached::Resolved(_)) => false,
            Some(Cached::NeighborMiss) if !focused => false,
            _ => self
                .pending
                .get(id)
                .is_none_or(|job| focused && !job.focused),
        }
    }

    /// Keep at most one focused request and up to six adjacent playlist
    /// probes. A focused lookup supersedes a cached-link-only probe.
    pub fn sync<V: 'static>(
        &mut self,
        focus: &GameId,
        neighbors: [Option<GameId>; 6],
        width: u32,
        warm_audio: Option<bool>,
        owner: fn(&mut V) -> &mut Self,
        cx: &mut Context<V>,
    ) -> Option<String> {
        let b = backend(cx);
        let Some(budget) = b.activity.speculate().filter(|_| !b.working_offline()) else {
            self.cancel();
            return None;
        };
        self.pending.retain(|id, job| {
            if focus == id {
                job.focused
            } else {
                !job.focused && neighbors.iter().flatten().any(|g| g == id)
            }
        });
        self.warm = None;
        for id in std::iter::once(focus).chain(neighbors.iter().flatten()) {
            let focused = id == focus;
            if !self.needs_lookup(id, focused)
                || (!focused && ambient_media::resolve_preview_media(id, cx).0.is_some())
            {
                continue;
            }
            self.serial = self.serial.wrapping_add(1);
            let serial = self.serial;
            let (b, game, budget) = (b.clone(), id.clone(), budget.clone());
            let guard = budget.clone();
            let lookup = run_infallible(cx, async move {
                budget
                    .read(async {
                        let _permit = if focused {
                            None
                        } else {
                            Some(PREFETCH_SEM.acquire().await.ok()?)
                        };
                        budget.check().ok()?;
                        irori_core::activity_metrics::count(|m| &m.prefetch);
                        let url = if focused {
                            b.preview_trailer_url(&game).await
                        } else {
                            b.preview_trailer_url_cached(&game).await
                        };
                        if let Some(u) = &url {
                            budget.check().ok()?;
                            hls::prefetch_playlists(u, width).await;
                        }
                        url
                    })
                    .await
            })
            .abort_on_drop();
            let key = id.clone();
            let task = cx.spawn(async move |this, cx| {
                let result = lookup.await.flatten();
                this.update(cx, |view, cx| {
                    let state = owner(view);
                    if state.pending.get(&key).is_none_or(|p| p.serial != serial) {
                        return;
                    }
                    state.pending.remove(&key);
                    if let Some(url) = result.filter(|_| guard.valid()) {
                        let repaint = focused && url.is_some();
                        state.remember(key, focused, url);
                        if repaint {
                            cx.notify();
                        }
                    }
                })
                .ok();
            });
            self.pending.insert(
                id.clone(),
                Lookup {
                    serial,
                    focused,
                    _task: task,
                },
            );
        }
        if let Some(audio) = warm_audio {
            let [a, b, ..] = &neighbors;
            let urls = [a, b].map(|id| self.cached(id.as_ref()?).map(str::to_owned));
            self.warm_neighbors(urls, width, audio, budget, cx);
        }
        self.cached(focus).map(str::to_owned)
    }

    fn remember(&mut self, id: GameId, focused: bool, url: Option<String>) {
        if self.done.len() >= MAX_URL_CACHE {
            self.done.clear();
        }
        let entry = if !focused && url.is_none() {
            Cached::NeighborMiss
        } else {
            Cached::Resolved(url)
        };
        self.done.insert(id, entry);
    }

    fn warm_neighbors(
        &mut self,
        urls: [Option<String>; 2],
        width: u32,
        want_audio: bool,
        budget: Speculation,
        cx: &App,
    ) {
        if urls.iter().all(Option::is_none) {
            return;
        }
        self.warm = Some(
            run_infallible(cx, async move {
                let _result = budget
                    .read(async {
                        for url in urls.into_iter().flatten() {
                            if !budget.valid() {
                                break;
                            }
                            irori_core::activity_metrics::count(|c| &c.prefetch);
                            hls::warm_preview(&url, width, Duration::from_secs(6), want_audio)
                                .await;
                        }
                    })
                    .await;
            })
            .abort_on_drop(),
        );
    }
}

#[cfg(test)]
#[path = "ambient_prefetch_tests.rs"]
mod tests;

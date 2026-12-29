//! One pending entry per new game, independent of filesystem burst length.
//! Manual requests use the coordinator directly and never queue behind us.
use super::*;
use std::collections::HashSet;
use tokio::sync::Notify;

#[derive(Default)]
pub(super) struct Pending {
    pub(super) ids: Mutex<HashSet<GameId>>,
    wake: Notify,
}

impl Backend {
    pub(crate) fn wake_pending_artwork(&self) {
        let pending = &self.artwork_fill.automatic;
        if !pending.ids.lock().is_empty() {
            pending.wake.notify_one();
        }
    }

    pub(super) fn defer_artwork(&self, ids: impl IntoIterator<Item = GameId>) {
        let pending = &self.artwork_fill.automatic;
        let library = self.library();
        {
            let mut queued = pending.ids.lock();
            queued.extend(ids);
            if queued.len() > library.games.len() {
                queued.retain(|id| library.get(id).is_some());
            }
        }
        pending.wake.notify_one();
    }

    pub(crate) fn enqueue_auto_artwork_fill(&self, new_keys: Vec<String>) {
        if new_keys.is_empty() || !self.settings.app().auto_fill_artwork || self.isolated {
            return;
        }
        self.defer_artwork(new_keys.into_iter().filter_map(|key| {
            let (runner, app) = key.split_once(':')?;
            Some(GameId::new(Runner::from_id(runner)?, app))
        }));
    }

    pub(crate) fn spawn_auto_artwork_worker(&self) {
        let b = self.clone();
        self.spawn(async move {
            let pending = &b.artwork_fill.automatic;
            loop {
                pending.wake.notified().await;
                if pending.ids.lock().is_empty() {
                    continue;
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
                b.activity.wait_maintenance().await;
                if !b.is_online() {
                    continue;
                }
                // Completion of a manual operation, applying or discarding
                // a review, and reconnection all signal the same mailbox.
                {
                    let guard = b.artwork_fill.inner.lock();
                    if guard.applying
                        || guard.pending.is_some()
                        || matches!(guard.state, ArtworkFillState::Running { .. })
                    {
                        continue;
                    }
                }
                let mut ids = std::mem::take(&mut *pending.ids.lock());
                if !b.settings.app().auto_fill_artwork {
                    continue;
                }
                let library = b.library();
                ids.retain(|id| library.get(id).is_some() && !b.skip_media(&id.key()));
                drop(library);
                if !ids.is_empty() {
                    b.run_coordinated_artwork_fill(
                        ids.into_iter().collect(),
                        ArtworkFillKind::AutoNewGames,
                        false,
                        false,
                    )
                    .await;
                }
            }
        });
    }
}

//! A single local snapshot for the desktop page and all Big Screen dialogs.
//! Pin changes are independent of the read-only favorite flags supplied by stores.

use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, Global, Subscription};
use irori_core::{Notice, NoticeLevel};
use irori_services_discover::friend_favorites::{FriendFavorites, FriendPin};
use irori_ui::state::{AppState, enqueue_blocking};

use super::{FriendsDialog, activity::Key};

struct Handle(Entity<Cache>);
impl Global for Handle {}

/// The file is loaded only when Friends first opens. While loading, or on a
/// read error, mutations stay disabled to protect the existing file.
#[derive(Default)]
struct Cache {
    current: Option<Arc<FriendFavorites>>,
    saved: Option<Arc<FriendFavorites>>,
    persistent: bool,
}

fn report_failure(cx: &App) {
    irori_ui::backend(cx).bus.notice(Notice::new(
        NoticeLevel::Error,
        irori_ui::i18n::t("manage.friends.pins_failed").to_string(),
    ));
}

impl Cache {
    fn shared(cx: &mut App) -> Entity<Self> {
        if let Some(handle) = cx.try_global::<Handle>() {
            return handle.0.clone();
        }
        let persistent = !cfg!(test) && cx.try_global::<AppState>().is_some();
        let cache = cx.new(|cx: &mut Context<Self>| {
            if !persistent {
                return Self {
                    current: Some(Arc::default()),
                    ..Default::default()
                };
            }
            let load = irori_ui::backend(cx).spawn_blocking(FriendFavorites::load);
            cx.spawn(async move |cache, cx| {
                let loaded = load.await;
                cache
                    .update(cx, |cache, cx| {
                        if let Ok(Ok(pins)) = loaded {
                            let pins = Arc::new(pins);
                            cache.saved = Some(pins.clone());
                            cache.current = Some(pins);
                            cx.notify();
                        } else {
                            report_failure(cx);
                        }
                    })
                    .ok();
            })
            .detach();
            Self {
                persistent,
                ..Default::default()
            }
        });
        cx.set_global(Handle(cache.clone()));
        cache
    }

    fn toggle(&mut self, pin: FriendPin, cx: &mut Context<Self>) {
        let Some(pins) = self.current.as_mut() else {
            return;
        };
        if !Arc::make_mut(pins).toggle(pin) {
            return;
        }
        cx.notify();
        if !self.persistent {
            return;
        }
        // The serialized mutation queue outlives an individual page. Rapid
        // pin/unpin clicks cannot reach disk in the opposite order.
        let snapshot = pins.clone();
        let to_write = snapshot.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        enqueue_blocking(cx, move |_| {
            if tx.send(to_write.save().is_ok()).is_err() {
                tracing::debug!("friends cache closed while saving pins");
            }
        });
        cx.spawn(async move |cache, cx| {
            let saved = rx.await.unwrap_or(false);
            cache
                .update(cx, |cache, cx| {
                    if saved {
                        cache.saved = Some(snapshot);
                    } else if cache
                        .current
                        .as_ref()
                        .is_some_and(|pins| Arc::ptr_eq(pins, &snapshot))
                    {
                        cache.current = cache.saved.clone();
                        report_failure(cx);
                        cx.notify();
                    }
                })
                .ok();
        })
        .detach();
    }
}

pub(super) struct Favorites {
    model: Entity<Cache>,
    snapshot: Option<Arc<FriendFavorites>>,
    _observer: Subscription,
}

impl Favorites {
    pub(super) fn read(cx: &mut Context<FriendsDialog>) -> Self {
        let model = Cache::shared(cx);
        let snapshot = model.read(cx).current.clone();
        let observer = cx.observe(&model, |view, model, cx| {
            let snapshot = model.read(cx).current.clone();
            if let (Some(current), Some(next)) = (&view.favorites.snapshot, &snapshot)
                && Arc::ptr_eq(current, next)
            {
                return;
            }
            view.favorites.snapshot = snapshot;
            view.rebuild(cx);
            cx.notify();
        });
        Self {
            model,
            snapshot,
            _observer: observer,
        }
    }
}

impl FriendsDialog {
    fn pin_for(&self, key: &Key) -> Option<FriendPin> {
        match key {
            Key::Steam(id) => FriendPin::steam(self.owners.steam?.0, *id),
            Key::Xbox(xuid) => FriendPin::xbox(&self.owners.xbox.as_ref()?.0, xuid),
            Key::Battle(id) => FriendPin::battle_net(&self.owners.battlenet.as_ref()?.0, *id),
            Key::Group(_) | Key::Offline(_) => None,
        }
    }

    pub(super) fn is_favorite(&self, key: &Key) -> bool {
        self.favorites
            .snapshot
            .as_ref()
            .is_some_and(|pins| self.pin_for(key).is_some_and(|pin| pins.contains(&pin)))
    }

    pub(super) fn can_favorite(&self, key: &Key) -> bool {
        self.favorites
            .snapshot
            .as_ref()
            .is_some_and(|pins| self.pin_for(key).is_some_and(|pin| pins.can_toggle(&pin)))
    }

    pub(super) fn toggle_favorite(&mut self, key: &Key, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) || !self.activity.rows.iter().any(|row| &row.key == key) {
            return;
        }
        let Some(pin) = self.pin_for(key) else {
            return;
        };
        self.favorites
            .model
            .update(cx, |cache, cx| cache.toggle(pin, cx));
        self.favorites.snapshot = self.favorites.model.read(cx).current.clone();
        self.rebuild(cx);
        cx.notify();
    }
}

//! One opt-in metadata watcher for the signed-in desktop session, including tray mode.
//! No message bodies, credentials, or per-contact processes live here.
use super::{Desktop, Identity, refresh, steam_store};
use gpui_kit::{App, Task};
use irori_ui::{models, store_ports::steam::UnreadSession};
use std::{collections::HashMap, time::Duration};

#[derive(Default)]
struct Counter {
    last: u64,
    remote: u32,
    live_pending: bool,
    count: usize,
}

#[derive(Default)]
pub(in crate::friends) struct Inbox {
    owner: Option<Identity>,
    counters: HashMap<u64, Counter>,
    initialized: bool,
    pub(in crate::friends) notifications: bool,
    pub(in crate::friends) failed: bool,
    task: Option<Task<()>>,
}

impl Inbox {
    pub(in crate::friends) fn watching(&self) -> bool {
        self.task.is_some()
    }
    pub(super) fn reset_if_changed(&mut self, owner: Option<Identity>) {
        if self.owner != owner {
            *self = Self {
                owner,
                ..Default::default()
            };
        }
    }
    pub(super) fn count(&self, id: u64) -> usize {
        self.counters.get(&id).map_or(0, |c| c.count)
    }
    pub(super) fn total(&self) -> usize {
        self.counters
            .values()
            .map(|c| c.count)
            .sum::<usize>()
            .min(99)
    }
    pub(super) fn seen(&mut self, id: u64) {
        if let Some(c) = self.counters.get_mut(&id) {
            c.count = 0;
        }
    }
    pub(super) fn live(&mut self, id: u64, stamp: u64, visible: bool) {
        let c = self.counters.entry(id).or_default();
        c.last = c.last.max(stamp);
        c.live_pending = true;
        c.count = if visible { 0 } else { (c.count + 1).min(99) };
    }

    // The first snapshot populates badges silently. A local read does not
    // acknowledge messages on Steam or reappear on an unchanged snapshot.
    fn merge(&mut self, rows: Vec<UnreadSession>) -> bool {
        let mut changed = false;
        let mut previous = std::mem::take(&mut self.counters);
        for row in rows {
            let id = row.friend;
            let mut c = previous.remove(&id).unwrap_or_default();
            let stamp = u64::from(row.timestamp);
            if stamp < c.last {
                self.counters.insert(id, c);
                continue;
            }
            if stamp > c.last {
                let delta = if c.remote == 0 {
                    row.count
                } else {
                    row.count.saturating_sub(c.remote).max(1)
                };
                c.count = (c.count + delta as usize).min(row.count as usize).min(99);
                changed = true;
                c.last = stamp;
            } else if stamp == c.last && !c.live_pending && c.remote != 0 && row.count > c.remote {
                c.count = (c.count + (row.count - c.remote) as usize).min(99);
                changed = true;
            }
            c.live_pending = false;
            c.remote = row.count;
            c.count = c.count.min(row.count as usize);
            self.counters.insert(id, c);
        }
        // A request already in flight can predate a live message.
        for (id, mut c) in previous {
            if c.live_pending {
                c.live_pending = false;
                self.counters.insert(id, c);
            }
        }
        let notify = self.initialized && changed && self.notifications;
        self.initialized = true;
        notify
    }
}

pub(in crate::friends) fn state(cx: &App) -> Option<&Inbox> {
    cx.try_global::<Desktop>().map(|d| &d.inbox)
}

pub(in crate::friends) fn toggle(owner: Identity, background: bool, cx: &mut App) {
    let Some(store) = steam_store(cx) else { return };
    if store.friends_identity() != Some(owner) || models::working_offline(cx) {
        return;
    }
    let inbox = &mut cx.global_mut::<Desktop>().inbox;
    inbox.reset_if_changed(Some(owner));
    if !background {
        inbox.notifications = !inbox.notifications;
    } else if inbox.watching() {
        inbox.task = None;
        inbox.failed = false;
        inbox.counters.clear();
        inbox.initialized = false;
    } else {
        let task = cx.spawn(async move |cx| {
            let mut seconds = 45;
            loop {
                let store = store.clone();
                let result = cx
                    .update(|cx| {
                        irori_ui::run(cx, async move { store.unread_sessions(owner).await })
                    })
                    .await;
                let keep = cx.update(|cx| {
                    let current = steam_store(cx)
                        .and_then(|s| s.friends_identity())
                        .filter(|_| !models::working_offline(cx));
                    let inbox = &mut cx.global_mut::<Desktop>().inbox;
                    if current != Some(owner) || inbox.owner != Some(owner) {
                        inbox.reset_if_changed(current);
                        refresh(cx);
                        return false;
                    }
                    inbox.failed = result.is_err();
                    if let Ok(rows) = result {
                        seconds = 45;
                        if inbox.merge(rows) {
                            notify(inbox.total(), cx);
                        }
                    } else {
                        seconds = (seconds * 2).min(600);
                    }
                    refresh(cx);
                    true
                });
                if !keep {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_secs(seconds))
                    .await;
            }
        });
        cx.global_mut::<Desktop>().inbox.task = Some(task);
    }
    refresh(cx);
}

pub(super) fn notify(count: usize, cx: &mut App) {
    if count > 0 {
        irori_ui::system_notify::friends(
            irori_ui::i18n::t_args("manage.friends.chat.new", &[("count", &count.to_string())]),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(friend: u64, timestamp: u32, count: u32) -> UnreadSession {
        UnreadSession {
            friend,
            timestamp,
            count,
        }
    }
    #[test]
    fn independent_badges_silent_baseline_and_sign_out() {
        let mut inbox = Inbox::default();
        inbox.reset_if_changed(Some((1, 2)));
        assert!(!inbox.watching() && !inbox.notifications);
        inbox.notifications = true;
        assert!(!inbox.merge(vec![row(2, 10, 3), row(3, 10, 1)]));
        assert_eq!(inbox.total(), 4);
        inbox.seen(2);
        assert!(!inbox.merge(vec![row(2, 10, 3), row(3, 10, 1)]));
        assert_eq!(inbox.count(2), 0);
        assert!(inbox.merge(vec![row(2, 11, 4), row(3, 10, 1)]));
        assert_eq!(inbox.count(2), 1);
        assert_eq!(inbox.count(3), 1);
        inbox.live(3, 14, false);
        assert!(!inbox.merge(vec![row(2, 11, 4), row(3, 14, 2)]));
        assert_eq!(inbox.total(), 3);
        inbox.reset_if_changed(Some((1, 3)));
        assert_eq!(inbox.total(), 0);
        assert!(!inbox.notifications);
    }
}

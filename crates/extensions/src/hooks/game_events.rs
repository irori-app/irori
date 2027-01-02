//! Ordered, best-effort lifecycle notifications for extensions.
use std::{collections::VecDeque, sync::Arc, time::Duration};

use crate::{ExtHostManager, WorkerKey};
use futures::{StreamExt as _, stream};
use irori_core::{CancellationToken, GameId};
use parking_lot::Mutex;
use serde_json::{Value, json};

const MAX_PENDING: usize = 32;
const MAX_DELIVERY: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Started,
    Exited { seconds: u64, crashed: bool },
    Installed,
    Updated,
}

impl Change {
    fn name(self) -> &'static str {
        match self {
            Self::Started => "game.started",
            Self::Exited { .. } => "game.exited",
            Self::Installed => "game.installed",
            Self::Updated => "game.updated",
        }
    }

    fn input(self, id: &GameId) -> Value {
        let mut body =
            json!({"key": id.key(), "app_name": id.app_name.as_ref(), "runner": id.runner.id()});
        if let Self::Exited { seconds, crashed } = self {
            body["seconds"] = seconds.into();
            body["crashed"] = crashed.into();
        }
        body
    }
}

struct Queued {
    id: GameId,
    change: Change,
    targets: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Inbox {
    pending: VecDeque<Queued>,
    draining: bool,
}

impl Inbox {
    fn push(&mut self, event: Queued) -> bool {
        if self.pending.len() >= MAX_PENDING {
            tracing::warn!("extension lifecycle queue is full, dropping notification");
            return false;
        }
        self.pending.push_back(event);
        !std::mem::replace(&mut self.draining, true)
    }
    fn pop(&mut self) -> Option<Queued> {
        let next = self.pending.pop_front();
        if next.is_none() {
            self.draining = false;
        }
        next
    }
}

pub fn enqueue(
    host: &Arc<ExtHostManager>,
    id: &GameId,
    change: Change,
    inbox: impl FnOnce() -> Arc<Mutex<Inbox>>,
    visible: impl Fn(&GameId) -> bool + Send + 'static,
) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
    let targets = host.game_event_subscribers(change.name());
    if targets.is_empty() || !visible(id) {
        return None;
    }
    let inbox = inbox();
    let pushed = inbox.lock().push(Queued {
        id: id.clone(),
        change,
        targets,
    });
    pushed.then(|| pump(host.clone(), inbox, visible))
}

async fn pump(
    host: Arc<ExtHostManager>,
    inbox: Arc<Mutex<Inbox>>,
    visible: impl Fn(&GameId) -> bool + Send + 'static,
) {
    loop {
        let next = inbox.lock().pop();
        let Some(event) = next else { return };
        if !visible(&event.id) {
            continue;
        }
        let hook = event.change.name();
        let (live, payload, cancel) = (
            host.game_event_subscribers(hook),
            event.change.input(&event.id),
            CancellationToken::new(),
        );
        let deliver = stream::iter(
            event
                .targets
                .into_iter()
                .filter(|t| live.binary_search(t).is_ok()),
        )
        .for_each_concurrent(4, |(id, _)| {
            let (token, body, host) = (cancel.child_token(), payload.clone(), host.clone());
            async move {
                let key = WorkerKey::default_slot(&id);
                if host
                    .invoke_hook_for_slot(&key, hook, body, None, Some(1500), token)
                    .await
                    .is_err()
                {
                    tracing::debug!(ext_id = %id, hook, "game notification failed");
                }
            }
        });
        if tokio::time::timeout(MAX_DELIVERY, deliver).await.is_err() {
            cancel.cancel();
            tracing::warn!(hook, "extension notification timed out");
        }
    }
}

#[cfg(test)]
#[path = "game_events_tests.rs"]
mod tests;

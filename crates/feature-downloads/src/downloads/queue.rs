//! Presentation of the download queue: which item is current, the waiting
//! items with their reorder targets, and the finished history. Pure data so it
//! is derived once per queue or library change, not per frame.

use std::sync::Arc;

use gpui_kit::SharedString;
use irori_core::{GameId, GameInfo, Runner};
use irori_services::{DownloadItem, DownloadKind, DownloadQueueSnapshot, DownloadState};
use irori_ui::i18n::t;

/// The download being worked on (running, or paused with the queue).
#[derive(Debug, Clone)]
pub(crate) struct CurrentRow {
    pub item: DownloadItem,
    pub game: Arc<GameInfo>,
    /// The queue is paused and this item waits to resume.
    pub paused: bool,
}

/// One waiting item.
#[derive(Debug, Clone)]
pub(crate) struct QueueRow {
    pub item: DownloadItem,
    pub game: Arc<GameInfo>,
    /// Zero-based position among the waiting items.
    pub waiting_ix: usize,
    pub is_first: bool,
    pub is_last: bool,
}

/// One finished item.
#[derive(Debug, Clone)]
pub(crate) struct HistoryRow {
    pub item: DownloadItem,
    pub game: Arc<GameInfo>,
}

impl HistoryRow {
    /// Failed and canceled downloads can be started again.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self.item.state,
            DownloadState::Failed | DownloadState::Canceled
        )
    }

    /// A finished download whose game is installed now can be played from
    /// its row. The library's entry decides, so a game uninstalled since
    /// offers no Play.
    pub fn is_playable(&self) -> bool {
        self.item.state == DownloadState::Done && self.game.is_installed
    }
}

/// Which finished downloads the completed/history list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HistoryFilter {
    #[default]
    All,
    /// Store installs and updates.
    Store,
    /// Direct links and BitTorrent downloads.
    Links,
}

impl HistoryFilter {
    /// Every choice, in the order the page offers them.
    pub const ALL: [HistoryFilter; 3] = [
        HistoryFilter::All,
        HistoryFilter::Store,
        HistoryFilter::Links,
    ];

    pub fn includes_store(self) -> bool {
        matches!(self, HistoryFilter::All | HistoryFilter::Store)
    }

    pub fn includes_links(self) -> bool {
        matches!(self, HistoryFilter::All | HistoryFilter::Links)
    }

    pub fn label(self) -> SharedString {
        match self {
            HistoryFilter::All => t("manage.downloads.history.filter.all"),
            HistoryFilter::Store => t("manage.downloads.history.filter.store"),
            HistoryFilter::Links => t("manage.downloads.history.filter.links"),
        }
    }
}

/// Everything the downloads page renders about the queue.
#[derive(Debug, Clone, Default)]
pub(crate) struct QueuePresentation {
    /// Featured store download shown in the spotlight hero card (one of
    /// `running`, or the paused head when nothing runs).
    pub current: Option<CurrentRow>,
    /// Every currently running store download in queue order.
    pub running: Vec<CurrentRow>,
    pub waiting: Vec<QueueRow>,
    pub history: Vec<HistoryRow>,
    pub paused: bool,
    /// Added to a waiting position to get the backend's reorder index: when no
    /// downloads run and a paused head occupies `current`, waiting rows start
    /// after index 0.
    index_offset: usize,
}

/// Direction of a one-step move in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Up,
    Down,
}

impl QueuePresentation {
    /// Derive the presentation from a queue snapshot.
    #[cfg(test)]
    pub fn build(
        snapshot: &DownloadQueueSnapshot,
        lookup: impl Fn(&GameId) -> Option<Arc<GameInfo>>,
    ) -> Self {
        Self::build_with_featured(snapshot, None, lookup)
    }

    /// Derive the presentation from a queue snapshot, spotlighting `featured`
    /// when it is among the currently running downloads.
    pub fn build_with_featured(
        snapshot: &DownloadQueueSnapshot,
        featured: Option<&GameId>,
        lookup: impl Fn(&GameId) -> Option<Arc<GameInfo>>,
    ) -> Self {
        let game_of = |item: &DownloadItem| {
            lookup(&item.id).unwrap_or_else(|| placeholder_game(&item.id, &item.title))
        };
        let running: Vec<CurrentRow> = snapshot
            .active
            .iter()
            .filter(|i| i.state == DownloadState::Running)
            .map(|item| CurrentRow {
                item: item.clone(),
                game: game_of(item),
                paused: snapshot.paused,
            })
            .collect();
        let current = if !running.is_empty() {
            featured
                .and_then(|id| running.iter().find(|r| &r.item.id == id))
                .or_else(|| running.first())
                .cloned()
        } else {
            snapshot.current().map(|item| CurrentRow {
                item: item.clone(),
                game: game_of(item),
                paused: item.state == DownloadState::Paused || snapshot.paused,
            })
        };
        let paused_head_id = running
            .is_empty()
            .then(|| current.as_ref().map(|c| c.item.id.clone()))
            .flatten();
        let waiting_items: Vec<&DownloadItem> = snapshot
            .active
            .iter()
            .filter(|i| i.state != DownloadState::Running && Some(&i.id) != paused_head_id.as_ref())
            .collect();
        let count = waiting_items.len();
        let waiting = waiting_items
            .into_iter()
            .enumerate()
            .map(|(ix, item)| QueueRow {
                item: item.clone(),
                game: game_of(item),
                waiting_ix: ix,
                is_first: ix == 0,
                is_last: ix + 1 == count,
            })
            .collect();
        let history = snapshot
            .finished
            .iter()
            .map(|item| HistoryRow {
                item: item.clone(),
                game: game_of(item),
            })
            .collect();
        let index_offset = usize::from(paused_head_id.is_some());
        Self {
            current,
            running,
            waiting,
            history,
            paused: snapshot.is_all_paused(),
            index_offset,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.current.is_none()
            && self.running.is_empty()
            && self.waiting.is_empty()
            && self.history.is_empty()
    }

    pub fn total_active(&self) -> usize {
        if !self.running.is_empty() {
            self.running.len() + self.waiting.len()
        } else {
            usize::from(self.current.is_some()) + self.waiting.len()
        }
    }

    /// The store history rows `filter` keeps, most recent first.
    pub fn history_in(&self, filter: HistoryFilter) -> impl Iterator<Item = &HistoryRow> {
        self.history.iter().filter(move |_| filter.includes_store())
    }

    pub fn has_active(&self) -> bool {
        self.current.is_some() || !self.running.is_empty() || !self.waiting.is_empty()
    }

    /// Backend reorder index that moves `id` one step, or `None` when it is
    /// already at that end of the queue or not waiting.
    pub fn step_target(&self, id: &GameId, step: Step) -> Option<usize> {
        let row = self.waiting.iter().find(|r| &r.item.id == id)?;
        let target = match step {
            Step::Up => row.waiting_ix.checked_sub(1)?,
            Step::Down => {
                let next = row.waiting_ix + 1;
                (next < self.waiting.len()).then_some(next)?
            }
        };
        Some(target + self.index_offset)
    }

    /// Backend reorder index that puts `dragged` where `onto` is now, or `None`
    /// when either is not waiting or they are the same item.
    pub fn drop_target(&self, dragged: &GameId, onto: &GameId) -> Option<usize> {
        if dragged == onto {
            return None;
        }
        self.waiting.iter().find(|r| &r.item.id == dragged)?;
        let target = self.waiting.iter().find(|r| &r.item.id == onto)?;
        Some(target.waiting_ix + self.index_offset)
    }

    /// Backend reorder index that restores an item to waiting position `ix`.
    pub fn restore_index(&self, waiting_ix: usize) -> usize {
        waiting_ix + self.index_offset
    }
}

/// When the waiting downloads start and the queue is done, in seconds from
/// now, at the rate the current download has averaged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Estimates {
    /// Seconds the current download still needs.
    pub current: Option<u64>,
    /// Per waiting row, in order: when it starts, while the size of every
    /// download before it is known.
    pub starts: Vec<Option<u64>>,
    /// When everything is done, when every size is known.
    pub done: Option<u64>,
}

/// Seconds the running download still needs at `rate` (bytes per second):
/// from the bytes left when the store tells them, else the store's own
/// estimate.
pub(crate) fn current_left(
    progress: Option<irori_core::InstallProgress>,
    rate: Option<u64>,
) -> Option<u64> {
    let p = progress?;
    let by_bytes = match (p.bytes_total, p.bytes_done, rate.filter(|r| *r > 0)) {
        (Some(total), Some(done), Some(rate)) if total > 0 => {
            Some(total.saturating_sub(done).div_ceil(rate))
        }
        _ => None,
    };
    by_bytes.or(p.eta_secs)
}

/// Chain estimates across `slots` concurrent download lanes: each waiting item
/// starts on whichever active lane finishes first, and takes `size / per_slot_rate`.
pub(crate) fn estimate_multi(
    featured_left: Option<u64>,
    running_left: &[Option<u64>],
    waiting: &[u64],
    total_rate: Option<u64>,
    slots: usize,
) -> Estimates {
    let lanes_n = slots.max(1).min(running_left.len().max(1));
    if lanes_n <= 1 {
        return estimate(featured_left, waiting, total_rate);
    }
    let known: Vec<u64> = running_left.iter().copied().flatten().collect();
    if known.len() < running_left.len() {
        return Estimates {
            current: featured_left,
            starts: vec![None; waiting.len()],
            done: None,
        };
    }
    let mut lanes = known;
    let per_slot_rate = total_rate
        .filter(|&r| r > 0)
        .map(|r| (r / lanes.len() as u64).max(1));
    let mut starts = Vec::with_capacity(waiting.len());
    let mut unknown_hit = false;
    for &size in waiting {
        if unknown_hit {
            starts.push(None);
            continue;
        }
        let Some((min_ix, &earliest)) = lanes.iter().enumerate().min_by_key(|&(_, v)| *v) else {
            starts.push(None);
            unknown_hit = true;
            continue;
        };
        starts.push(Some(earliest));
        match per_slot_rate {
            Some(rate) if size > 0 => lanes[min_ix] = earliest.saturating_add(size.div_ceil(rate)),
            _ => unknown_hit = true,
        }
    }
    let done = (!unknown_hit).then(|| lanes.into_iter().max()).flatten();
    Estimates {
        current: featured_left,
        starts,
        done,
    }
}

/// Chain the estimates: each waiting download starts when the one before it
/// is done, and needs its size over `rate`. An update's size is told only
/// once it runs (`0` here), so from the first unknown size on nothing more is
/// promised.
pub(crate) fn estimate(current: Option<u64>, waiting: &[u64], rate: Option<u64>) -> Estimates {
    let rate = rate.filter(|r| *r > 0);
    let mut at = current;
    let starts = waiting
        .iter()
        .map(|size| {
            let start = at;
            at = match (at, rate) {
                (Some(at), Some(rate)) if *size > 0 => Some(at + size.div_ceil(rate)),
                _ => None,
            };
            start
        })
        .collect();
    Estimates {
        current,
        starts,
        done: at,
    }
}

/// "Install" / "Update".
pub(crate) fn kind_label(kind: &DownloadKind) -> SharedString {
    match kind {
        DownloadKind::Install(_) => t("manage.downloads.kind.install"),
        DownloadKind::Update(_) => t("manage.downloads.kind.update"),
    }
}

/// Store name for a download row; manually added apps read "Other".
pub(crate) fn store_label(runner: Runner) -> SharedString {
    match runner {
        Runner::Sideload => t("manage.downloads.store_other"),
        r => SharedString::from(r.store_name()),
    }
}

/// Library entry stand-in for queue items whose game is not in the library.
pub(crate) fn placeholder_game(id: &GameId, title: &str) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(id.runner.clone()),
            app_name: id.app_name.to_string(),
            title: if title.is_empty() {
                id.app_name.to_string()
            } else {
                title.to_string()
            },
            ..Default::default()
        }
        .finalize(),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use irori_core::{InstallRequest, UpdateRequest};

    pub(crate) fn item(runner: Runner, app: &str, state: DownloadState) -> DownloadItem {
        DownloadItem {
            id: GameId::new(runner, app),
            title: app.to_uppercase(),
            kind: DownloadKind::Install(InstallRequest::default()),
            state,
            user_paused: false,
            added_at: 100,
            started_at: None,
            finished_at: None,
            download_size: 0,
            error: None,
            progress: None,
        }
    }

    fn known(id: &GameId) -> Option<Arc<GameInfo>> {
        (id.runner != Runner::Zoom).then(|| {
            Arc::new(GameInfo {
                runner: Some(id.runner.clone()),
                app_name: id.app_name.to_string(),
                title: format!("Known {}", id.app_name),
                ..Default::default()
            })
        })
    }

    fn id(runner: Runner, app: &str) -> GameId {
        GameId::new(runner, app)
    }

    #[test]
    fn running_item_is_current_and_pinned() {
        let snap = DownloadQueueSnapshot {
            view: irori_services::DownloadQueueView {
                active: vec![
                    item(Runner::Gog, "a", DownloadState::Running),
                    item(Runner::Zoom, "b", DownloadState::Queued),
                    item(Runner::Sideload, "c", DownloadState::Queued),
                ],
                finished: vec![],
                paused: false,
            },
            ..Default::default()
        };
        let p = QueuePresentation::build(&snap, known);
        let current = p.current.as_ref().unwrap();
        assert_eq!(current.item.id, id(Runner::Gog, "a"));
        assert!(!current.paused);
        assert_eq!(p.waiting.len(), 2);
        assert!(p.waiting[0].is_first && !p.waiting[0].is_last);
        assert!(p.waiting[1].is_last);
        // Items of every store are shown; unknown games keep their queued title.
        assert_eq!(p.waiting[0].game.title, "B");
        assert_eq!(p.waiting[1].game.title, "Known c");
        // The backend skips the running item itself, so positions map 1:1.
        assert_eq!(p.step_target(&id(Runner::Zoom, "b"), Step::Down), Some(1));
        assert_eq!(p.step_target(&id(Runner::Zoom, "b"), Step::Up), None);
        assert_eq!(p.step_target(&id(Runner::Sideload, "c"), Step::Up), Some(0));
        assert_eq!(p.step_target(&id(Runner::Sideload, "c"), Step::Down), None);
        assert_eq!(p.step_target(&id(Runner::Gog, "a"), Step::Down), None);
    }

    #[test]
    fn paused_current_offsets_backend_index() {
        let snap = DownloadQueueSnapshot {
            view: irori_services::DownloadQueueView {
                active: vec![
                    item(Runner::Gog, "a", DownloadState::Paused),
                    item(Runner::Gog, "b", DownloadState::Queued),
                    item(Runner::Gog, "c", DownloadState::Queued),
                ],
                finished: vec![],
                paused: true,
            },
            ..Default::default()
        };
        let p = QueuePresentation::build(&snap, known);
        assert!(p.current.as_ref().unwrap().paused);
        // A paused item occupies backend index 0 and is movable there, so
        // waiting rows start at 1 to keep the paused item first.
        assert_eq!(p.step_target(&id(Runner::Gog, "c"), Step::Up), Some(1));
        assert_eq!(p.step_target(&id(Runner::Gog, "b"), Step::Down), Some(2));
        assert_eq!(
            p.drop_target(&id(Runner::Gog, "c"), &id(Runner::Gog, "b")),
            Some(1)
        );
        assert_eq!(p.restore_index(0), 1);
    }

    #[test]
    fn queue_without_current_and_drag_targets() {
        let snap = DownloadQueueSnapshot {
            view: irori_services::DownloadQueueView {
                active: vec![
                    item(Runner::Gog, "a", DownloadState::Queued),
                    item(Runner::Nile, "b", DownloadState::Queued),
                    item(Runner::Legendary, "c", DownloadState::Queued),
                ],
                finished: vec![],
                paused: true,
            },
            ..Default::default()
        };
        let p = QueuePresentation::build(&snap, known);
        assert!(p.current.is_none());
        assert_eq!(p.waiting.len(), 3);
        assert_eq!(
            p.drop_target(&id(Runner::Legendary, "c"), &id(Runner::Gog, "a")),
            Some(0)
        );
        assert_eq!(
            p.drop_target(&id(Runner::Gog, "a"), &id(Runner::Legendary, "c")),
            Some(2)
        );
        assert_eq!(
            p.drop_target(&id(Runner::Gog, "a"), &id(Runner::Gog, "a")),
            None
        );
        assert_eq!(
            p.drop_target(&id(Runner::Zoom, "x"), &id(Runner::Gog, "a")),
            None
        );
        assert!(p.has_active());
    }

    #[test]
    fn history_rows_and_retry() {
        crate::i18n::register();
        let mut failed = item(Runner::Zoom, "f", DownloadState::Failed);
        failed.error = Some("disk full".into());
        let mut update = item(Runner::Gog, "u", DownloadState::Done);
        update.kind = DownloadKind::Update(UpdateRequest::default());
        let snap = DownloadQueueSnapshot {
            view: irori_services::DownloadQueueView {
                active: vec![],
                finished: vec![
                    failed,
                    update,
                    item(Runner::Gog, "c", DownloadState::Canceled),
                ],
                paused: false,
            },
            ..Default::default()
        };
        let p = QueuePresentation::build(&snap, known);
        assert!(!p.has_active());
        assert!(!p.is_empty());
        assert_eq!(p.history.len(), 3);
        assert!(p.history[0].is_retryable());
        assert!(!p.history[1].is_retryable());
        assert!(p.history[2].is_retryable());
        assert_eq!(kind_label(&p.history[1].item.kind), "Update");
        assert_eq!(store_label(Runner::Sideload), "Other");
        assert_eq!(store_label(Runner::Nile), "Amazon Games");
    }

    #[test]
    fn estimates_chain_through_known_sizes() {
        // 100 bytes a second; the current download has 50 s left.
        let e = estimate(Some(50), &[1_000, 2_000, 0, 500], Some(100));
        assert_eq!(e.current, Some(50));
        assert_eq!(e.starts, vec![Some(50), Some(60), Some(80), None]);
        assert_eq!(e.done, None, "an update of unknown size hides the end");
        let e = estimate(Some(50), &[1_000], Some(100));
        assert_eq!(e.done, Some(60));
        // Without a rate only the current download's own estimate stands.
        let e = estimate(Some(50), &[1_000, 1_000], None);
        assert_eq!(e.starts, vec![Some(50), None]);
        assert_eq!(e.done, None);
        assert_eq!(estimate(None, &[], Some(100)).done, None);
    }

    #[test]
    fn current_download_left_from_bytes_or_store() {
        use irori_core::InstallProgress;
        let bytes = InstallProgress {
            bytes_total: Some(1_000),
            bytes_done: Some(250),
            eta_secs: Some(9),
            ..Default::default()
        };
        assert_eq!(current_left(Some(bytes), Some(100)), Some(8));
        assert_eq!(current_left(Some(bytes), None), Some(9));
        assert_eq!(current_left(None, Some(100)), None);
    }

    #[test]
    fn history_filter_and_play() {
        let installed = |id: &GameId| {
            Some(Arc::new(GameInfo {
                runner: Some(id.runner.clone()),
                app_name: id.app_name.to_string(),
                is_installed: id.app_name.as_ref() != "gone",
                ..Default::default()
            }))
        };
        let snap = DownloadQueueSnapshot {
            view: irori_services::DownloadQueueView {
                finished: vec![
                    item(Runner::Gog, "done", DownloadState::Done),
                    item(Runner::Gog, "failed", DownloadState::Failed),
                    item(Runner::Gog, "gone", DownloadState::Done),
                    item(Runner::Gog, "canceled", DownloadState::Canceled),
                ],
                ..Default::default()
            },
            ..Default::default()
        };
        let p = QueuePresentation::build(&snap, installed);
        let apps = |filter| {
            p.history_in(filter)
                .map(|r| r.item.id.app_name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(apps(HistoryFilter::All).len(), 4);
        assert_eq!(apps(HistoryFilter::Store).len(), 4);
        assert!(apps(HistoryFilter::Links).is_empty());
        let playable: Vec<_> = p
            .history
            .iter()
            .filter(|r| r.is_playable())
            .map(|r| r.item.id.app_name.to_string())
            .collect();
        // A failed download and a game uninstalled since offer no Play.
        assert_eq!(playable, ["done"]);
    }

    #[test]
    fn multi_slot_presentation_and_estimates() {
        let mut paused_c = item(Runner::Zoom, "c", DownloadState::Paused);
        paused_c.user_paused = true;
        let snap = DownloadQueueSnapshot {
            view: irori_services::DownloadQueueView {
                active: vec![
                    item(Runner::Gog, "a", DownloadState::Running),
                    item(Runner::Nile, "b", DownloadState::Running),
                    paused_c,
                    item(Runner::Legendary, "d", DownloadState::Queued),
                ],
                finished: vec![],
                paused: false,
            },
            ..Default::default()
        };
        let p = QueuePresentation::build_with_featured(&snap, Some(&id(Runner::Nile, "b")), known);
        assert_eq!(p.running.len(), 2);
        assert_eq!(p.current.as_ref().unwrap().item.id, id(Runner::Nile, "b"));
        assert_eq!(p.waiting.len(), 2);
        assert_eq!(p.waiting[0].item.id, id(Runner::Zoom, "c"));
        assert_eq!(p.waiting[1].item.id, id(Runner::Legendary, "d"));
        assert_eq!(
            p.step_target(&id(Runner::Legendary, "d"), Step::Up),
            Some(0)
        );

        // 2 lanes: slot 0 finishes in 20s, slot 1 in 60s; total rate 200 B/s (100/lane).
        let est = estimate_multi(
            Some(20),
            &[Some(20), Some(60)],
            &[1_000, 1_000],
            Some(200),
            2,
        );
        assert_eq!(est.starts, vec![Some(20), Some(30)]);
        assert_eq!(est.done, Some(60));
    }
}

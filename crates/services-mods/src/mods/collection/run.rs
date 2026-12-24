//! Live state and event-driven synchronization for an active Nexus Mods
//! collection installation ([`CollectionRun`]).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_mods::nexus::NxmLink;
use irori_mods::nexus::collections::plan::{Origin, PlanMod};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use tokio::sync::Notify;

use super::CollectionPreview;
use crate::mods::{FomodPrompt, ModProgress, fomod_waiter};

/// Where one mod of a run stands.
#[derive(Debug, Clone)]
pub enum ItemState {
    Waiting,
    Downloading,
    Installing,
    Done,
    /// Was installed already.
    Present,
    Skipped,
    Failed(String),
    /// A free account: open this mod's files page in Irori's Nexus window or browser.
    NeedsLink {
        domain: String,
        mod_id: u64,
        file_id: u64,
        page: String,
    },
    /// A mod from elsewhere: where to get it and what the author says.
    NeedsFile {
        url: Option<String>,
        instructions: String,
    },
    /// A FOMOD installer whose saved choices don't fit.
    NeedsChoice(Box<FomodPrompt>),
}

/// How a waiting Free Nexus item was supplied by the user.
pub(super) enum FreeDelivery {
    Link(NxmLink),
    Archive(PathBuf),
    AlreadyInstalled,
}

#[derive(Default)]
pub(super) struct Inner {
    pub(super) items: Vec<ItemState>,
    pub(super) deliveries: HashMap<usize, FreeDelivery>,
    pub(super) files: HashMap<usize, PathBuf>,
    pub(super) skipped: HashSet<usize>,
    pub(super) report: Option<Result<CollectionReport, String>>,
}

/// One installation of a collection, owned by the backend registry and shared
/// with any open UI view.
pub struct CollectionRun {
    pub game_id: GameId,
    pub collection_name: String,
    /// Bytes of the file being downloaded.
    pub download: ModProgress,
    pub(super) mods: Vec<PlanMod>,
    pub(super) cancel: CancellationToken,
    pub(super) inner: Mutex<Inner>,
    changed: Notify,
    version: AtomicU64,
}

/// How a run ended.
#[derive(Debug, Clone, Default)]
pub struct CollectionReport {
    pub installed: usize,
    pub present: usize,
    pub skipped: usize,
    /// Mod names and why they failed.
    pub failed: Vec<(String, String)>,
    pub cancelled: bool,
}

pub(super) static RUNS: Lazy<Mutex<Vec<Weak<CollectionRun>>>> = Lazy::new(Default::default);
pub(super) static ACTIVE_RUNS: Lazy<Mutex<HashMap<GameId, Arc<CollectionRun>>>> =
    Lazy::new(Default::default);

impl CollectionRun {
    /// A run of the collection's mods the user wants: all required ones and
    /// the optional ones named by their place in the manifest.
    pub fn new(
        game_id: GameId,
        preview: &CollectionPreview,
        optional: &HashSet<usize>,
    ) -> Arc<Self> {
        let mods: Vec<PlanMod> = preview
            .plan
            .mods
            .iter()
            .filter(|m| !m.optional || optional.contains(&m.index))
            .cloned()
            .collect();
        Self::from_mods(game_id, preview.plan.name.clone(), mods)
    }

    pub(super) fn from_mods(
        game_id: GameId,
        collection_name: String,
        mods: Vec<PlanMod>,
    ) -> Arc<Self> {
        let inner = Inner {
            items: vec![ItemState::Waiting; mods.len()],
            ..Inner::default()
        };
        Arc::new(Self {
            game_id,
            collection_name,
            download: ModProgress::default(),
            mods,
            cancel: CancellationToken::new(),
            inner: Mutex::new(inner),
            changed: Notify::new(),
            version: AtomicU64::new(0),
        })
    }

    /// Monotonic counter bumped on every item or report transition.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Wait asynchronously until the run's state changes (zero polling).
    pub async fn wait_change(&self, seen_version: u64) -> u64 {
        loop {
            let notified = self.changed.notified();
            let current = self.version.load(Ordering::Acquire);
            if current != seen_version {
                return current;
            }
            notified.await;
        }
    }

    fn signal(&self) {
        self.version.fetch_add(1, Ordering::Release);
        self.changed.notify_waiters();
    }

    /// The mods of this run, in install order.
    pub fn mods(&self) -> &[PlanMod] {
        &self.mods
    }

    pub fn items(&self) -> Vec<ItemState> {
        self.inner.lock().items.clone()
    }

    /// The state of the mod at `pos`.
    pub fn item(&self, pos: usize) -> Option<ItemState> {
        self.inner.lock().items.get(pos).cloned()
    }

    /// Final report once the run finishes, or `None` while still active.
    pub fn report(&self) -> Option<Result<CollectionReport, String>> {
        self.inner.lock().report.clone()
    }

    pub fn is_finished(&self) -> bool {
        self.inner.lock().report.is_some()
    }

    pub fn is_downloading(&self) -> bool {
        self.inner
            .lock()
            .items
            .iter()
            .any(|s| matches!(s, ItemState::Downloading))
    }

    /// How many mods are settled (installed, there already, skipped or
    /// failed) and how many the run has.
    pub fn progress(&self) -> (usize, usize) {
        let inner = self.inner.lock();
        let settled = inner
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    ItemState::Done
                        | ItemState::Present
                        | ItemState::Skipped
                        | ItemState::Failed(_)
                )
            })
            .count();
        (settled, inner.items.len())
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
        self.signal();
    }

    /// Leave out the mod at `pos` of [`CollectionRun::mods`].
    pub fn skip(&self, pos: usize) {
        self.inner.lock().skipped.insert(pos);
        self.signal();
    }

    /// The archive the user picked for a manual mod at `pos`.
    pub fn provide_file(&self, pos: usize, path: PathBuf) {
        self.inner.lock().files.insert(pos, path);
        self.signal();
    }

    pub(super) fn set(&self, pos: usize, state: ItemState) {
        if let Some(item) = self.inner.lock().items.get_mut(pos) {
            *item = state;
        }
        self.signal();
    }

    pub(super) fn set_report(&self, report: Result<CollectionReport, String>) {
        self.inner.lock().report = Some(report);
        self.signal();
    }

    /// Event-driven wait until `ready` yields a value, the mod is skipped, or
    /// the run is cancelled (then `None`).
    pub(super) async fn wait<T>(
        &self,
        pos: usize,
        ready: impl Fn(&mut Inner) -> Option<T>,
    ) -> Option<T> {
        loop {
            let notified = self.changed.notified();
            {
                let mut inner = self.inner.lock();
                if let Some(v) = ready(&mut inner) {
                    return Some(v);
                }
                if inner.skipped.contains(&pos) {
                    return None;
                }
            }
            if self.cancel.is_cancelled() {
                return None;
            }
            tokio::select! {
                () = notified => {}
                () = self.cancel.cancelled() => return None,
            }
        }
    }

    /// Wait for a pending FOMOD installer token to finish installing on disk or
    /// be cancelled, or for the user to skip/cancel this collection mod.
    pub(super) async fn wait_fomod(&self, pos: usize, token: u64) -> bool {
        let Some(waiter) = fomod_waiter(token) else {
            return true;
        };
        loop {
            let notified = self.changed.notified();
            {
                let inner = self.inner.lock();
                if inner.skipped.contains(&pos) {
                    return false;
                }
            }
            if self.cancel.is_cancelled() {
                return false;
            }
            tokio::select! {
                () = waiter.wait() => return true,
                () = notified => {}
                () = self.cancel.cancelled() => return false,
            }
        }
    }

    /// Take an `nxm://` link if this run waits for that exact file.
    pub(super) fn take_link(&self, link: &NxmLink) -> bool {
        let mut inner = self.inner.lock();
        let Some(pos) = self.mods.iter().enumerate().position(|(pos, m)| {
            matches!(inner.items.get(pos), Some(ItemState::NeedsLink { .. }))
                && matches!(&m.origin, Origin::Nexus { domain, mod_id, file_id }
                    if domain.eq_ignore_ascii_case(&link.domain)
                        && *mod_id == link.mod_id
                        && *file_id == link.file_id)
        }) else {
            return false;
        };
        inner
            .deliveries
            .insert(pos, FreeDelivery::Link(link.clone()));
        drop(inner);
        self.signal();
        true
    }

    /// Take a downloaded archive from `~/Downloads` if this run waits for that
    /// Nexus mod file.
    pub(super) fn take_archive(
        &self,
        domain: &str,
        mod_id: u64,
        file_id: u64,
        path: PathBuf,
    ) -> bool {
        let mut inner = self.inner.lock();
        let Some(pos) = self.mods.iter().enumerate().position(|(pos, m)| {
            matches!(inner.items.get(pos), Some(ItemState::NeedsLink { .. }))
                && matches!(&m.origin, Origin::Nexus { domain: d, mod_id: mid, file_id: fid }
                    if d.eq_ignore_ascii_case(domain)
                        && *mid == mod_id
                        && (*fid == file_id || file_id == 0))
        }) else {
            return false;
        };
        inner.deliveries.insert(pos, FreeDelivery::Archive(path));
        drop(inner);
        self.signal();
        true
    }

    /// Mark a waiting Free Nexus mod as already installed by the in-app Nexus
    /// companion window.
    pub(super) fn take_companion_done(&self, domain: &str, mod_id: u64) -> bool {
        let mut inner = self.inner.lock();
        let Some(pos) = self.mods.iter().enumerate().position(|(pos, m)| {
            matches!(inner.items.get(pos), Some(ItemState::NeedsLink { .. }))
                && matches!(&m.origin, Origin::Nexus { domain: d, mod_id: mid, .. }
                    if d.eq_ignore_ascii_case(domain) && *mid == mod_id)
        }) else {
            return false;
        };
        inner.deliveries.insert(pos, FreeDelivery::AlreadyInstalled);
        drop(inner);
        self.signal();
        true
    }
}

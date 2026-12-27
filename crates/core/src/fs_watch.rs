//! Shared filesystem watch hub consolidating all `notify` watchers onto a
//! single OS watcher thread.
//!
//! Callers subscribe with [`subscribe`] (or [`WatchHub::subscribe`] in isolated
//! tests), attach one or more paths via [`WatchGuard::watch`], and hold the
//! returned [`WatchGuard`] for as long as they want events. Dropping the guard
//! unregisters the subscriber and decrements each path's refcount, removing the
//! underlying OS watch once no subscriber needs it.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

pub use notify::{self, Event, EventKind, RecursiveMode};

type Callback = Arc<dyn Fn(&Event) + Send + Sync>;

#[derive(Default)]
struct PathRefCount {
    non_recursive: usize,
    recursive: usize,
}

impl PathRefCount {
    fn effective_mode(&self) -> Option<RecursiveMode> {
        if self.recursive > 0 {
            Some(RecursiveMode::Recursive)
        } else if self.non_recursive > 0 {
            Some(RecursiveMode::NonRecursive)
        } else {
            None
        }
    }

    fn inc(&mut self, mode: RecursiveMode) {
        match mode {
            RecursiveMode::Recursive => self.recursive += 1,
            RecursiveMode::NonRecursive => self.non_recursive += 1,
        }
    }

    fn dec(&mut self, mode: RecursiveMode) {
        match mode {
            RecursiveMode::Recursive => self.recursive = self.recursive.saturating_sub(1),
            RecursiveMode::NonRecursive => {
                self.non_recursive = self.non_recursive.saturating_sub(1);
            }
        }
    }
}

struct WatchedPath {
    raw: PathBuf,
    canonical: Option<PathBuf>,
    mode: RecursiveMode,
}

impl WatchedPath {
    fn new(raw: PathBuf, mode: RecursiveMode) -> Self {
        let canonical = std::fs::canonicalize(&raw).ok().filter(|c| c != &raw);
        Self {
            raw,
            canonical,
            mode,
        }
    }

    fn matches_path(&self, path: &Path) -> bool {
        matches_dir(&self.raw, self.mode, path)
            || self
                .canonical
                .as_deref()
                .is_some_and(|dir| matches_dir(dir, self.mode, path))
    }
}

fn matches_dir(dir: &Path, mode: RecursiveMode, path: &Path) -> bool {
    match mode {
        RecursiveMode::Recursive => path.starts_with(dir),
        RecursiveMode::NonRecursive => path == dir || path.parent() == Some(dir),
    }
}

struct SubscriberEntry {
    id: u64,
    paths: Vec<WatchedPath>,
    callback: Callback,
}

impl SubscriberEntry {
    fn matches(&self, event: &Event) -> bool {
        if self.paths.is_empty() {
            return false;
        }
        if event.paths.is_empty() {
            return true;
        }
        event
            .paths
            .iter()
            .any(|p| self.paths.iter().any(|w| w.matches_path(p)))
    }
}

#[derive(Default)]
struct WatcherState {
    watcher: Option<notify::RecommendedWatcher>,
    counts: HashMap<PathBuf, PathRefCount>,
    #[cfg(test)]
    init_count: usize,
}

/// Ref-counted multiplexer over a single [`notify::RecommendedWatcher`].
///
/// Lock ordering: `watcher_state` and `subscribers` are never held at the same
/// time, and neither lock is held while invoking subscriber callbacks.
pub struct WatchHub {
    watcher_state: Mutex<WatcherState>,
    subscribers: Arc<Mutex<Vec<SubscriberEntry>>>,
    next_id: AtomicU64,
}

static GLOBAL_HUB: OnceLock<Arc<WatchHub>> = OnceLock::new();

impl WatchHub {
    /// Process-wide shared watch hub backed by a single OS watcher thread.
    pub fn global() -> &'static Arc<Self> {
        GLOBAL_HUB.get_or_init(Self::new)
    }

    /// Create an isolated watch hub (useful in tests).
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            watcher_state: Mutex::new(WatcherState::default()),
            subscribers: Arc::new(Mutex::new(Vec::new())),
            next_id: AtomicU64::new(1),
        })
    }

    /// Register a new subscriber callback and return its RAII [`WatchGuard`].
    ///
    /// Lazily initializes the shared OS watcher on first call and returns an
    /// error if the OS refuses to create one.
    pub fn subscribe<F>(self: &Arc<Self>, callback: F) -> notify::Result<WatchGuard>
    where
        F: Fn(&Event) + Send + Sync + 'static,
    {
        self.ensure_watcher()?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.subscribers.lock().push(SubscriberEntry {
            id,
            paths: Vec::new(),
            callback: Arc::new(callback),
        });
        Ok(WatchGuard {
            hub: Arc::clone(self),
            id,
            paths: Vec::new(),
        })
    }

    fn ensure_watcher(&self) -> notify::Result<()> {
        let mut state = self.watcher_state.lock();
        if state.watcher.is_some() {
            return Ok(());
        }
        let subscribers = Arc::clone(&self.subscribers);
        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| match res {
            Ok(event) => dispatch_event(&subscribers, &event),
            Err(err) => dispatch_error(&subscribers, err),
        })?;
        state.watcher = Some(watcher);
        #[cfg(test)]
        {
            state.init_count += 1;
        }
        Ok(())
    }

    fn acquire_watch(&self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        use notify::Watcher as _;
        let mut state = self.watcher_state.lock();
        if state.watcher.is_none() {
            let subscribers = Arc::clone(&self.subscribers);
            let watcher =
                notify::recommended_watcher(move |res: notify::Result<Event>| match res {
                    Ok(event) => dispatch_event(&subscribers, &event),
                    Err(err) => dispatch_error(&subscribers, err),
                })?;
            state.watcher = Some(watcher);
            #[cfg(test)]
            {
                state.init_count += 1;
            }
        }

        let current_mode = state
            .counts
            .get(path)
            .and_then(PathRefCount::effective_mode);
        let next_mode = match (current_mode, mode) {
            (Some(RecursiveMode::Recursive), _) | (_, RecursiveMode::Recursive) => {
                RecursiveMode::Recursive
            }
            _ => RecursiveMode::NonRecursive,
        };

        if current_mode != Some(next_mode)
            && let Some(watcher) = state.watcher.as_mut()
        {
            watcher.watch(path, next_mode)?;
        }

        state
            .counts
            .entry(path.to_path_buf())
            .or_default()
            .inc(mode);
        Ok(())
    }

    fn release_watch(&self, path: &Path, mode: RecursiveMode) {
        use notify::Watcher as _;
        let mut state = self.watcher_state.lock();
        let Some(entry) = state.counts.get_mut(path) else {
            return;
        };
        let prev_mode = entry.effective_mode();
        entry.dec(mode);
        let next_mode = entry.effective_mode();
        if next_mode.is_none() {
            state.counts.remove(path);
        }
        if prev_mode == next_mode {
            return;
        }

        // If another active subscriber watches an ancestor recursively, do not
        // tear down this path's OS watch underneath that recursive tree.
        let covered_by_recursive_ancestor = next_mode.is_none()
            && state
                .counts
                .iter()
                .any(|(other, count)| count.recursive > 0 && path.starts_with(other));
        if covered_by_recursive_ancestor {
            return;
        }

        if let Some(watcher) = state.watcher.as_mut() {
            let _ = watcher.unwatch(path);
            if let Some(downgraded) = next_mode {
                let _ = watcher.watch(path, downgraded);
            }
        }
    }

    #[cfg(test)]
    fn watched_path_count(&self) -> usize {
        self.watcher_state.lock().counts.len()
    }

    #[cfg(test)]
    fn watcher_init_count(&self) -> usize {
        self.watcher_state.lock().init_count
    }
}

thread_local! {
    static IN_DISPATCH: Cell<bool> = const { Cell::new(false) };
}

struct DispatchGuard(bool);

impl Drop for DispatchGuard {
    fn drop(&mut self) {
        IN_DISPATCH.with(|flag| flag.set(self.0));
    }
}

/// A backend error can mean events were lost. Route the same rescan hint
/// as a native queue overflow, scoped to any paths the backend identified.
fn dispatch_error(subscribers: &Mutex<Vec<SubscriberEntry>>, err: notify::Error) {
    tracing::debug!("shared filesystem watcher error: {err}");
    let mut event = Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
    event.paths = err.paths;
    dispatch_event(subscribers, &event);
}

fn dispatch_event(subscribers: &Mutex<Vec<SubscriberEntry>>, event: &Event) {
    let callbacks: Vec<Callback> = {
        let guard = subscribers.lock();
        guard
            .iter()
            .filter(|sub| sub.matches(event))
            .map(|sub| Arc::clone(&sub.callback))
            .collect()
    };
    let prev = IN_DISPATCH.with(|flag| flag.replace(true));
    let _guard = DispatchGuard(prev);
    for callback in callbacks {
        callback(event);
    }
}

/// Subscribe to the process-wide shared [`WatchHub`].
pub fn subscribe<F>(callback: F) -> notify::Result<WatchGuard>
where
    F: Fn(&Event) + Send + Sync + 'static,
{
    WatchHub::global().subscribe(callback)
}

/// RAII handle for one subscriber on a [`WatchHub`].
///
/// Dropping the guard unregisters the subscriber callback and decrements the
/// refcount for every path watched through it.
pub struct WatchGuard {
    hub: Arc<WatchHub>,
    id: u64,
    paths: Vec<(PathBuf, RecursiveMode)>,
}

impl std::fmt::Debug for WatchGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatchGuard")
            .field("id", &self.id)
            .field("paths", &self.paths)
            .finish()
    }
}

impl WatchGuard {
    /// Start watching `path` with `mode`. Idempotent if this guard already
    /// watches the same `(path, mode)` pair.
    pub fn watch(&mut self, path: impl AsRef<Path>, mode: RecursiveMode) -> notify::Result<()> {
        let path_buf = path.as_ref().to_path_buf();
        if self.paths.iter().any(|(p, m)| p == &path_buf && *m == mode) {
            return Ok(());
        }
        self.hub.acquire_watch(&path_buf, mode)?;
        let watched = WatchedPath::new(path_buf.clone(), mode);
        if let Some(sub) = self
            .hub
            .subscribers
            .lock()
            .iter_mut()
            .find(|sub| sub.id == self.id)
        {
            sub.paths.push(watched);
        }
        self.paths.push((path_buf, mode));
        Ok(())
    }

    /// Whether no paths have been attached to this guard yet.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
}

impl Drop for WatchGuard {
    fn drop(&mut self) {
        self.hub.subscribers.lock().retain(|sub| sub.id != self.id);
        let paths: Vec<(PathBuf, RecursiveMode)> = self.paths.drain(..).collect();
        if paths.is_empty() {
            return;
        }
        // `notify`'s `INotifyWatcher::unwatch` synchronously waits for the
        // `notify` event-loop thread to process a command. Calling it from
        // inside a callback on that same thread would self-deadlock, so hand
        // the unwatch batch off to a short-lived thread only when re-entering
        // from dispatch.
        if IN_DISPATCH.with(Cell::get) {
            let hub = Arc::clone(&self.hub);
            let _ = std::thread::Builder::new()
                .name("irori-watch-unwatch".into())
                .spawn(move || {
                    for (path, mode) in paths {
                        hub.release_watch(&path, mode);
                    }
                });
        } else {
            for (path, mode) in paths {
                self.hub.release_watch(&path, mode);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(3);

    #[test]
    fn backend_errors_signal_rescan_only_to_affected_subscribers() {
        let hub = WatchHub::new();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut guard = hub
            .subscribe(move |ev| {
                if ev.need_rescan() {
                    tx.send(ev.paths.clone()).unwrap();
                }
            })
            .unwrap();
        guard.watch(a.path(), RecursiveMode::NonRecursive).unwrap();
        dispatch_error(
            &hub.subscribers,
            notify::Error::generic("lost").add_path(b.path().to_owned()),
        );
        assert!(rx.try_recv().is_err());
        dispatch_error(
            &hub.subscribers,
            notify::Error::generic("lost").add_path(a.path().to_owned()),
        );
        assert_eq!(rx.try_recv().unwrap(), [a.path()]);
        dispatch_error(&hub.subscribers, notify::Error::generic("overflow"));
        assert!(rx.try_recv().unwrap().is_empty());
    }

    #[test]
    fn fan_out_isolates_directories_and_shares_single_watcher() {
        let hub = WatchHub::new();
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();

        let (tx_a1, rx_a1) = mpsc::channel();
        let (tx_a2, rx_a2) = mpsc::channel();
        let (tx_b, rx_b) = mpsc::channel();
        let tx_a1 = Mutex::new(tx_a1);
        let tx_a2 = Mutex::new(tx_a2);
        let tx_b = Mutex::new(tx_b);

        let mut g_a1 = hub
            .subscribe(move |ev| {
                if !ev.kind.is_access() {
                    let _ = tx_a1.lock().send(ev.paths.clone());
                }
            })
            .unwrap();
        g_a1.watch(dir_a.path(), RecursiveMode::NonRecursive)
            .unwrap();

        let mut g_a2 = hub
            .subscribe(move |ev| {
                if !ev.kind.is_access() {
                    let _ = tx_a2.lock().send(ev.paths.clone());
                }
            })
            .unwrap();
        g_a2.watch(dir_a.path(), RecursiveMode::NonRecursive)
            .unwrap();

        let mut g_b = hub
            .subscribe(move |ev| {
                if !ev.kind.is_access() {
                    let _ = tx_b.lock().send(ev.paths.clone());
                }
            })
            .unwrap();
        g_b.watch(dir_b.path(), RecursiveMode::NonRecursive)
            .unwrap();

        assert_eq!(hub.watcher_init_count(), 1);
        assert_eq!(hub.watched_path_count(), 2);

        std::fs::write(dir_a.path().join("hello.txt"), b"one").unwrap();
        assert!(rx_a1.recv_timeout(WAIT).is_ok());
        assert!(rx_a2.recv_timeout(WAIT).is_ok());
        assert!(rx_b.recv_timeout(Duration::from_millis(150)).is_err());

        // Dropping one subscriber on dir_a keeps the OS watch alive for the other.
        drop(g_a1);
        assert_eq!(hub.watched_path_count(), 2);
        while rx_a2.try_recv().is_ok() {}
        std::fs::write(dir_a.path().join("world.txt"), b"two").unwrap();
        assert!(rx_a2.recv_timeout(WAIT).is_ok());

        // Dropping the remaining subscribers unwatches every path.
        drop(g_a2);
        assert_eq!(hub.watched_path_count(), 1);
        drop(g_b);
        assert_eq!(hub.watched_path_count(), 0);
        assert_eq!(hub.watcher_init_count(), 1);
    }

    #[test]
    fn recursive_and_non_recursive_coexist_and_downgrade_cleanly() {
        let hub = WatchHub::new();
        let root = tempfile::tempdir().unwrap();
        let deep_dir = root.path().join("nested").join("leaf");
        std::fs::create_dir_all(&deep_dir).unwrap();

        let (tx_rec, rx_rec) = mpsc::channel();
        let (tx_non, rx_non) = mpsc::channel();
        let tx_rec = Mutex::new(tx_rec);
        let tx_non = Mutex::new(tx_non);

        let mut g_rec = hub
            .subscribe(move |ev| {
                if !ev.kind.is_access() {
                    let _ = tx_rec.lock().send(ev.paths.clone());
                }
            })
            .unwrap();
        g_rec.watch(root.path(), RecursiveMode::Recursive).unwrap();

        let mut g_non = hub
            .subscribe(move |ev| {
                if !ev.kind.is_access() {
                    let _ = tx_non.lock().send(ev.paths.clone());
                }
            })
            .unwrap();
        g_non
            .watch(root.path(), RecursiveMode::NonRecursive)
            .unwrap();

        // Deep file write two levels down hits only the recursive subscriber
        // (macOS fseventsd may still flush delayed setup metadata on `root` or
        // `root/nested`, so inspect delivered file paths explicitly).
        std::fs::write(deep_dir.join("deep.txt"), b"deep").unwrap();
        let deadline = std::time::Instant::now() + WAIT;
        let mut rec_saw_deep = false;
        while std::time::Instant::now() < deadline {
            match rx_rec.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            {
                Ok(paths) if paths.iter().any(|p| p.ends_with("deep.txt")) => {
                    rec_saw_deep = true;
                    break;
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        assert!(rec_saw_deep, "recursive subscriber must observe deep.txt");

        let quiet_until = std::time::Instant::now() + Duration::from_millis(150);
        while let Ok(paths) =
            rx_non.recv_timeout(quiet_until.saturating_duration_since(std::time::Instant::now()))
        {
            assert!(
                !paths
                    .iter()
                    .any(|p| p.ends_with("deep.txt") || p.ends_with("leaf")),
                "non-recursive subscriber must never receive deep paths: {paths:?}"
            );
        }

        // Dropping recursive guard downgrades the OS watch to NonRecursive.
        drop(g_rec);
        assert_eq!(hub.watched_path_count(), 1);
        while rx_non.try_recv().is_ok() {}
        std::fs::write(deep_dir.join("deep_after_downgrade.txt"), b"deep2").unwrap();
        std::fs::write(root.path().join("top.txt"), b"top").unwrap();

        let deadline = std::time::Instant::now() + WAIT;
        let mut non_saw_top = false;
        while std::time::Instant::now() < deadline {
            match rx_non.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            {
                Ok(paths) => {
                    assert!(
                        !paths
                            .iter()
                            .any(|p| p.ends_with("deep_after_downgrade.txt")),
                        "downgraded watcher leaked recursive file event: {paths:?}"
                    );
                    if paths.iter().any(|p| p.ends_with("top.txt")) {
                        non_saw_top = true;
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        assert!(
            non_saw_top,
            "downgraded non-recursive subscriber must observe top.txt"
        );

        drop(g_non);
        assert_eq!(hub.watched_path_count(), 0);
    }

    #[test]
    fn reentrant_guard_drop_inside_callback_does_not_deadlock() {
        let hub = WatchHub::new();
        let dir = tempfile::tempdir().unwrap();
        let slot: Arc<Mutex<Option<WatchGuard>>> = Arc::new(Mutex::new(None));
        let slot_cb = Arc::clone(&slot);
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);

        let mut guard = hub
            .subscribe(move |ev| {
                if !ev.kind.is_access() {
                    slot_cb.lock().take();
                    let _ = tx.lock().send(());
                }
            })
            .unwrap();
        guard
            .watch(dir.path(), RecursiveMode::NonRecursive)
            .unwrap();
        *slot.lock() = Some(guard);

        std::fs::write(dir.path().join("trigger.txt"), b"ok").unwrap();
        assert!(rx.recv_timeout(WAIT).is_ok());
        let deadline = std::time::Instant::now() + WAIT;
        while hub.watched_path_count() != 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(hub.watched_path_count(), 0);
    }
}

//! Following a game that another program starts. The launcher's process is
//! not the game: Battle.net keeps running after the game ends, and Steam or
//! some launchers hand over and exit before it starts. While such a game
//! runs, its session lasts while a probe sees it (for third-party launchers,
//! processes running from its install folder), checked every few seconds
//! and only then.
//!
//! Any other game may hand over too: a crack's or a publisher's small
//! launcher starts the real game and exits, and so do many added games.
//! When the program Irori started exits, [`Handoff`] finds what it left
//! running and the session lasts until that is gone as well.

use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::collections::HashSet;
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tokio::process::Child;

/// How often the game's processes are looked for when kernel exit events aren't available.
const POLL: Duration = Duration::from_secs(3);
/// How often to check for the game to appear while waiting for an external
/// client (such as Steam starting silently) to spawn it.
const START_POLL: Duration = Duration::from_secs(1);
/// Maximum time a single kernel `pidfd_open` wait blocks before re-checking.
const KERNEL_WAIT: Duration = Duration::from_secs(60);
/// How long the launcher gets to start the game before the session is the
/// launcher's own.
const START_GRACE: Duration = Duration::from_secs(180);

/// Persistent per-session watcher for processes running from a game's install
/// folder. On Linux it inspects `/proc/<pid>/{exe,cwd,cmdline}` only for newly
/// discovered PIDs and caches matching PIDs so `wait_pids_exit` (`pidfd_open`)
/// can block in the kernel. Elsewhere it reuses a single `sysinfo::System`.
struct FolderWatcher {
    folder: String,
    #[cfg(target_os = "linux")]
    linux: Mutex<LinuxFolderState>,
    #[cfg(not(target_os = "linux"))]
    sys: Mutex<Option<sysinfo::System>>,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum PidMatch {
    Matched,
    /// Newly spawned PID that didn't match on first sight; re-checked once on
    /// the next scan in case it was mid-`fork`/`exec`, then settled.
    RecheckOnce,
    Unmatched,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct LinuxFolderState {
    initialized: bool,
    /// Cached match outcome per currently live PID so already-inspected
    /// processes are not re-read on every scan.
    seen: HashMap<u32, PidMatch>,
    /// PIDs known to match `folder` from the latest scan, used for `pidfd` waits.
    matched: Vec<u32>,
}

impl FolderWatcher {
    fn new(folder: String) -> Arc<Self> {
        Arc::new(Self {
            folder,
            #[cfg(target_os = "linux")]
            linux: Mutex::new(LinuxFolderState::default()),
            #[cfg(not(target_os = "linux"))]
            sys: Mutex::new(None),
        })
    }

    #[cfg(target_os = "linux")]
    fn is_running(&self) -> bool {
        let mut state = self.linux.lock();
        let live = read_proc_pids();
        state.seen.retain(|pid, _| live.contains(pid));
        let first_scan = !state.initialized;
        state.initialized = true;
        for &pid in &live {
            let prev = state.seen.get(&pid).copied();
            if matches!(prev, Some(PidMatch::Matched | PidMatch::Unmatched)) {
                continue;
            }
            let next = if proc_matches_folder(pid, &self.folder) {
                PidMatch::Matched
            } else if first_scan || prev == Some(PidMatch::RecheckOnce) {
                PidMatch::Unmatched
            } else {
                PidMatch::RecheckOnce
            };
            state.seen.insert(pid, next);
        }
        let LinuxFolderState { seen, matched, .. } = &mut *state;
        matched.clear();
        matched.extend(
            seen.iter()
                .filter_map(|(&pid, &status)| (status == PidMatch::Matched).then_some(pid)),
        );
        !matched.is_empty()
    }

    #[cfg(not(target_os = "linux"))]
    fn is_running(&self) -> bool {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let mut guard = self.sys.lock();
        let sys = match guard.as_mut() {
            Some(sys) => sys,
            None => match sysinfo::System::new() {
                Ok(sys) => guard.insert(sys),
                Err(e) => {
                    tracing::warn!("initializing process watcher: {e}");
                    return false;
                }
            },
        };
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .with_exe(UpdateKind::OnlyIfNotSet),
        );
        sys.processes().values().any(|p| {
            let cmd: Vec<String> = p
                .cmd()
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let exe = irori_core::process::resolve_process_exe(p.pid().as_u32(), p.exe());
            irori_core::process::runs_from(&self.folder, exe.as_deref(), &cmd)
        })
    }

    #[cfg(target_os = "linux")]
    fn wait_for_exit(&self, timeout: Duration) -> bool {
        let pids = self.linux.lock().matched.clone();
        if pids.is_empty() {
            return false;
        }
        irori_core::process::wait_pids_exit(&pids, timeout)
    }
}

#[cfg(target_os = "linux")]
fn read_proc_pids() -> HashSet<u32> {
    let mut live = HashSet::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return live;
    };
    for entry in entries.flatten() {
        if let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        {
            live.insert(pid);
        }
    }
    live
}

#[cfg(target_os = "linux")]
fn proc_matches_folder(pid: u32, folder: &str) -> bool {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    if irori_core::process::runs_from(folder, exe.as_deref(), &[]) {
        return true;
    }
    let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
    if irori_core::process::runs_from(folder, cwd.as_deref(), &[]) {
        return true;
    }
    let Ok(raw_cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    if raw_cmd.is_empty() {
        return false;
    }
    let cmd: Vec<String> = raw_cmd
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    irori_core::process::runs_from(folder, None, &cmd)
}

/// Whether the followed game runs right now. Blocking.
pub type Probe = Arc<dyn Fn() -> bool + Send + Sync>;

/// Blocks until the tracked game processes exit using OS exit notifications, if
/// supported. Blocking.
pub type WaitFn = Arc<dyn Fn(Duration) -> bool + Send + Sync>;

/// A probe and optional kernel wait function for the game whose processes run
/// from `folder`.
pub fn folder_watch(folder: String) -> (Probe, Option<WaitFn>) {
    let watcher = FolderWatcher::new(folder);
    let p = watcher.clone();
    let probe: Probe = Arc::new(move || p.is_running());
    #[cfg(target_os = "linux")]
    let wait: Option<WaitFn> = Some(Arc::new(move |timeout| watcher.wait_for_exit(timeout)));
    #[cfg(not(target_os = "linux"))]
    let wait: Option<WaitFn> = {
        let _ = watcher;
        None
    };
    (probe, wait)
}

/// What a launched program left running after it exited.
///
/// On Unix that is its process group: games start as a group of their own
/// (`irori_core::process::spawn`), and children stay in it unless they start
/// a session, as daemons and wineserver do. Windows has no such group, so it
/// is the program's descendants by parent process, started after it.
#[derive(Debug)]
pub struct Handoff {
    /// The process group's leader; Windows seeds `known` with it instead.
    #[cfg(unix)]
    pid: u32,
    /// Unix time a second before the program started; descendants started
    /// earlier are other programs that reused a pid.
    // Only Windows looks for descendants; Unix has the process group.
    #[cfg_attr(
        unix,
        allow(dead_code, reason = "used only under the complementary cfg target")
    )]
    since: u64,
    /// Every pid known to belong to the game, alive or not, so the children
    /// of a step that already exited are still found.
    #[cfg(windows)]
    known: Mutex<HashMap<u32, Option<u64>>>,
    /// Reused across polls so each check avoids rebuilding the process table.
    #[cfg(windows)]
    sys: Mutex<Option<sysinfo::System>>,
}

impl Handoff {
    /// Follow what the program `pid`, started just now, leaves behind.
    pub fn new(pid: u32) -> Arc<Self> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self::resume(pid, now)
    }

    /// Follow what the program `pid`, started at Unix time `started`, left
    /// running: also a session from before Irori restarted.
    pub fn resume(pid: u32, started: u64) -> Arc<Self> {
        let since = started.saturating_sub(1);
        Arc::new(Self {
            #[cfg(unix)]
            pid,
            since,
            #[cfg(windows)]
            known: Mutex::new([(pid, None)].into()),
            #[cfg(windows)]
            sys: Mutex::new(None),
        })
    }

    /// Whether anything the program left behind still runs. Blocking.
    pub fn running(&self) -> bool {
        #[cfg(unix)]
        {
            irori_core::process::group_alive(self.pid)
        }
        #[cfg(windows)]
        {
            !self.pids().is_empty()
        }
        #[cfg(not(any(unix, windows)))]
        {
            false
        }
    }

    /// The processes the program left running. Blocking.
    #[cfg(windows)]
    pub fn pids(&self) -> Vec<u32> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
        let mut guard = self.sys.lock();
        let sys = match guard.as_mut() {
            Some(sys) => sys,
            None => match sysinfo::System::new() {
                Ok(sys) => guard.insert(sys),
                Err(e) => {
                    tracing::warn!("initializing handoff process watcher: {e}");
                    return Vec::new();
                }
            },
        };
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let table: Vec<Proc> = sys
            .processes()
            .values()
            .map(|p| Proc {
                pid: p.pid().as_u32(),
                parent: p.parent().map(|p| p.as_u32()),
                start: p.start_time(),
            })
            .collect();
        descendants(&table, &mut self.known.lock(), self.since)
    }

    /// A probe for [`follow_with_start`] and [`wait_while_with`].
    pub fn probe(self: &Arc<Self>) -> Probe {
        let handoff = self.clone();
        Arc::new(move || handoff.running())
    }

    /// Kernel exit wait for processes remaining in the tracked process group
    /// (Linux `pidfd_open`), returning `None` on platforms without it.
    pub fn wait_fn(self: &Arc<Self>) -> Option<WaitFn> {
        #[cfg(target_os = "linux")]
        {
            let pgid = self.pid;
            Some(Arc::new(move |timeout| {
                let pids = group_member_pids(pgid);
                if pids.is_empty() {
                    return false;
                }
                irori_core::process::wait_pids_exit(&pids, timeout)
            }))
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }
}

/// PIDs currently belonging to process group `pgid` on Linux, read from
/// `/proc/<pid>/stat` (field 5 is pgrp).
#[cfg(target_os = "linux")]
fn group_member_pids(pgid: u32) -> Vec<u32> {
    let mut pids = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return pids;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        // Field 2 `(comm)` can contain spaces/parentheses, so anchor at the last ')'.
        let Some((_, rest)) = stat.rsplit_once(')') else {
            continue;
        };
        // After ')': state (0), ppid (1), pgrp (2).
        if rest
            .split_whitespace()
            .nth(2)
            .and_then(|s| s.parse::<u32>().ok())
            == Some(pgid)
        {
            pids.push(pid);
        }
    }
    pids
}

/// Wait on `pid` (if still alive) and any remaining members of `handoff`'s
/// process group via `pidfd_open` on Linux, returning `None` elsewhere.
pub fn pid_or_group_wait(pid: u32, handoff: &Arc<Handoff>) -> Option<WaitFn> {
    #[cfg(target_os = "linux")]
    {
        let pgid = handoff.pid;
        Some(Arc::new(move |timeout| {
            let mut pids = group_member_pids(pgid);
            if !pids.contains(&pid) && std::path::Path::new(&format!("/proc/{pid}")).exists() {
                pids.push(pid);
            }
            if pids.is_empty() {
                return false;
            }
            irori_core::process::wait_pids_exit(&pids, timeout)
        }))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (pid, handoff);
        None
    }
}

/// A process as the descendant search sees it.
#[derive(Debug, Clone, Copy)]
// Used on Windows; the selection itself is tested everywhere.
#[cfg_attr(
    unix,
    allow(dead_code, reason = "used only under the complementary cfg target")
)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    /// Unix time it started.
    pub start: u64,
}

/// The running processes in `table` that descend from a pid in `known`,
/// directly or through each other, started at `since` or later. `known`
/// maps each pid of the game to its start time (`None` for the launcher,
/// which has exited) and keeps what is found, so the children of a step
/// that has since exited are still found, and a pid another program reuses
/// later doesn't count.
// Used on Windows; the selection itself is tested everywhere.
#[cfg_attr(
    unix,
    allow(dead_code, reason = "used only under the complementary cfg target")
)]
pub fn descendants(table: &[Proc], known: &mut HashMap<u32, Option<u64>>, since: u64) -> Vec<u32> {
    loop {
        let mut grew = false;
        for p in table {
            if p.start >= since
                && !known.contains_key(&p.pid)
                && p.parent.is_some_and(|parent| known.contains_key(&parent))
            {
                known.insert(p.pid, Some(p.start));
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    let mut running: Vec<u32> = table
        .iter()
        .filter(|p| known.get(&p.pid) == Some(&Some(p.start)))
        .map(|p| p.pid)
        .collect();
    running.sort_unstable();
    running
}

/// Wait while `probe` sees the game, preferring kernel exit notifications
/// (`KERNEL_WAIT`) when `wait` is available and falling back to `POLL`.
pub async fn wait_while_with(probe: Probe, wait: Option<WaitFn>) {
    loop {
        let p = probe.clone();
        let running = irori_core::task::spawn_blocking(move || p())
            .await
            .unwrap_or(false);
        if !running {
            return;
        }
        if let Some(wait) = &wait {
            let w = wait.clone();
            let waited = irori_core::task::spawn_blocking(move || w(KERNEL_WAIT))
                .await
                .unwrap_or(false);
            if waited {
                continue;
            }
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Outcome of following a launcher-owned game session.
pub struct FollowOutcome {
    pub exit: Option<ExitStatus>,
    /// Whether an actual game process was observed starting.
    pub started: bool,
}

/// Async process handle awaited by [`follow_with_start`].
pub trait WaitableChild {
    /// Non-blocking exit check: `Some(exit_status)` once exited, `None` while running.
    fn try_wait_exit(&mut self) -> Option<Option<ExitStatus>>;
    /// Cancel-safe wait until the process exits.
    fn wait_exit(&mut self) -> impl std::future::Future<Output = Option<ExitStatus>> + Send;
}

impl WaitableChild for Child {
    fn try_wait_exit(&mut self) -> Option<Option<ExitStatus>> {
        match self.try_wait() {
            Ok(Some(status)) => Some(Some(status)),
            Ok(None) => None,
            Err(_) => Some(None),
        }
    }

    async fn wait_exit(&mut self) -> Option<ExitStatus> {
        self.wait().await.ok()
    }
}

/// Wait for the followed game to end: once `probe` saw it and no longer
/// does, or (when it never shows up) once the launcher exits or the grace
/// period passes. Invokes `on_started` once when `started_probe` (or `probe`
/// when `None`) first observes the game process. If `cancel` fires before the
/// game starts, stops waiting immediately.
pub async fn follow_with_start<C: WaitableChild>(
    child: &mut C,
    probe: Probe,
    started_probe: Option<Probe>,
    wait: Option<WaitFn>,
    cancel: Option<irori_core::process::CancellationToken>,
    mut on_started: Option<Box<dyn FnOnce() + Send>>,
) -> FollowOutcome {
    let started = Instant::now();
    let mut seen = false;
    let mut game_started = false;
    let mut launcher: Option<Option<ExitStatus>> = None;
    loop {
        if seen
            && game_started
            && let Some(wait) = &wait
        {
            let w = wait.clone();
            let waited = irori_core::task::spawn_blocking(move || w(KERNEL_WAIT))
                .await
                .unwrap_or(false);
            if launcher.is_none()
                && let Some(status) = child.try_wait_exit()
            {
                launcher = Some(status);
            }
            if !waited {
                tokio::select! {
                    status = child.wait_exit(), if launcher.is_none() => launcher = Some(status),
                    _ = tokio::time::sleep(POLL) => {}
                }
            }
        } else {
            let poll = if game_started { POLL } else { START_POLL };
            match &cancel {
                Some(token) if !game_started => {
                    tokio::select! {
                        biased;
                        _ = token.cancelled() => {
                            return FollowOutcome {
                                exit: launcher.flatten(),
                                started: false,
                            };
                        }
                        status = child.wait_exit(), if launcher.is_none() => launcher = Some(status),
                        _ = tokio::time::sleep(poll) => {}
                    }
                }
                _ => {
                    tokio::select! {
                        status = child.wait_exit(), if launcher.is_none() => launcher = Some(status),
                        _ = tokio::time::sleep(poll) => {}
                    }
                }
            }
        }
        let p = probe.clone();
        let running = irori_core::task::spawn_blocking(move || p())
            .await
            .unwrap_or(false);
        if running {
            seen = true;
            if !game_started {
                let is_started = match &started_probe {
                    Some(sp) => {
                        let sp = sp.clone();
                        irori_core::task::spawn_blocking(move || sp())
                            .await
                            .unwrap_or(false)
                    }
                    None => true,
                };
                if is_started {
                    game_started = true;
                    if let Some(cb) = on_started.take() {
                        cb();
                    }
                }
            }
            continue;
        }
        if seen {
            if launcher.is_none()
                && let Some(status) = child.try_wait_exit()
            {
                launcher = Some(status);
            }
            return FollowOutcome {
                exit: launcher.flatten(),
                started: game_started,
            };
        }
        if let Some(status) = launcher
            && started.elapsed() >= POLL * 2
        {
            // The launcher closed without starting the game: let the
            // failed-start checks judge its exit.
            if started.elapsed() >= START_GRACE || status.is_some_and(|s| !s.success()) {
                return FollowOutcome {
                    exit: status,
                    started: false,
                };
            }
        }
        if started.elapsed() >= START_GRACE {
            return FollowOutcome {
                exit: launcher.flatten(),
                started: false,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::{Proc, descendants, follow_with_start};

    #[tokio::test]
    async fn follow_with_start_defers_callback_until_started_probe_is_true() {
        let mut child = tokio::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
            .args(if cfg!(windows) {
                &["/d", "/c", "exit 0"][..]
            } else {
                &[][..]
            })
            .spawn()
            .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let started_flag = Arc::new(AtomicBool::new(false));
        let callback_fired = Arc::new(AtomicBool::new(false));

        // Probe 1: preparing (running=true, started=false);
        // Probe 2: game live (running=true, started=true);
        // Probe 3: game exited (running=false).
        let c = calls.clone();
        let s = started_flag.clone();
        let probe: super::Probe = Arc::new(move || match c.fetch_add(1, Ordering::SeqCst) {
            0 => true,
            1 => {
                s.store(true, Ordering::SeqCst);
                true
            }
            _ => false,
        });
        let s2 = started_flag.clone();
        let started_probe: super::Probe = Arc::new(move || s2.load(Ordering::SeqCst));
        let cb_flag = callback_fired.clone();
        let outcome = follow_with_start(
            &mut child,
            probe,
            Some(started_probe),
            None,
            None,
            Some(Box::new(move || {
                cb_flag.store(true, Ordering::SeqCst);
            })),
        )
        .await;
        assert!(outcome.started);
        assert!(callback_fired.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn follow_with_start_stops_immediately_when_cancelled_before_start() {
        let mut child = tokio::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
            .args(if cfg!(windows) {
                &["/d", "/c", "exit 0"][..]
            } else {
                &[][..]
            })
            .spawn()
            .unwrap();
        let cancel = irori_core::process::CancellationToken::new();
        cancel.cancel();
        let callback_fired = Arc::new(AtomicBool::new(false));
        let cb_flag = callback_fired.clone();
        let probe: super::Probe = Arc::new(|| false);
        let outcome = follow_with_start(
            &mut child,
            probe,
            None,
            None,
            Some(cancel),
            Some(Box::new(move || {
                cb_flag.store(true, Ordering::SeqCst);
            })),
        )
        .await;
        assert!(!outcome.started);
        assert!(!callback_fired.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn follow_with_start_supports_oneshot_waitable_child() {
        use super::{ExitStatus, WaitableChild};
        struct OneshotChild {
            rx: Option<tokio::sync::oneshot::Receiver<Option<ExitStatus>>>,
            cached: Option<Option<ExitStatus>>,
        }
        impl WaitableChild for OneshotChild {
            fn try_wait_exit(&mut self) -> Option<Option<ExitStatus>> {
                if let Some(s) = self.cached {
                    return Some(s);
                }
                let rx = self.rx.as_mut()?;
                match rx.try_recv() {
                    Ok(s) => {
                        self.rx = None;
                        self.cached = Some(s);
                        Some(s)
                    }
                    Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                        self.rx = None;
                        self.cached = Some(None);
                        Some(None)
                    }
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty) => None,
                }
            }
            async fn wait_exit(&mut self) -> Option<ExitStatus> {
                if let Some(s) = self.cached {
                    return s;
                }
                let rx = self.rx.as_mut()?;
                let s = rx.await.ok().flatten();
                self.rx = None;
                self.cached = Some(s);
                s
            }
        }

        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut child = OneshotChild {
            rx: Some(rx),
            cached: None,
        };
        let _ = tx.send(None);
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let probe: super::Probe = Arc::new(move || c.fetch_add(1, Ordering::SeqCst) == 0);
        let outcome = follow_with_start(&mut child, probe, None, None, None, None).await;
        assert!(outcome.started);
    }

    fn proc(pid: u32, parent: u32, start: u64) -> Proc {
        Proc {
            pid,
            parent: Some(parent),
            start,
        }
    }

    #[test]
    fn descendants_follow_a_chain_through_steps_that_exited() {
        // Launcher 10 started loader 11, which started the game 12; the game
        // later starts a helper 13, after the loader has exited.
        let mut known = HashMap::from([(10, None)]);
        let first = [proc(11, 10, 100), proc(500, 1, 50), proc(12, 11, 101)];
        assert_eq!(descendants(&first, &mut known, 99), [11, 12]);
        let later = [proc(12, 11, 101), proc(13, 12, 102), proc(500, 1, 50)];
        assert_eq!(descendants(&later, &mut known, 99), [12, 13]);
        assert!(descendants(&[proc(500, 1, 50)], &mut known, 99).is_empty());
    }

    #[test]
    fn descendants_leave_out_reused_pids_and_older_processes() {
        let mut known = HashMap::from([(10, None)]);
        // 20 names the launcher as parent but started before it: its real
        // parent's pid was reused by the launcher.
        let table = [proc(20, 10, 90), proc(21, 10, 100)];
        assert_eq!(descendants(&table, &mut known, 99), [21]);
        // 21 exited and another program got its pid.
        assert!(descendants(&[proc(21, 1, 300)], &mut known, 99).is_empty());
        // The launcher's own pid, reused, isn't the game.
        assert!(descendants(&[proc(10, 1, 400)], &mut known, 99).is_empty());
    }
}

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

use irori_core::activity::ProcessId;
use std::collections::HashMap;
mod session;
pub use session::*;
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::process::Child;

/// How often the game's processes are looked for when kernel exit events aren't available.
const POLL: Duration = Duration::from_secs(3);
/// How often to check for the game to appear while waiting for an external
/// client (such as Steam starting silently) to spawn it.
const START_POLL: Duration = Duration::from_secs(1);
/// Maximum time a single kernel `pidfd_open` wait blocks before re-checking.
const KERNEL_WAIT: Duration = Duration::from_secs(60);
/// Maximum wait for a client to start the game. An unconfirmed launch
/// never counts as play time.
const START_GRACE: Duration = Duration::from_secs(180);

/// Persistent per-session watcher for processes running from a game's install
/// folder. On Linux it inspects `/proc/<pid>/{exe,cwd,cmdline}` only for newly
/// discovered PIDs and caches matching PIDs so `wait_pids_exit` (`pidfd_open`)
/// can block in the kernel. Elsewhere it reuses a single `sysinfo::System`.
struct FolderWatcher {
    folder: String,
    evidence: Mutex<Evidence>,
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
    seen: HashMap<u32, (u64, PidMatch)>,
    /// PIDs known to match `folder` from the latest scan, used for `pidfd` waits.
    matched: Vec<u32>,
}

/// Keep process birth times even across gaps. A PID reused during
/// the same session must never become its successor.
#[derive(Default)]
struct Evidence {
    current: Option<ProcessId>,
    starts: HashMap<u32, u64>,
    failed: bool,
    since: u64,
}
impl Evidence {
    fn accept(&mut self, id: ProcessId) -> bool {
        if id.started == 0
            || id.started < self.since
            || *self.starts.entry(id.pid).or_insert(id.started) != id.started
        {
            return false;
        }
        if self
            .current
            .is_none_or(|cur| (cur.started, cur.pid) > (id.started, id.pid))
        {
            self.current = Some(id);
        }
        true
    }
}

pub fn process_start(pid: u32) -> Option<u64> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let pid = Pid::from_u32(pid);
    let mut sys = System::new()
        .inspect_err(|e| tracing::warn!("checking process start time: {e}"))
        .ok()?;
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(pid)
        .filter(|p| p.status() != sysinfo::ProcessStatus::Zombie)
        .map(|p| p.start_time())
}

impl FolderWatcher {
    fn new(folder: String) -> Arc<Self> {
        Arc::new(Self {
            folder,
            evidence: Mutex::default(),
            #[cfg(target_os = "linux")]
            linux: Mutex::new(LinuxFolderState::default()),
            #[cfg(not(target_os = "linux"))]
            sys: Mutex::new(None),
        })
    }

    #[cfg(target_os = "linux")]
    fn is_running(&self) -> bool {
        let mut state = self.linux.lock();
        let mut evidence = self.evidence.lock();
        evidence.current = None;
        evidence.failed = false;
        let Some(live) = read_proc_pids() else {
            evidence.failed = true;
            return false;
        };
        state
            .seen
            .retain(|pid, (inode, _)| live.get(pid) == Some(inode));
        let first_scan = !state.initialized;
        state.initialized = true;
        for (&pid, &inode) in &live {
            let prev = state.seen.get(&pid).map(|(_, status)| *status);
            if prev == Some(PidMatch::Unmatched) {
                continue;
            }
            let next = if proc_matches_folder(pid, &self.folder) {
                PidMatch::Matched
            } else if first_scan || prev == Some(PidMatch::RecheckOnce) {
                PidMatch::Unmatched
            } else {
                PidMatch::RecheckOnce
            };
            state.seen.insert(pid, (inode, next));
        }
        let LinuxFolderState { seen, matched, .. } = &mut *state;
        matched.clear();
        matched.extend(seen.iter().filter_map(|(&pid, &(_, status))| {
            if status != PidMatch::Matched {
                return None;
            }
            let Some(started) = process_start(pid) else {
                evidence.failed = true;
                return None;
            };
            evidence.accept(ProcessId { pid, started }).then_some(pid)
        }));
        !matched.is_empty()
    }

    #[cfg(not(target_os = "linux"))]
    fn is_running(&self) -> bool {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let mut evidence = self.evidence.lock();
        evidence.current = None;
        evidence.failed = true;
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
        evidence.failed = sys.processes().is_empty();
        sys.processes().values().any(|p| {
            let cmd: Vec<String> = p
                .cmd()
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let exe = irori_core::process::resolve_process_exe(p.pid().as_u32(), p.exe());
            !irori_core::exe_detect::auxiliary_process(exe.as_deref(), &cmd)
                && runs_in(&self.folder, exe.as_deref(), &cmd)
                && evidence.accept(ProcessId {
                    pid: p.pid().as_u32(),
                    started: p.start_time(),
                })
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
fn read_proc_pids() -> Option<HashMap<u32, u64>> {
    use std::os::unix::fs::DirEntryExt;
    let mut live = HashMap::new();
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        if let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        {
            live.insert(pid, entry.ino());
        }
    }
    (!live.is_empty()).then_some(live)
}

#[cfg(target_os = "linux")]
fn proc_matches_folder(pid: u32, folder: &str) -> bool {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let cmd = proc_cmd(pid);
    if irori_core::exe_detect::auxiliary_process(exe.as_deref(), &cmd) {
        return false;
    }
    if runs_in(folder, exe.as_deref(), &cmd) {
        return true;
    }
    let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
    runs_in(folder, cwd.as_deref(), &[])
}

fn runs_in(folder: &str, exe: Option<&std::path::Path>, cmd: &[String]) -> bool {
    let normalize = |s: &str| s.trim_matches('"').replace('\\', "/").to_lowercase();
    let root = normalize(folder.trim_end_matches(['/', '\\']));
    if root.len() < 6 {
        return false;
    }
    let hit = |s: &str| {
        let value = normalize(s);
        let check = |v: &str| {
            v.strip_prefix(&root)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        check(&value)
            || (root.starts_with('/')
                && value.get(1..2) == Some(":")
                && value.get(2..).is_some_and(check))
    };
    exe.is_some_and(|path| hit(&path.to_string_lossy())) || cmd.iter().any(|arg| hit(arg))
}

#[cfg(target_os = "linux")]
pub(crate) fn proc_cmd(pid: u32) -> Vec<String> {
    let Ok(raw_cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return Vec::new();
    };
    if raw_cmd.is_empty() {
        return Vec::new();
    }
    raw_cmd
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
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
        #[cfg(target_os = "linux")]
        {
            irori_core::process::group_alive(self.pid) && !group_member_pids(self.pid).is_empty()
        }
        #[cfg(all(unix, not(target_os = "linux")))]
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
            .into_iter()
            .filter(|&pid| {
                sys.process(sysinfo::Pid::from_u32(pid)).is_some_and(|p| {
                    !irori_core::exe_detect::auxiliary_program(&p.name().to_string_lossy())
                })
            })
            .collect()
    }

    /// A probe for [`follow_with_start`] and [`wait_while_with`].
    pub fn probe(self: &Arc<Self>) -> Probe {
        let handoff = self.clone();
        Arc::new(move || handoff.running())
    }

    /// The launcher has exited. Its PID must not remain the focus target.
    pub fn session_probe(self: &Arc<Self>, update: irori_core::activity::Update) -> Probe {
        let handoff = self.clone();
        Arc::new(move || {
            #[cfg(target_os = "linux")]
            let pids = group_member_pids(handoff.pid);
            #[cfg(windows)]
            let pids = handoff.pids();
            #[cfg(not(any(target_os = "linux", windows)))]
            let pids = Vec::<u32>::new();
            #[cfg(any(target_os = "linux", windows))]
            let running = !pids.is_empty();
            #[cfg(not(any(target_os = "linux", windows)))]
            let running = handoff.running();
            if running {
                let target = pids.into_iter().find_map(|pid| {
                    Some(ProcessId {
                        pid,
                        started: process_start(pid)?,
                    })
                });
                update.transition(irori_core::activity::Phase::Playing, target);
            }
            running
        })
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

/// Parse process group id (field 5, 1-indexed) from raw `/proc/<pid>/stat`
/// bytes without heap allocation or UTF-8 validation of `(comm)`.
#[cfg(any(target_os = "linux", test))]
fn parse_stat_pgrp(stat: &[u8]) -> Option<u32> {
    // Field 2 `(comm)` can contain spaces/parentheses, so anchor at the last ')'.
    let close = stat.iter().rposition(|&b| b == b')')?;
    let rest = stat.get(close + 1..)?;
    // After ')': state (0), ppid (1), pgrp (2).
    let mut tokens = rest
        .split(|b| b.is_ascii_whitespace())
        .filter(|tok| !tok.is_empty());
    let pgrp_bytes = tokens.nth(2)?;
    let mut val: u32 = 0;
    for &b in pgrp_bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    Some(val)
}

/// PIDs currently belonging to process group `pgid` on Linux, read from
/// `/proc/<pid>/stat` (field 5 is pgrp) using a single reusable path string
/// and stack buffer.
#[cfg(target_os = "linux")]
fn group_member_pids(pgid: u32) -> Vec<u32> {
    use std::fmt::Write as _;
    use std::io::Read as _;

    let mut pids = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return pids;
    };
    let mut path = String::with_capacity(32);
    let mut buf = [0u8; 512];
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        path.clear();
        if write!(&mut path, "/proc/{pid}/stat").is_err() {
            continue;
        }
        let Ok(mut file) = std::fs::File::open(&path) else {
            continue;
        };
        let Ok(n) = file.read(&mut buf) else {
            continue;
        };
        if let Some(slice) = buf.get(..n)
            && parse_stat_pgrp(slice) == Some(pgid)
            && !slice
                .rsplit(|&b| b == b')')
                .next()
                .is_some_and(|s| s.starts_with(b" Z "))
        {
            let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
            if !irori_core::exe_detect::auxiliary_process(exe.as_deref(), &proc_cmd(pid)) {
                pids.push(pid);
            }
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
    // Forget a PID as a possible parent as soon as its birth changes,
    // even if the recycled parent disappears before our next sample.
    for p in table {
        if known.get(&p.pid).is_some_and(|start| match start {
            Some(start) => *start != p.start,
            None => p.start > since.saturating_add(2),
        }) {
            known.remove(&p.pid);
        }
    }
    loop {
        let mut grew = false;
        for p in table {
            if p.start >= since
                && !known.contains_key(&p.pid)
                && p.parent
                    .and_then(|parent| known.get(&parent))
                    .is_some_and(|born| born.is_none_or(|t| p.start >= t))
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

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;

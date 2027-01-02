//! Cross-platform process-tree discovery, snapshot verification, and termination.
//!
//! - **Windows:** Win32 Job Objects (`ProcessJob`, without `KILL_ON_JOB_CLOSE`
//!   so games survive Irori restarts) + Toolhelp32 process-tree snapshots +
//!   `GetProcessTimes` PID-reuse verification + `TerminateJobObject`/`TerminateProcess`.
//! - **Linux:** `/proc/<pid>/stat` parent/group tree walk with `starttime`
//!   PID-reuse verification, signaling both the process group and any descendants
//!   that called `setsid()` / `setpgid()`.
//! - **macOS / other Unix:** `ps -axo pid=,ppid=,pgid=` parent/group tree walk,
//!   signaling both the process group and any detached-session descendants.

use std::collections::{HashMap, HashSet};

#[cfg(windows)]
#[path = "tree_win.rs"]
mod tree_win;

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;

/// One process entry as seen by the cross-platform tree walker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcessNode {
    pub pid: u32,
    pub ppid: u32,
    pub pgid: Option<u32>,
    /// Monotonic process start identity (Linux `/proc/<pid>/stat` `starttime`
    /// clock ticks or Windows `GetProcessTimes` creation timestamp) used to
    /// reject reused PIDs between graceful and forced stop passes.
    pub start_ticks: Option<u64>,
}

/// Descendants and descendant-owned process groups resolved from a snapshot.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct TreeTargets {
    pub pids: Vec<(u32, Option<u64>)>,
    pub child_pgids: Vec<u32>,
}

/// Snapshot of a process tree captured during graceful termination so a
/// subsequent forced pass can still terminate survivors even if an intermediate
/// launcher exited and reparented its children to PID 1 / orphaned them.
#[derive(Debug, Default, Clone)]
pub struct ProcessTreeSnapshot {
    pub(crate) pids: Vec<(u32, Option<u64>)>,
    #[cfg(unix)]
    pub(crate) child_pgids: Vec<u32>,
}

#[cfg(unix)]
impl ProcessTreeSnapshot {
    /// Whether no target processes were captured.
    pub(crate) fn is_empty(&self) -> bool {
        self.pids.is_empty() && self.child_pgids.is_empty()
    }
}

/// Handle to an OS process-tree container for a launched game or companion
/// program (Win32 Job Object on Windows; zero-cost no-op on other platforms).
///
/// On Windows, the Job Object uses `JOB_OBJECT_LIMIT_BREAKAWAY_OK` (so
/// Chromium/CEF or anti-cheat children requesting breakaway do not fail to
/// launch) and omits `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so running games
/// survive Irori exiting or updating.
#[derive(Debug, Clone, Default)]
pub struct ProcessJob {
    #[cfg(windows)]
    inner: Option<tree_win::WinProcessJob>,
}

impl ProcessJob {
    /// Create a Job Object and attach `child` to it (Windows only; `None`
    /// elsewhere or if the OS declines job assignment).
    #[cfg(windows)]
    pub fn attach_child(child: &tokio::process::Child) -> Option<Self> {
        tree_win::WinProcessJob::attach_child(child).map(|inner| Self { inner: Some(inner) })
    }

    /// Create a Job Object and attach `child` to it (Windows only; `None`
    /// elsewhere).
    #[cfg(not(windows))]
    pub fn attach_child(_child: &tokio::process::Child) -> Option<Self> {
        None
    }

    /// All currently live PIDs assigned to this job (excluding `0` and Irori).
    pub fn pids(&self) -> Vec<u32> {
        #[cfg(windows)]
        {
            self.inner
                .as_ref()
                .map_or_else(Vec::new, tree_win::WinProcessJob::pids)
        }
        #[cfg(not(windows))]
        {
            Vec::new()
        }
    }

    /// Whether at least one process in this job is still running.
    pub fn has_live_processes(&self) -> bool {
        !self.pids().is_empty()
    }

    /// Atomically terminate every process in this job (Windows `TerminateJobObject`).
    pub fn terminate_force(&self) {
        #[cfg(windows)]
        if let Some(inner) = &self.inner {
            inner.terminate_force();
        }
    }
}

/// Build the protected PID set that process-tree termination must never target:
/// `0`, `1`, `self_pid`, and every ancestor of `self_pid` in `table`.
fn protected_pids(table: &[ProcessNode], self_pid: u32) -> (HashSet<u32>, Option<u32>) {
    let ppid_by_pid: HashMap<u32, u32> = table.iter().map(|n| (n.pid, n.ppid)).collect();
    let self_pgid = table
        .iter()
        .find(|n| n.pid == self_pid)
        .and_then(|n| n.pgid);
    let mut protected = HashSet::from([0u32, 1u32, self_pid]);
    let mut cursor = self_pid;
    while let Some(&parent) = ppid_by_pid.get(&cursor) {
        if parent == 0 || !protected.insert(parent) {
            break;
        }
        cursor = parent;
    }
    (protected, self_pgid)
}

/// Collect all non-protected processes descending from `seed_pids` (and, when
/// `include_seed_pgrps` is true, members of the process groups led by
/// `seed_pids`), plus any descendant-owned process groups (`node.pgid == Some(node.pid)`).
pub(crate) fn collect_descendants(
    table: &[ProcessNode],
    seed_pids: &[u32],
    include_seed_pgrps: bool,
    self_pid: u32,
) -> TreeTargets {
    let (protected, self_pgid) = protected_pids(table, self_pid);
    let valid_seeds: HashSet<u32> = seed_pids
        .iter()
        .copied()
        .filter(|pid| !protected.contains(pid))
        .collect();
    if valid_seeds.is_empty() {
        return TreeTargets::default();
    }

    let mut owned: HashSet<u32> = valid_seeds.clone();
    if include_seed_pgrps {
        for node in table {
            if !protected.contains(&node.pid)
                && let Some(pgid) = node.pgid
                && Some(pgid) != self_pgid
                && valid_seeds.contains(&pgid)
            {
                owned.insert(node.pid);
            }
        }
    }

    loop {
        let mut grew = false;
        for node in table {
            if !protected.contains(&node.pid)
                && !owned.contains(&node.pid)
                && owned.contains(&node.ppid)
            {
                owned.insert(node.pid);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }

    let by_pid: HashMap<u32, &ProcessNode> = table.iter().map(|n| (n.pid, n)).collect();
    let mut pids: Vec<(u32, Option<u64>)> = owned
        .iter()
        .filter_map(|&pid| {
            let node = by_pid.get(&pid);
            // Keep live entries from `table`, plus seed PIDs only if present in `table`
            // (so exited seeds are not falsely treated as live targets).
            node.map(|n| (pid, n.start_ticks))
        })
        .collect();
    pids.sort_unstable_by_key(|&(pid, _)| pid);

    let mut child_pgids: Vec<u32> = owned
        .iter()
        .filter_map(|&pid| {
            let node = by_pid.get(&pid)?;
            let pgid = node.pgid?;
            (pgid == pid
                && Some(pgid) != self_pgid
                && !protected.contains(&pgid)
                && !(include_seed_pgrps && valid_seeds.contains(&pgid)))
            .then_some(pgid)
        })
        .collect();
    child_pgids.sort_unstable();
    child_pgids.dedup();

    TreeTargets { pids, child_pgids }
}

/// Filter a prior [`ProcessTreeSnapshot`] against the current process table,
/// keeping only still-alive, non-protected PIDs whose `start_ticks` (when
/// known on both sides) still match, so PID reuse never kills an unrelated process.
pub(crate) fn filter_snapshot_for_force(
    table: &[ProcessNode],
    previous: &ProcessTreeSnapshot,
    self_pid: u32,
) -> Vec<u32> {
    let (protected, _) = protected_pids(table, self_pid);
    let by_pid: HashMap<u32, &ProcessNode> = table.iter().map(|n| (n.pid, n)).collect();
    let mut surviving = Vec::new();
    for &(pid, recorded_start) in &previous.pids {
        if protected.contains(&pid) {
            continue;
        }
        let Some(live) = by_pid.get(&pid) else {
            continue;
        };
        if let (Some(recorded), Some(current)) = (recorded_start, live.start_ticks)
            && recorded != current
        {
            continue;
        }
        surviving.push(pid);
    }
    surviving.sort_unstable();
    surviving.dedup();
    surviving
}

/// Parse `(pid, ppid, pgrp, starttime)` from raw Linux `/proc/<pid>/stat` bytes
/// without UTF-8 validation of `(comm)`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_linux_proc_stat(pid: u32, stat: &[u8]) -> Option<ProcessNode> {
    let close = stat.iter().rposition(|&b| b == b')')?;
    let rest = stat.get(close + 1..)?;
    let mut tokens = rest
        .split(|b| b.is_ascii_whitespace())
        .filter(|tok| !tok.is_empty());
    // After ')': 0=state, 1=ppid, 2=pgrp, ..., 19=starttime.
    let _state = tokens.next()?;
    let ppid = parse_u64_ascii(tokens.next()?).and_then(|v| u32::try_from(v).ok())?;
    let pgrp = parse_u64_ascii(tokens.next()?).and_then(|v| u32::try_from(v).ok())?;
    // Advance from index 2 to index 19 (16 skipped tokens, then take 17th).
    let starttime = tokens.nth(16).and_then(parse_u64_ascii);
    Some(ProcessNode {
        pid,
        ppid,
        pgid: Some(pgrp),
        start_ticks: starttime,
    })
}

/// Parse `ps -axo pid=,ppid=,pgid=` output into [`ProcessNode`] entries.
#[cfg(any(all(unix, not(target_os = "linux")), test))]
pub(crate) fn parse_unix_ps_tree(stdout: &str) -> Vec<ProcessNode> {
    stdout
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            Some(ProcessNode {
                pid: parts.next()?.parse().ok()?,
                ppid: parts.next()?.parse().ok()?,
                pgid: Some(parts.next()?.parse().ok()?),
                start_ticks: None,
            })
        })
        .collect()
}

#[cfg(any(target_os = "linux", test))]
fn parse_u64_ascii(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() {
        return None;
    }
    let mut val: u64 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    Some(val)
}

/// Snapshot the OS process table.
fn snapshot_os_table() -> Vec<ProcessNode> {
    #[cfg(target_os = "linux")]
    {
        use std::fmt::Write as _;
        use std::io::Read as _;

        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut nodes = Vec::with_capacity(256);
        let mut path = String::with_capacity(32);
        let mut buf = [0u8; 1024];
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
                && let Some(node) = parse_linux_proc_stat(pid, slice)
            {
                nodes.push(node);
            }
        }
        nodes
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        match std::process::Command::new("ps")
            .args(["-axo", "pid=,ppid=,pgid="])
            .output()
        {
            Ok(out) if out.status.success() => {
                parse_unix_ps_tree(&String::from_utf8_lossy(&out.stdout))
            }
            Ok(out) => {
                tracing::debug!("ps process-tree snapshot exited with {}", out.status);
                Vec::new()
            }
            Err(err) => {
                tracing::debug!("ps process-tree snapshot failed: {err}");
                Vec::new()
            }
        }
    }
    #[cfg(windows)]
    {
        tree_win::snapshot_processes()
    }
    #[cfg(not(any(unix, windows)))]
    {
        Vec::new()
    }
}

#[cfg(unix)]
fn send_unix_signal(
    seed_pids: &[u32],
    include_seed_pgrps: bool,
    targets: &TreeTargets,
    extra_pgids: &[u32],
    sig: nix::sys::signal::Signal,
    protected: &HashSet<u32>,
    self_pgid: u32,
) {
    use nix::sys::signal::{kill, killpg};
    use nix::unistd::Pid;

    if include_seed_pgrps {
        for &seed in seed_pids {
            if !protected.contains(&seed)
                && seed != self_pgid
                && let Ok(raw) = i32::try_from(seed)
                && let Err(err) = killpg(Pid::from_raw(raw), sig)
            {
                tracing::debug!(pgid = seed, ?sig, "killpg seed group: {err}");
            }
        }
    }
    for &pgid in targets.child_pgids.iter().chain(extra_pgids.iter()) {
        if !protected.contains(&pgid)
            && pgid != self_pgid
            && let Ok(raw) = i32::try_from(pgid)
            && let Err(err) = killpg(Pid::from_raw(raw), sig)
        {
            tracing::debug!(pgid, ?sig, "killpg child group: {err}");
        }
    }
    for &(pid, _) in &targets.pids {
        if !protected.contains(&pid)
            && let Ok(raw) = i32::try_from(pid)
            && let Err(err) = kill(Pid::from_raw(raw), sig)
        {
            tracing::debug!(pid, ?sig, "kill descendant: {err}");
        }
    }
}

/// Gracefully request termination of all processes descending from `seed_pids`
/// (plus their process groups when `include_seed_pgrps` is true) and return a
/// [`ProcessTreeSnapshot`] for safe escalation if any process survives.
///
/// Blocking: call off async worker threads when invoked from async code.
pub fn kill_tree_graceful(seed_pids: &[u32], include_seed_pgrps: bool) -> ProcessTreeSnapshot {
    let self_pid = std::process::id();
    let table = snapshot_os_table();
    let targets = collect_descendants(&table, seed_pids, include_seed_pgrps, self_pid);

    #[cfg(unix)]
    {
        let (protected, self_pgid_from_table) = protected_pids(&table, self_pid);
        let self_pgid = self_pgid_from_table
            .or_else(|| u32::try_from(nix::unistd::getpgrp().as_raw()).ok())
            .unwrap_or(self_pid);
        send_unix_signal(
            seed_pids,
            include_seed_pgrps,
            &targets,
            &[],
            nix::sys::signal::Signal::SIGTERM,
            &protected,
            self_pgid,
        );
        ProcessTreeSnapshot {
            pids: targets.pids,
            child_pgids: targets.child_pgids,
        }
    }

    #[cfg(windows)]
    {
        let mut snap_pids = Vec::with_capacity(targets.pids.len());
        let mut raw_pids = Vec::with_capacity(targets.pids.len());
        for (pid, _) in targets.pids {
            let created = tree_win::process_creation_time(pid);
            snap_pids.push((pid, created));
            raw_pids.push(pid);
        }
        tree_win::taskkill_graceful_pids(&raw_pids);
        ProcessTreeSnapshot { pids: snap_pids }
    }

    #[cfg(not(any(unix, windows)))]
    {
        drop(targets);
        ProcessTreeSnapshot::default()
    }
}

/// Forcefully terminate all processes descending from `seed_pids` (and, when
/// `previous` is provided, any start-time-verified survivors from an earlier
/// graceful snapshot plus their newly spawned descendants).
///
/// Blocking: call off async worker threads when invoked from async code.
pub fn kill_tree_force(
    seed_pids: &[u32],
    include_seed_pgrps: bool,
    previous: Option<&ProcessTreeSnapshot>,
) {
    let self_pid = std::process::id();
    let table = snapshot_os_table();

    #[cfg(windows)]
    let table = {
        let mut table = table;
        if let Some(prev) = previous {
            let needed: HashSet<u32> = prev.pids.iter().map(|&(pid, _)| pid).collect();
            for node in &mut table {
                if needed.contains(&node.pid) {
                    node.start_ticks = tree_win::process_creation_time(node.pid);
                }
            }
        }
        table
    };

    let mut combined_seeds: Vec<u32> = seed_pids.to_vec();
    if let Some(prev) = previous {
        combined_seeds.extend(filter_snapshot_for_force(&table, prev, self_pid));
    }
    combined_seeds.sort_unstable();
    combined_seeds.dedup();

    let targets = collect_descendants(&table, &combined_seeds, include_seed_pgrps, self_pid);

    #[cfg(unix)]
    {
        let (protected, self_pgid_from_table) = protected_pids(&table, self_pid);
        let self_pgid = self_pgid_from_table
            .or_else(|| u32::try_from(nix::unistd::getpgrp().as_raw()).ok())
            .unwrap_or(self_pid);
        let surviving_pgids: Vec<u32> = previous
            .map(|prev| {
                let alive_set: HashSet<u32> = targets.pids.iter().map(|&(p, _)| p).collect();
                prev.child_pgids
                    .iter()
                    .copied()
                    .filter(|pgid| {
                        !protected.contains(pgid)
                            && *pgid != self_pgid
                            && (alive_set.contains(pgid)
                                || table.iter().any(|n| n.pgid == Some(*pgid)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        send_unix_signal(
            seed_pids,
            include_seed_pgrps,
            &targets,
            &surviving_pgids,
            nix::sys::signal::Signal::SIGKILL,
            &protected,
            self_pgid,
        );
    }

    #[cfg(windows)]
    {
        for &(pid, _) in &targets.pids {
            tree_win::terminate_pid_force(pid);
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        drop(targets);
    }
}

/// Signal `pids` and all of their downward descendants (`include_seed_pgrps = false`),
/// safe for `GameWatch::stop` implementations where matched PIDs may share a
/// parent launcher's process group.
pub fn kill_pids_tree(pids: &[u32], force: bool) {
    if pids.is_empty() {
        return;
    }
    if force {
        kill_tree_force(pids, false, None);
    } else {
        let _snapshot = kill_tree_graceful(pids, false);
    }
}

/// Whether `pid` (or its process group on Unix) still has any live processes.
pub fn has_live_descendants(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    if super::group_alive(pid) {
        return true;
    }
    let self_pid = std::process::id();
    let table = snapshot_os_table();
    let targets = collect_descendants(&table, &[pid], cfg!(unix), self_pid);
    !targets.pids.is_empty()
}

/// Whether any verified process from `snapshot` (or `root_pid`'s process group)
/// is still alive.
#[cfg(unix)]
pub(super) fn snapshot_has_live(snapshot: &ProcessTreeSnapshot, root_pid: u32) -> bool {
    if root_pid != 0 && super::group_alive(root_pid) {
        return true;
    }
    if snapshot.is_empty() {
        return false;
    }
    let self_pid = std::process::id();
    let table = snapshot_os_table();
    !filter_snapshot_for_force(&table, snapshot, self_pid).is_empty()
}

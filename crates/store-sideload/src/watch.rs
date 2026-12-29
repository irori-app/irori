//! Session tracking for sideloaded games started through an external or
//! intermediate launcher (Flatpak launchers such as Prism Launcher, Playnite
//! links, or custom launcher commands).
//!
//! - On native Linux: scans `/proc` incrementally (inspecting only newly
//!   discovered PIDs), caches matched PIDs, and blocks in the kernel via
//!   `pidfd_open(2)` + `poll(2)` (`irori_core::process::wait_pids_exit`).
//! - Inside Irori's Flatpak sandbox: queries and signals host processes via
//!   `irori_core::host::{processes, signal}`, probing previously matched PIDs
//!   before falling back to a full scan.
//! - On Windows and macOS: reuses a single `sysinfo::System` instance across
//!   probes.

#[cfg(target_os = "linux")]
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use irori_core::GameWatch;
use irori_core::host::{self, HostProcess};
use parking_lot::Mutex;

/// Minimum trimmed character count required for a process match query.
pub(crate) const MIN_PROCESS_QUERY_LEN: usize = 3;

/// Wrappers and sandbox helpers excluded from process-name/command matching so
/// a `flatpak run ...` launcher wrapper is never mistaken for the game itself.
const IGNORED_WRAPPERS: &[&str] = &["flatpak", "flatpak-spawn", "bwrap", "xdg-dbus-proxy"];

/// What a [`SessionWatch`] looks for to tell whether the game is running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WatchTarget {
    Folder(String),
    Process(String),
}

impl WatchTarget {
    pub(crate) fn matches_local(
        &self,
        comm: Option<&str>,
        exe: Option<&Path>,
        cwd: Option<&Path>,
        cmd: &[String],
    ) -> bool {
        match self {
            WatchTarget::Folder(folder) => {
                if irori_core::exe_detect::auxiliary_process(exe, cmd) {
                    return false;
                }
                irori_core::process::runs_from(folder, exe, &[])
                    || irori_core::process::runs_from(folder, cwd, &[])
                    || irori_core::process::runs_from(folder, None, cmd)
            }
            WatchTarget::Process(query) => matches_process_query(query, comm, exe, cmd),
        }
    }

    pub(crate) fn matches_host(&self, process: &HostProcess) -> bool {
        let args = process.args();
        let exe = args.first().map(Path::new);
        let comm = exe.and_then(|p| p.file_name()).and_then(|n| n.to_str());
        match self {
            WatchTarget::Folder(folder) => {
                !irori_core::exe_detect::auxiliary_process(exe, &args)
                    && irori_core::process::runs_from(
                        folder,
                        exe,
                        std::slice::from_ref(&process.command_line),
                    )
            }
            WatchTarget::Process(query) => matches_process_query(
                query,
                comm,
                exe,
                std::slice::from_ref(&process.command_line),
            ),
        }
    }
}

fn basename_lower(raw: &str) -> String {
    raw.trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub(crate) fn is_ignored_wrapper_process(
    comm: Option<&str>,
    exe: Option<&Path>,
    cmd: &[String],
) -> bool {
    let is_wrapper = |name: &str| IGNORED_WRAPPERS.contains(&name);
    if comm.is_some_and(|c| is_wrapper(&basename_lower(c))) {
        return true;
    }
    if exe
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|n| is_wrapper(&n.to_ascii_lowercase()))
    {
        return true;
    }
    if let Some(first) = cmd.first() {
        let first_word = first.split_whitespace().next().unwrap_or(first);
        if is_wrapper(&basename_lower(first_word)) {
            return true;
        }
    }
    false
}

pub(crate) fn matches_process_query(
    query: &str,
    comm: Option<&str>,
    exe: Option<&Path>,
    cmd: &[String],
) -> bool {
    let needle = query.trim().to_ascii_lowercase();
    if needle.chars().count() < MIN_PROCESS_QUERY_LEN {
        return false;
    }
    if is_ignored_wrapper_process(comm, exe, cmd) {
        return false;
    }
    comm.is_some_and(|c| c.to_ascii_lowercase().contains(&needle))
        || exe
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_ascii_lowercase().contains(&needle))
        || cmd
            .iter()
            .any(|arg| arg.to_ascii_lowercase().contains(&needle))
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum PidMatch {
    Matched,
    /// Newly spawned PID that did not match on first sight; re-checked once in
    /// case it was mid-`fork`/`exec`, then settled.
    RecheckOnce,
    Unmatched,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct LinuxProcState {
    initialized: bool,
    seen: HashMap<u32, PidMatch>,
    matched: Vec<u32>,
}

/// Follows a sideloaded game by folder or process name/command line.
pub(crate) struct SessionWatch {
    target: WatchTarget,
    on_host: bool,
    host_pids: Mutex<Vec<u32>>,
    #[cfg(target_os = "linux")]
    linux: Mutex<LinuxProcState>,
    #[cfg(not(target_os = "linux"))]
    sys: Mutex<Option<sysinfo::System>>,
}

impl SessionWatch {
    pub(crate) fn folder(folder: impl Into<String>) -> Self {
        Self::new(WatchTarget::Folder(folder.into()))
    }

    pub(crate) fn process(query: impl Into<String>) -> Self {
        Self::new(WatchTarget::Process(query.into()))
    }

    fn new(target: WatchTarget) -> Self {
        Self {
            target,
            on_host: cfg!(target_os = "linux") && host::is_flatpak(),
            host_pids: Mutex::new(Vec::new()),
            #[cfg(target_os = "linux")]
            linux: Mutex::new(LinuxProcState::default()),
            #[cfg(not(target_os = "linux"))]
            sys: Mutex::new(None),
        }
    }

    fn find_on_host(&self) -> Vec<u32> {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return Vec::new();
        };
        let known = self.host_pids.lock().clone();
        if !known.is_empty()
            && let Ok(list) = runtime.block_on(host::processes(Some(&known)))
        {
            let alive: Vec<u32> = list
                .iter()
                .filter(|p| self.target.matches_host(p))
                .map(|p| p.pid)
                .collect();
            if !alive.is_empty() {
                *self.host_pids.lock() = alive.clone();
                return alive;
            }
        }
        let all = match runtime.block_on(host::processes(None)) {
            Ok(list) => list,
            Err(e) => {
                tracing::warn!("listing host processes for sideload watch: {e:#}");
                Vec::new()
            }
        };
        let found: Vec<u32> = all
            .iter()
            .filter(|p| self.target.matches_host(p))
            .map(|p| p.pid)
            .collect();
        *self.host_pids.lock() = found.clone();
        found
    }

    #[cfg(target_os = "linux")]
    fn find_local(&self) -> Vec<u32> {
        let self_pid = std::process::id();
        let mut state = self.linux.lock();
        let live = read_proc_pids();
        state.seen.retain(|pid, _| live.contains(pid));
        let first_scan = !state.initialized;
        state.initialized = true;
        for &pid in &live {
            if pid == self_pid {
                continue;
            }
            let prev = state.seen.get(&pid).copied();
            if matches!(prev, Some(PidMatch::Matched | PidMatch::Unmatched)) {
                continue;
            }
            let next = if proc_matches_target(pid, &self.target) {
                PidMatch::Matched
            } else if first_scan || prev == Some(PidMatch::RecheckOnce) {
                PidMatch::Unmatched
            } else {
                PidMatch::RecheckOnce
            };
            state.seen.insert(pid, next);
        }
        let LinuxProcState { seen, matched, .. } = &mut *state;
        matched.clear();
        matched.extend(
            seen.iter()
                .filter_map(|(&pid, &status)| (status == PidMatch::Matched).then_some(pid)),
        );
        matched.clone()
    }

    #[cfg(not(target_os = "linux"))]
    fn find_local(&self) -> Vec<u32> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let self_pid = std::process::id();
        let mut guard = self.sys.lock();
        let sys = match guard.as_mut() {
            Some(sys) => sys,
            None => match sysinfo::System::new() {
                Ok(sys) => guard.insert(sys),
                Err(e) => {
                    tracing::warn!("initializing sideload process watcher: {e}");
                    return Vec::new();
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
        sys.processes()
            .values()
            .filter(|p| {
                let pid = p.pid().as_u32();
                if pid == self_pid {
                    return false;
                }
                let cmd: Vec<String> = p
                    .cmd()
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
                let exe = irori_core::process::resolve_process_exe(pid, p.exe());
                let comm = p.name().to_str();
                self.target
                    .matches_local(comm, exe.as_deref(), p.cwd(), &cmd)
            })
            .map(|p| p.pid().as_u32())
            .collect()
    }

    fn find_pids(&self) -> Vec<u32> {
        if self.on_host {
            self.find_on_host()
        } else {
            self.find_local()
        }
    }
}

impl GameWatch for SessionWatch {
    fn running(&self) -> bool {
        !self.find_pids().is_empty()
    }

    fn stop(&self, force: bool) {
        let pids = self.find_pids();
        if pids.is_empty() {
            return;
        }
        if self.on_host {
            if let Ok(runtime) = tokio::runtime::Handle::try_current()
                && let Err(e) = runtime.block_on(host::signal(&pids, force))
            {
                tracing::warn!("signaling host sideload processes: {e:#}");
            }
            return;
        }
        #[cfg(unix)]
        {
            for pid in pids {
                irori_core::process::kill_group(pid, force);
            }
        }
        #[cfg(not(unix))]
        {
            use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate};
            let mut guard = self.sys.lock();
            let sys = match guard.as_mut() {
                Some(sys) => sys,
                None => match sysinfo::System::new() {
                    Ok(sys) => guard.insert(sys),
                    Err(e) => {
                        tracing::warn!("initializing sideload process stopper: {e}");
                        return;
                    }
                },
            };
            let wanted: Vec<Pid> = pids.iter().map(|&id| Pid::from_u32(id)).collect();
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&wanted),
                true,
                ProcessRefreshKind::nothing(),
            );
            for pid in wanted {
                if let Some(p) = sys.process(pid) {
                    if force {
                        p.kill();
                    } else if p.kill_with(sysinfo::Signal::Term).is_none() {
                        tracing::debug!("SIGTERM unsupported for sideload watched process {pid}");
                    }
                }
            }
        }
    }

    fn wait_for_exit(&self, _timeout: Duration) -> bool {
        #[cfg(target_os = "linux")]
        {
            if self.on_host {
                return false;
            }
            let pids = self.linux.lock().matched.clone();
            if pids.is_empty() {
                return false;
            }
            irori_core::process::wait_pids_exit(&pids, _timeout)
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    fn live_pids(&self) -> Vec<u32> {
        self.find_pids()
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
fn proc_matches_target(pid: u32, target: &WatchTarget) -> bool {
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|s| s.trim().to_string());
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
    let cmd: Vec<String> = std::fs::read(format!("/proc/{pid}/cmdline"))
        .ok()
        .map(|raw| {
            raw.split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect()
        })
        .unwrap_or_default();
    target.matches_local(comm.as_deref(), exe.as_deref(), cwd.as_deref(), &cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_query_matches_comm_exe_and_cmdline_case_insensitively() {
        assert!(matches_process_query(
            "java",
            Some("java"),
            Some(Path::new("/usr/lib/jvm/bin/java")),
            &[]
        ));
        assert!(matches_process_query(
            "minecraft",
            Some("java"),
            Some(Path::new("/usr/lib/jvm/bin/java")),
            &["-Dminecraft.launcher.brand=PrismLauncher".into()]
        ));
        assert!(matches_process_query(
            "hytaleclient",
            None,
            Some(Path::new("/app/bin/HytaleClient")),
            &[]
        ));
        assert!(!matches_process_query("ja", Some("java"), None, &[]));
    }

    #[test]
    fn process_query_ignores_flatpak_and_sandbox_wrappers() {
        assert!(!matches_process_query(
            "PrismLauncher",
            Some("flatpak"),
            Some(Path::new("/usr/bin/flatpak")),
            &[
                "flatpak".into(),
                "run".into(),
                "org.prismlauncher.PrismLauncher".into(),
            ]
        ));
        assert!(!matches_process_query(
            "PrismLauncher",
            Some("flatpak-spawn"),
            None,
            &[
                "flatpak-spawn".into(),
                "--host".into(),
                "flatpak".into(),
                "run".into(),
                "org.prismlauncher.PrismLauncher".into(),
            ]
        ));
        assert!(!matches_process_query(
            "PrismLauncher",
            Some("bwrap"),
            None,
            &[
                "bwrap".into(),
                "--bind".into(),
                "/var/app/PrismLauncher".into()
            ]
        ));
    }

    #[test]
    fn host_process_matching_supports_process_and_folder_targets() {
        let java = HostProcess { started: 100,
            pid: 42,
            command_line: "/app/jre/bin/java -Xmx4G -jar /home/u/.var/app/org.prismlauncher.PrismLauncher/data/instances/Survival/minecraft.jar".into(),
        };
        let flatpak_wrapper = HostProcess {
            started: 100,
            pid: 10,
            command_line: "flatpak run org.prismlauncher.PrismLauncher".into(),
        };
        let proc_target = WatchTarget::Process("minecraft.jar".into());
        assert!(proc_target.matches_host(&java));
        assert!(!proc_target.matches_host(&flatpak_wrapper));

        let folder_target = WatchTarget::Folder(
            "/home/u/.var/app/org.prismlauncher.PrismLauncher/data/instances/Survival".into(),
        );
        assert!(folder_target.matches_host(&java));
        assert!(!folder_target.matches_host(&flatpak_wrapper));
    }
}

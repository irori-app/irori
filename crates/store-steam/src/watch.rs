//! Following a Steam game after `steam://rungameid` hands it to the client.
//! The opener exits at once, so the game is found by its processes: on Linux
//! Steam starts every game under a "reaper" whose command line names the app
//! (`reaper SteamLaunch AppId=620 -- …`), on every system the game's own
//! processes run from its install folder, and while Steam updates or
//! validates the game before it starts, its manifest says so.
//!
//! Once processes were found, later checks look at those processes only and
//! fall back to a full scan when they are gone, so a long session costs one
//! lookup per check rather than a walk over every process on the computer.
//!
//! Inside a Flatpak Irori sees only its sandbox's processes, so the game's are
//! listed and stopped on the host (`irori_core::host`) instead.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use irori_core::GameWatch;
use irori_core::activity::ProcessId;
use irori_core::exe_detect::{auxiliary_process, auxiliary_program, wine_loader, wine_program};
use irori_core::host::{self, HostProcess};
use parking_lot::Mutex;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System, UpdateKind};

use crate::scan::{self, state};

/// Watch over one Steam game.
pub(crate) struct SteamGameWatch {
    app_id: String,
    install_path: String,
    manifest: PathBuf,
    /// The game's processes found by the last check.
    pids: Mutex<Identities>,
    unreadable: AtomicBool,
    preparing: AtomicBool,
    restarting: AtomicBool,
    since: u64,
    /// Whether any process belonging to the session has been observed yet.
    seen_any: AtomicBool,
    /// Whether the game's processes are the host's, Irori being a Flatpak.
    on_host: bool,
    /// Shared active-watch counter owned by `SteamStore`, decremented on drop.
    active_counter: Option<Arc<AtomicUsize>>,
}

impl Drop for SteamGameWatch {
    fn drop(&mut self) {
        if let Some(counter) = &self.active_counter {
            counter.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl SteamGameWatch {
    pub(crate) fn new(app_id: String, install_path: String, manifest: PathBuf) -> Self {
        Self {
            app_id,
            install_path,
            manifest,
            pids: Mutex::default(),
            unreadable: AtomicBool::new(false),
            preparing: AtomicBool::new(false),
            restarting: AtomicBool::new(false),
            since: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs().saturating_sub(2)),
            seen_any: AtomicBool::new(false),
            on_host: cfg!(target_os = "linux") && host::is_flatpak(),
            active_counter: None,
        }
    }

    pub(crate) fn with_active_counter(mut self, counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        self.active_counter = Some(counter);
        self
    }

    fn is_game_process(&self, exe: Option<&std::path::Path>, cmd: &[String]) -> bool {
        self.is_direct_process(exe, cmd)
            || (!auxiliary_process(exe, cmd) && runtime_target(&self.install_path, cmd))
    }

    fn is_game_host_process(&self, process: &HostProcess) -> bool {
        let cmd = process.args();
        self.is_direct_host_process(process)
            || (!auxiliary_process(None, &cmd) && runtime_target(&self.install_path, &cmd))
    }

    fn is_direct_process(&self, exe: Option<&std::path::Path>, cmd: &[String]) -> bool {
        is_direct_install_program(&self.install_path, exe, cmd)
    }

    fn is_direct_host_process(&self, process: &HostProcess) -> bool {
        let cmd = process.args();
        // Host ps joins arguments, including paths containing spaces.
        if cmd.iter().any(|arg| auxiliary_program(arg)) {
            return false;
        }
        is_direct_install_program(&self.install_path, None, &cmd)
            || command_line_starts_with_install_dir(&self.install_path, &process.command_line)
    }

    /// Only the session watcher discovers successors. Audio, focus and
    /// stop requests can only revalidate existing targets.
    fn scan(&self, subset: Option<&[u32]>, discover: bool) -> Option<Vec<ProcessId>> {
        if subset.is_some_and(<[u32]>::is_empty) {
            return Some(vec![]);
        }
        let mut found = Vec::new();
        let mut preparing = false;
        if self.on_host {
            let runtime = tokio::runtime::Handle::try_current().ok()?;
            let processes = runtime
                .block_on(host::processes(subset))
                .inspect_err(|e| tracing::warn!("listing Steam host processes: {e:#}"))
                .ok()?;
            for process in processes {
                if is_reaper_for(&self.app_id, &process.args()) {
                    preparing = true;
                } else if process.started >= self.since && self.is_game_host_process(&process) {
                    found.push(ProcessId {
                        pid: process.pid,
                        started: process.started,
                    });
                }
            }
        } else {
            let mut sys = System::new()
                .inspect_err(|e| tracing::warn!("listing local Steam processes: {e}"))
                .ok()?;
            let pids = subset.map(|ids| ids.iter().copied().map(Pid::from_u32).collect::<Vec<_>>());
            sys.refresh_processes_specifics(
                pids.as_deref()
                    .map_or(ProcessesToUpdate::All, ProcessesToUpdate::Some),
                true,
                ProcessRefreshKind::nothing()
                    .with_cmd(UpdateKind::Always)
                    .with_exe(UpdateKind::Always),
            );
            if subset.is_none() && sys.processes().is_empty() {
                return None;
            }
            for (pid, p) in sys.processes() {
                if p.start_time() < self.since || p.status() == sysinfo::ProcessStatus::Zombie {
                    continue;
                }
                let cmd: Vec<_> = p
                    .cmd()
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
                if is_reaper_for(&self.app_id, &cmd) {
                    preparing = true;
                } else {
                    let exe = irori_core::process::resolve_process_exe(pid.as_u32(), p.exe());
                    if self.is_game_process(exe.as_deref(), &cmd) {
                        found.push(ProcessId {
                            pid: pid.as_u32(),
                            started: p.start_time(),
                        });
                    }
                }
            }
        }
        if discover {
            self.preparing.store(preparing, Ordering::Relaxed);
        }
        found.sort_by_key(|id| (id.started, id.pid));
        Some(found)
    }

    fn refresh(&self) -> Option<bool> {
        let known = self.pids.lock().ids();
        if !known.is_empty() {
            let current = self.scan(Some(&known), true)?;
            if self.pids.lock().replace(current) {
                return Some(true);
            }
        }
        let all = self.scan(None, true)?;
        Some(self.pids.lock().replace(all))
    }

    fn validated(&self) -> Vec<ProcessId> {
        let known = self.pids.lock().ids();
        let mut live = self.scan(Some(&known), false).unwrap_or_default();
        let tracked = self.pids.lock();
        live.retain(|id| tracked.current.contains(id));
        live
    }
}

#[derive(Default)]
struct Identities {
    current: Vec<ProcessId>,
    starts: std::collections::HashMap<u32, u64>,
}

impl Identities {
    fn ids(&self) -> Vec<u32> {
        self.current.iter().map(|id| id.pid).collect()
    }
    fn replace(&mut self, mut found: Vec<ProcessId>) -> bool {
        found.retain(|id| {
            id.started > 0
                && id.pid > 0
                && *self.starts.entry(id.pid).or_insert(id.started) == id.started
        });
        self.current = found;
        !self.current.is_empty()
    }
}

impl GameWatch for SteamGameWatch {
    fn running(&self) -> bool {
        let found = self.refresh();
        self.unreadable.store(found.is_none(), Ordering::Relaxed);
        self.restarting.store(false, Ordering::Relaxed);
        if found == Some(true) {
            self.seen_any.store(true, Ordering::Relaxed);
            return true;
        }
        let flags = scan::manifest_flags(&self.manifest).unwrap_or_default();
        if self.seen_any.load(Ordering::Relaxed) {
            self.restarting.store(
                flags & (state::UPDATE_RUNNING | state::VALIDATING) != 0,
                Ordering::Relaxed,
            );
            return false;
        }
        // A reaper and the client manifest are preparation evidence only.
        self.preparing.load(Ordering::Relaxed) || flags & state::LAUNCHING_OR_RUNNING != 0
    }

    fn probe_failed(&self) -> bool {
        self.unreadable.load(Ordering::Relaxed)
    }
    fn restarting(&self) -> bool {
        self.restarting.load(Ordering::Relaxed)
    }
    fn process(&self) -> Option<ProcessId> {
        self.pids.lock().current.first().copied()
    }
    fn started(&self) -> bool {
        self.seen_any.load(Ordering::Relaxed)
    }

    fn stop(&self, force: bool) {
        let confirmed = self.validated();
        if confirmed.is_empty() {
            return;
        }
        if self.on_host {
            let pids: Vec<_> = confirmed.iter().map(|p| p.pid).collect();
            if let Ok(runtime) = tokio::runtime::Handle::try_current()
                && let Err(e) = runtime.block_on(host::signal(&pids, force))
            {
                tracing::warn!("stopping the game's host processes: {e:#}");
            }
            return;
        }
        let Ok(mut sys) =
            System::new().inspect_err(|e| tracing::warn!("listing Steam processes to stop: {e}"))
        else {
            return;
        };
        let pids: Vec<_> = confirmed.iter().map(|p| Pid::from_u32(p.pid)).collect();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing(),
        );
        for id in confirmed {
            if let Some(process) = sys.process(Pid::from_u32(id.pid))
                && process.start_time() == id.started
                && (force || !process.kill_with(Signal::Term).unwrap_or(false))
            {
                process.kill();
            }
        }
    }

    fn wait_for_exit(&self, timeout: std::time::Duration) -> bool {
        if self.on_host {
            return false;
        }
        let pids = self.pids.lock().ids();
        !pids.is_empty() && irori_core::process::wait_pids_exit(&pids, timeout)
    }

    fn live_pids(&self) -> Vec<u32> {
        self.validated().iter().map(|id| id.pid).collect()
    }
}

/// An interpreter can be the game. An arbitrary process with a path
/// argument, Steam itself, the reaper and Proton's wrappers cannot.
pub(crate) fn runtime_target(install: &str, cmd: &[String]) -> bool {
    let Some(program) = cmd.first() else {
        return false;
    };
    let name = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut args = cmd.iter().skip(1);
    let target = match name.trim_end_matches(".exe") {
        "java" | "javaw" => args.find(|s| *s == "-jar").and_then(|_| args.next()),
        "python" | "python3" | "pythonw" | "bash" | "sh" | "mono" => {
            args.find(|s| !s.starts_with('-'))
        }
        _ => None,
    };
    target.is_some_and(|arg| !auxiliary_program(arg) && path_matches_install_prefix(arg, install))
}

/// Whether `cmd` is the command line of the reaper Steam runs a game under
/// (Linux): `reaper SteamLaunch AppId=<app_id> -- …`, matched on the whole
/// ID so app 440 doesn't match 4400.
fn is_reaper_for(app_id: &str, cmd: &[String]) -> bool {
    let is_reaper = cmd.first().is_some_and(|program| {
        std::path::Path::new(program)
            .file_name()
            .is_some_and(|name| name == "reaper")
    });
    if !is_reaper || !cmd.iter().any(|a| a == "SteamLaunch") {
        return false;
    }
    let wanted = format!("AppId={app_id}");
    let steams = || cmd.iter().take_while(|a| *a != "--");
    // Before some launches Steam runs the game's install script under the
    // same reaper, marked `Install=1`.
    steams().any(|a| *a == wanted) && !steams().any(|a| a == "Install=1")
}

fn path_matches_install_prefix(candidate: &str, install_path: &str) -> bool {
    let normalize = |s: &str| s.replace('\\', "/").to_lowercase();
    let folder = normalize(install_path.trim_end_matches(['\\', '/']));
    if folder.len() < 6 {
        return false;
    }
    let n = normalize(candidate);
    // `install_path` is a directory, so a child executable always follows it
    // with `/` (never a bare space, which would falsely match sibling games
    // like `Hades II` against `Hades`).
    let matches_tail = |rest: &str| rest.is_empty() || rest.starts_with('/');
    if let Some(rest) = n.strip_prefix(&folder)
        && matches_tail(rest)
    {
        return true;
    }
    let tail_no_drive = folder.split_once(':').map_or(folder.as_str(), |(_, r)| r);
    if !tail_no_drive.is_empty()
        && n.len() >= 2
        && n.as_bytes()[0].is_ascii_alphabetic()
        && n.as_bytes()[1] == b':'
        && let Some(rest) = n.get(2..).and_then(|s| s.strip_prefix(tail_no_drive))
        && matches_tail(rest)
    {
        return true;
    }
    // Wine/CrossOver bottles map `<bottle>/drive_c/...` to `C:\...`.
    if let Some((_, drive_c_tail)) = folder.split_once("/drive_c/")
        && !drive_c_tail.is_empty()
        && let Some(rest) = n
            .strip_prefix("c:/")
            .and_then(|s| s.strip_prefix(drive_c_tail))
        && matches_tail(rest)
    {
        return true;
    }
    let Some((_, common_tail)) = folder.split_once("/steamapps/common/") else {
        return false;
    };
    if common_tail.is_empty() {
        return false;
    }
    let marker = format!("/steamapps/common/{common_tail}");
    if let Some((_, rest)) = n.split_once(&marker)
        && !n.starts_with("c:/windows/")
        && !n.contains("/ubuntu12_32/")
        && !n.contains("/steamrt")
        && !n.contains("/pressure-vessel/")
        && !n.contains(" -- ")
        && matches_tail(rest)
    {
        return true;
    }
    false
}

/// Whether the process's own executable (`exe` or `cmd[0]`, or the launched
/// `.exe` argument passed to `wine64-preloader` / `wineloader` on macOS, not a
/// trailing argument passed to `reaper`, `pv-adverb`, `proton` or Wine's
/// `steam.exe`) lives inside `install_path` (including Proton's
/// `S:\steamapps\common\...` and bottle `C:\...\steamapps\common\...` mounts).
pub(crate) fn is_direct_install_program(
    install_path: &str,
    exe: Option<&std::path::Path>,
    cmd: &[String],
) -> bool {
    if auxiliary_process(exe, cmd) {
        return false;
    }
    if exe.is_some_and(|e| path_matches_install_prefix(&e.to_string_lossy(), install_path))
        || cmd
            .first()
            .is_some_and(|a| path_matches_install_prefix(a, install_path))
    {
        return true;
    }
    let wine_host = exe.is_some_and(|e| wine_loader(&e.to_string_lossy()))
        || cmd.first().is_some_and(|a| wine_loader(a));
    wine_host && wine_program(cmd).is_some_and(|arg| path_matches_install_prefix(arg, install_path))
}

fn command_line_starts_with_install_dir(install_path: &str, command_line: &str) -> bool {
    path_matches_install_prefix(command_line, install_path)
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;

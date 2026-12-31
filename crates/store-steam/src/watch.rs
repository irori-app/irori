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
//! listed and stopped on the host (`irori_core_io::host`) instead.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use irori_core::GameWatch;
use irori_core_io::host::{self, HostProcess};
use parking_lot::Mutex;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System, UpdateKind};

use crate::scan::{self, state};

/// How [`SteamGameWatch`] observes a Steam game's processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchMode {
    /// Native process inspection via `sysinfo`.
    Local,
    /// Host process inspection via `flatpak-spawn --host ps`.
    HostProcesses,
    /// Flatpak sandbox without `org.freedesktop.Flatpak` host-spawn access:
    /// track session state solely through Steam's `appmanifest_<id>.acf` flags.
    ManifestOnly,
}

/// Watch over one Steam game.
pub(crate) struct SteamGameWatch {
    app_id: String,
    install_path: String,
    manifest: PathBuf,
    /// The game's processes found by the last check.
    pids: Mutex<Vec<Pid>>,
    /// Whether any process belonging to the session has been observed yet.
    seen_any: AtomicBool,
    /// Whether an executable inside [`Self::install_path`] itself has started.
    seen_direct: AtomicBool,
    /// How this watch observes the game's lifecycle.
    mode: WatchMode,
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
        let mode = if cfg!(target_os = "linux") && host::is_flatpak() {
            WatchMode::HostProcesses
        } else {
            WatchMode::Local
        };
        Self {
            app_id,
            install_path,
            manifest,
            pids: Mutex::new(Vec::new()),
            seen_any: AtomicBool::new(false),
            seen_direct: AtomicBool::new(false),
            mode,
            active_counter: None,
        }
    }

    /// Record whether host process inspection (`flatpak-spawn --host ps`) is
    /// permitted when running inside a Linux Flatpak. When `false`, the watch
    /// stays in [`WatchMode::ManifestOnly`] so it never spawns failing host
    /// process probes on every poll tick.
    pub(crate) fn with_host_processes(mut self, host_processes: bool) -> Self {
        if self.mode == WatchMode::HostProcesses && !host_processes {
            self.mode = WatchMode::ManifestOnly;
        }
        self
    }

    #[cfg(test)]
    fn manifest_only(mut self) -> Self {
        self.mode = WatchMode::ManifestOnly;
        self
    }

    pub(crate) fn with_active_counter(mut self, counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        self.active_counter = Some(counter);
        self
    }

    /// Whether the process with this command line and program belongs to
    /// the game.
    fn is_game_process(&self, exe: Option<&std::path::Path>, cmd: &[String]) -> bool {
        is_reaper_for(&self.app_id, cmd)
            || is_direct_install_program(&self.install_path, exe, cmd)
            || irori_core_io::process::runs_from(&self.install_path, exe, cmd)
    }

    /// Whether the host process belongs to the game. `ps` joins the
    /// arguments with spaces, so the reaper is matched on the split line and
    /// the install folder, which may hold spaces, on the whole of it.
    fn is_game_host_process(&self, process: &HostProcess) -> bool {
        is_reaper_for(&self.app_id, &process.args())
            || irori_core_io::process::runs_from(
                &self.install_path,
                None,
                std::slice::from_ref(&process.command_line),
            )
    }

    fn is_direct_process(&self, exe: Option<&std::path::Path>, cmd: &[String]) -> bool {
        is_direct_install_program(&self.install_path, exe, cmd)
    }

    fn is_direct_host_process(&self, process: &HostProcess) -> bool {
        is_direct_install_program(&self.install_path, None, &process.args())
            || command_line_starts_with_install_dir(&self.install_path, &process.command_line)
    }

    /// Scan processes for the session. When `allow_direct_narrowing` is true
    /// and a process running directly from [`Self::install_path`] has already
    /// appeared, subsequent polls only track direct game executables so
    /// `reaper`/`wineserver` teardown does not delay exit detection.
    fn find(&self, allow_direct_narrowing: bool) -> Vec<Pid> {
        let found = match self.mode {
            WatchMode::HostProcesses => self.find_on_host(allow_direct_narrowing),
            WatchMode::Local => self.find_local(allow_direct_narrowing),
            WatchMode::ManifestOnly => Vec::new(),
        };
        if allow_direct_narrowing && !found.is_empty() {
            self.seen_any.store(true, Ordering::Relaxed);
        }
        found
    }

    fn select_pids<T>(
        &self,
        allow_direct_narrowing: bool,
        known: &[u32],
        scan: impl Fn(Option<&[u32]>) -> T,
        pick: impl Fn(&T, bool) -> Vec<Pid>,
    ) -> Vec<Pid> {
        let direct_only = allow_direct_narrowing && self.seen_direct.load(Ordering::Relaxed);
        if allow_direct_narrowing && direct_only && !known.is_empty() {
            let alive = pick(&scan(Some(known)), true);
            if !alive.is_empty() {
                *self.pids.lock() = alive.clone();
                return alive;
            }
        }
        let all = scan(None);
        if !allow_direct_narrowing {
            return pick(&all, false);
        }
        if direct_only {
            let found = pick(&all, true);
            *self.pids.lock() = found.clone();
            return found;
        }
        let direct = pick(&all, true);
        if !direct.is_empty() {
            self.seen_direct.store(true, Ordering::Relaxed);
            *self.pids.lock() = direct.clone();
            return direct;
        }
        let found = pick(&all, false);
        *self.pids.lock() = found.clone();
        found
    }

    fn find_local(&self, allow_direct_narrowing: bool) -> Vec<Pid> {
        let known: Vec<u32> = self.pids.lock().iter().map(|p| p.as_u32()).collect();
        let refresh = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always);
        self.select_pids(
            allow_direct_narrowing,
            &known,
            |subset| {
                let mut sys = System::new()
                    .inspect_err(|e| tracing::warn!("listing local Steam processes: {e}"))
                    .ok()?;
                match subset {
                    Some(ids) => {
                        let pids: Vec<Pid> = ids.iter().map(|&id| Pid::from_u32(id)).collect();
                        sys.refresh_processes_specifics(
                            ProcessesToUpdate::Some(&pids),
                            true,
                            refresh,
                        );
                    }
                    None => {
                        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
                    }
                }
                Some(sys)
            },
            |sys, direct| {
                sys.as_ref()
                    .map_or_else(Vec::new, |sys| self.matching(sys, direct))
            },
        )
    }

    /// [`Self::find_local`] among the host's processes. Runs on a blocking
    /// thread of the backend's runtime, as every check of a watch does.
    fn find_on_host(&self, allow_direct_narrowing: bool) -> Vec<Pid> {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return Vec::new();
        };
        let known: Vec<u32> = self.pids.lock().iter().map(|p| p.as_u32()).collect();
        self.select_pids(
            allow_direct_narrowing,
            &known,
            |subset| match runtime.block_on(host::processes(subset)) {
                Ok(processes) => processes,
                Err(e) => {
                    tracing::warn!("listing the host's processes: {e:#}");
                    Vec::new()
                }
            },
            |processes, direct| {
                processes
                    .iter()
                    .filter(|p| {
                        if direct {
                            self.is_direct_host_process(p)
                        } else {
                            self.is_game_host_process(p)
                        }
                    })
                    .map(|p| Pid::from_u32(p.pid))
                    .collect()
            },
        )
    }

    fn matching(&self, sys: &System, direct_only: bool) -> Vec<Pid> {
        sys.processes()
            .iter()
            .filter(|(pid, p)| {
                let cmd: Vec<String> = p
                    .cmd()
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
                let exe = irori_core_io::process::resolve_process_exe(pid.as_u32(), p.exe());
                if direct_only {
                    self.is_direct_process(exe.as_deref(), &cmd)
                } else {
                    self.is_game_process(exe.as_deref(), &cmd)
                }
            })
            .map(|(pid, _)| *pid)
            .collect()
    }
}

impl GameWatch for SteamGameWatch {
    fn running(&self) -> bool {
        if self.mode == WatchMode::ManifestOnly {
            let flags = scan::manifest_flags(&self.manifest).unwrap_or(0);
            if flags & state::APP_RUNNING != 0 {
                self.seen_any.store(true, Ordering::Relaxed);
            }
            return flags & state::LAUNCHING_OR_RUNNING != 0;
        }
        if !self.find(true).is_empty() {
            return true;
        }
        if self.seen_any.load(Ordering::Relaxed) {
            return false;
        }
        // Before any game process has appeared, a launch-time update or
        // validation shows in the manifest.
        scan::manifest_flags(&self.manifest)
            .is_some_and(|flags| flags & state::LAUNCHING_OR_RUNNING != 0)
    }

    fn started(&self) -> bool {
        self.seen_any.load(Ordering::Relaxed)
    }

    /// Ends the reaper and the game's processes. The Steam client itself
    /// never matches, so it keeps running.
    fn stop(&self, force: bool) {
        if self.mode == WatchMode::ManifestOnly {
            tracing::info!(
                app_id = %self.app_id,
                "cannot stop host Steam game from Flatpak without org.freedesktop.Flatpak host-spawn access"
            );
            return;
        }
        let pids = self.find(false);
        if self.mode == WatchMode::HostProcesses {
            let pids: Vec<u32> = pids.iter().map(|p| p.as_u32()).collect();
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
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing(),
        );
        for pid in pids {
            if let Some(process) = sys.process(pid) {
                // Windows has no polite signal; terminating is the only stop.
                let sent = (!force)
                    .then(|| process.kill_with(Signal::Term))
                    .flatten()
                    .unwrap_or(false);
                if !sent {
                    process.kill();
                }
            }
        }
    }

    fn wait_for_exit(&self, timeout: std::time::Duration) -> bool {
        if self.mode != WatchMode::Local || !self.seen_direct.load(Ordering::Relaxed) {
            return false;
        }
        let pids: Vec<u32> = self.pids.lock().iter().map(|p| p.as_u32()).collect();
        irori_core_io::process::wait_pids_exit(&pids, timeout)
    }

    fn live_pids(&self) -> Vec<u32> {
        self.find(false).into_iter().map(|p| p.as_u32()).collect()
    }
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

/// Whether `program` is a Wine/CrossOver loader executable whose first Windows
/// executable argument is the actual game process (macOS Wine/CrossOver/GPTK).
fn is_wine_loader(program: &str) -> bool {
    let trimmed = program.trim().trim_matches('"');
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    matches!(
        name.to_ascii_lowercase().as_str(),
        "wine" | "wine64" | "wine-preloader" | "wine64-preloader" | "wineloader" | "wineloader64"
    )
}

/// Whether the process's own executable (`exe` or `cmd[0]`, or the launched
/// `.exe` argument passed to `wine64-preloader` / `wineloader` on macOS, not a
/// trailing argument passed to `reaper`, `pv-adverb`, `proton` or Wine's
/// `steam.exe`) lives inside `install_path` (including Proton's
/// `S:\steamapps\common\...` and bottle `C:\...\steamapps\common\...` mounts).
fn is_direct_install_program(
    install_path: &str,
    exe: Option<&std::path::Path>,
    cmd: &[String],
) -> bool {
    if exe.is_some_and(|e| path_matches_install_prefix(&e.to_string_lossy(), install_path))
        || cmd
            .first()
            .is_some_and(|a| path_matches_install_prefix(a, install_path))
    {
        return true;
    }
    let wine_host = exe.is_some_and(|e| is_wine_loader(&e.to_string_lossy()))
        || cmd.first().is_some_and(|a| is_wine_loader(a));
    if wine_host {
        let mut iter = cmd.iter().skip(1);
        while let Some(arg) = iter.next() {
            if arg == "--bottle" {
                let _ = iter.next();
                continue;
            }
            if arg.starts_with('-') {
                continue;
            }
            // The first non-flag program argument handed to the Wine loader is
            // the Windows executable being started.
            return path_matches_install_prefix(arg, install_path);
        }
    }
    false
}

fn command_line_starts_with_install_dir(install_path: &str, command_line: &str) -> bool {
    path_matches_install_prefix(command_line, install_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split(' ').map(String::from).collect()
    }

    #[test]
    fn recognises_the_reaper_of_one_app() {
        let reaper = args(
            "/home/u/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=440 -- /home/u/.local/share/Steam/ubuntu12_32/steam-launch-wrapper -- hl2.sh",
        );
        assert!(is_reaper_for("440", &reaper));
        assert!(!is_reaper_for("4400", &reaper));
        assert!(!is_reaper_for("44", &reaper));
        // The game's own arguments after `--` don't count.
        assert!(!is_reaper_for(
            "620",
            &args("reaper SteamLaunch AppId=440 -- game AppId=620")
        ));
        assert!(!is_reaper_for("440", &args("steam SteamLaunch AppId=440")));
    }

    #[test]
    fn steams_install_script_is_not_the_game() {
        // Run under the game's reaper before the game, it ends seconds before
        // the game starts: following it ends the session (and takes the mods
        // out) under the game's feet.
        assert!(!is_reaper_for(
            "489830",
            &args(
                "/home/u/.local/share/Steam/steamrt64/reaper SteamLaunch AppId=489830 Install=1 -- proton run iscriptevaluator.exe"
            )
        ));
    }

    #[test]
    fn recognises_the_game_among_host_processes() {
        let watch = SteamGameWatch::new(
            "440".into(),
            "/home/u/.local/share/Steam/steamapps/common/Team Fortress 2".into(),
            PathBuf::from("/nonexistent/appmanifest_440.acf"),
        );
        let process = |command_line: &str| HostProcess {
            pid: 7,
            command_line: command_line.into(),
        };
        assert!(watch.is_game_host_process(&process(
            "/home/u/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=440 -- hl2.sh"
        )));
        // A folder holding spaces matches on the whole command line.
        assert!(watch.is_game_host_process(&process(
            "/home/u/.local/share/Steam/steamapps/common/Team Fortress 2/tf_linux64 -game tf"
        )));
        assert!(!watch.is_game_host_process(&process(
            "/home/u/.local/share/Steam/ubuntu12_32/steam -silent"
        )));
    }

    #[test]
    fn follows_the_manifest_while_steam_prepares_the_launch() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("appmanifest_620.acf");
        let watch = SteamGameWatch::new(
            "620".into(),
            dir.path()
                .join("no such game folder")
                .to_string_lossy()
                .into_owned(),
            manifest.clone(),
        );
        let write = |flags: u64| {
            std::fs::write(
                &manifest,
                format!("\"AppState\" {{ \"appid\" \"620\" \"StateFlags\" \"{flags}\" }}"),
            )
            .unwrap()
        };
        write(state::FULLY_INSTALLED | state::UPDATE_RUNNING);
        assert!(watch.running());
        write(state::FULLY_INSTALLED | state::APP_RUNNING);
        assert!(watch.running());
        // A pending update alone is not a launch.
        write(state::FULLY_INSTALLED | 2);
        assert!(!watch.running());
    }

    #[test]
    fn manifest_only_watch_tracks_lifecycle_without_host_process_probes() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("appmanifest_620.acf");
        let watch = SteamGameWatch::new(
            "620".into(),
            dir.path().to_string_lossy().into_owned(),
            manifest.clone(),
        )
        .manifest_only();
        let write = |flags: u64| {
            std::fs::write(
                &manifest,
                format!("\"AppState\" {{ \"appid\" \"620\" \"StateFlags\" \"{flags}\" }}"),
            )
            .unwrap()
        };

        // Pre-launch update/validation keeps watch running without marking started.
        write(state::FULLY_INSTALLED | state::UPDATE_RUNNING);
        assert!(watch.running());
        assert!(!watch.started());
        assert!(watch.live_pids().is_empty());

        // APP_RUNNING promotes the session to started.
        write(state::FULLY_INSTALLED | state::APP_RUNNING);
        assert!(watch.running());
        assert!(watch.started());

        // Once Steam clears APP_RUNNING, the session ends cleanly.
        write(state::FULLY_INSTALLED);
        assert!(!watch.running());
    }

    #[test]
    fn distinguishes_direct_game_executables_from_steam_and_proton_wrappers() {
        let install = "/mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls";

        assert!(is_direct_install_program(
            install,
            None,
            &[r"S:\steamapps\common\BangOnBalls\BoB.exe".into()],
        ));
        assert!(is_direct_install_program(
            install,
            None,
            &[
                r"S:\steamapps\common\BangOnBalls\BoB\Binaries\Win64\BoB-Win64-Shipping.exe".into(),
                "BoB".into(),
            ],
        ));
        assert!(is_direct_install_program(
            install,
            Some(std::path::Path::new(
                "/mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls/BoB.x86_64"
            )),
            &["BoB.x86_64".into()],
        ));

        assert!(!is_direct_install_program(
            install,
            Some(std::path::Path::new(
                "/home/u/.local/share/Steam/ubuntu12_32/reaper"
            )),
            &args(
                "/home/u/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=1227650 -- /mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls/BoB.exe",
            ),
        ));
        assert!(!is_direct_install_program(
            install,
            Some(std::path::Path::new("/usr/bin/python3")),
            &args(
                "python3 /home/u/.local/share/Steam/compatibilitytools.d/Proton/proton waitforexitandrun /mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls/BoB.exe",
            ),
        ));
        assert!(!is_direct_install_program(
            install,
            None,
            &args(
                r"c:\windows\system32\steam.exe /mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls/BoB.exe",
            ),
        ));
        assert!(!is_direct_install_program(
            install,
            None,
            &[r"S:\steamapps\common\BangOnBalls2\Game.exe".into()],
        ));
    }

    #[test]
    fn recognises_macos_wine_and_crossover_bottle_game_executables() {
        let bottle_install = "/Users/me/Library/Application Support/CrossOver/Bottles/Steam/drive_c/Program Files (x86)/Steam/steamapps/common/Hades";
        let watch = SteamGameWatch::new(
            "1145360".into(),
            bottle_install.into(),
            PathBuf::from("/nonexistent/appmanifest_1145360.acf"),
        );

        // wine64-preloader replacing argv[0] with Windows .exe path.
        assert!(watch.is_direct_process(
            Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
            &[r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe".into()],
        ));
        assert!(watch.is_game_process(
            Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
            &[r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe".into()],
        ));

        // CrossOver wineloader keeping loader in argv[0] and game .exe in argv[1].
        assert!(
            watch.is_direct_process(
                Some(std::path::Path::new(
                    "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wineloader"
                )),
                &[
                    "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wineloader"
                        .into(),
                    "--bottle".into(),
                    "Steam".into(),
                    r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe".into(),
                    "-dx11".into(),
                ],
            )
        );

        // Windows Steam itself inside the same bottle must NOT match the game.
        assert!(!watch.is_direct_process(
            Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
            &[r"C:\Program Files (x86)\Steam\steam.exe".into()],
        ));
        assert!(!watch.is_game_process(
            Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
            &[r"C:\Program Files (x86)\Steam\steam.exe".into()],
        ));

        // Another game in the same bottle must NOT match.
        assert!(!watch.is_direct_process(
            Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
            &[r"C:\Program Files (x86)\Steam\steamapps\common\Hades II\Ship\Hades2.exe".into()],
        ));
    }
}

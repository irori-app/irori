//! Process watcher for games handed off to GOG Galaxy on Windows.
//!
//! `GalaxyClient.exe` receives `/path="<install folder>"` on its own command
//! line and often stays alive after the game exits. Matching only the process
//! executable path (`p.exe()`) inside the install folder, and never inspecting
//! command-line arguments, prevents falsely tracking or terminating Galaxy
//! itself.

use std::path::Path;

use irori_core::GameWatch;
use parking_lot::Mutex;
use sysinfo::{Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// GOG Galaxy's own binaries, never treated as a game process.
const GALAXY_BINARIES: &[&str] = &[
    "galaxyclient.exe",
    "galaxyclient helper.exe",
    "galaxyclientservice.exe",
    "galaxycommunication.exe",
];

/// Follows a game launched through `GalaxyClient.exe` by the processes whose
/// executable lives inside the game's install folder.
pub(crate) struct GalaxyFolderWatch {
    folder: String,
    sys: Mutex<Option<System>>,
}

impl GalaxyFolderWatch {
    pub(crate) fn new(folder: impl Into<String>) -> Self {
        Self {
            folder: folder.into(),
            sys: Mutex::new(None),
        }
    }

    fn with_refreshed<T>(&self, default: T, f: impl FnOnce(&System) -> T) -> T {
        let mut guard = self.sys.lock();
        let sys = match guard.as_mut() {
            Some(sys) => sys,
            None => match System::new() {
                Ok(sys) => guard.insert(sys),
                Err(e) => {
                    tracing::warn!("initializing GOG Galaxy process watcher: {e}");
                    return default;
                }
            },
        };
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
        );
        f(sys)
    }

    fn runs_here(&self, p: &Process) -> bool {
        matches_game_exe(&self.folder, p.exe())
    }
}

/// Whether `exe` belongs to a game process inside `folder` (excluding GOG
/// Galaxy's own client binaries and ignoring command-line arguments).
pub(crate) fn matches_game_exe(folder: &str, exe: Option<&Path>) -> bool {
    let Some(exe) = exe else {
        return false;
    };
    let lossy = exe.to_string_lossy();
    if irori_core::exe_detect::auxiliary_program(&lossy) {
        return false;
    }
    if let Some(name) = lossy
        .rsplit(['/', '\\'])
        .next()
        .map(str::to_ascii_lowercase)
        && GALAXY_BINARIES.contains(&name.as_str())
    {
        return false;
    }
    irori_core::process::runs_from(folder, Some(exe), &[])
}

impl GameWatch for GalaxyFolderWatch {
    fn running(&self) -> bool {
        self.with_refreshed(false, |sys| {
            sys.processes().values().any(|p| self.runs_here(p))
        })
    }

    fn stop(&self, force: bool) {
        self.with_refreshed((), |sys| {
            for p in sys.processes().values() {
                if self.runs_here(p) {
                    if force {
                        p.kill();
                    } else {
                        let _ = p.kill_with(sysinfo::Signal::Term);
                    }
                }
            }
        });
    }

    fn live_pids(&self) -> Vec<u32> {
        self.with_refreshed(Vec::new(), |sys| {
            sys.processes()
                .values()
                .filter(|p| self.runs_here(p))
                .map(|p| p.pid().as_u32())
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_game_exe_inside_install_folder() {
        let folder = r"C:\Users\DavidMomu\Games\The Walking Dead The Telltale Definitive Series";
        assert!(matches_game_exe(
            folder,
            Some(Path::new(
                r"C:\Users\DavidMomu\Games\The Walking Dead The Telltale Definitive Series\WDC.exe"
            ))
        ));
        assert!(matches_game_exe(
            folder,
            Some(Path::new(
                r"c:\users\davidmomu\games\the walking dead the telltale definitive series\bin\sub.exe"
            ))
        ));
        assert!(!matches_game_exe(
            folder,
            Some(Path::new(
                r"C:\Program Files (x86)\GOG Galaxy\GalaxyClient.exe"
            ))
        ));
        assert!(!matches_game_exe(
            folder,
            Some(Path::new(
                r"C:\Users\DavidMomu\Games\The Walking Dead The Telltale Definitive Series\GalaxyClient.exe"
            ))
        ));
        assert!(!matches_game_exe(folder, None));
    }
}

//! Games GOG Galaxy installed on Windows, so they show as installed in
//! Irori without being downloaded again. Galaxy lists them in
//! `HKLM\SOFTWARE\WOW6432Node\GOG.com\Games\<id>` (`gameID`, `path`), and
//! each folder holds the `goggame-<id>.info` the usual import reads. After
//! each refresh, an owned game Irori has no install of is imported from
//! its Galaxy folder once per folder: a folder that didn't import (moved,
//! half uninstalled) isn't read again. Nothing of Galaxy's is written.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Duration;

use anyhow::Result;
use irori_core::{
    InstallPlatform,
    cmd_spec::{CommandSpec, ConsoleWindow, windows_arg},
};
use irori_core_io::json_store;
use irori_settings_schema::GogLaunchMode;
use serde::{Deserialize, Serialize};

use crate::GogStore;

/// How long to wait for a direct `GalaxyClient.exe` invocation to exit before
/// detaching it from Irori. Its exit status is only logged (see
/// [`GalaxyOpener::open`]).
const DIRECT_LAUNCH_WAIT: Duration = Duration::from_millis(1500);

/// How a GOG Galaxy handoff command is executed.
#[derive(Default)]
pub(crate) struct GalaxyOpener {
    /// When `Some`, record commands without spawning processes (offline tests).
    #[cfg(test)]
    recorded: parking_lot::Mutex<Option<Vec<CommandSpec>>>,
}

impl GalaxyOpener {
    /// Start `command`. Only failing to start `GalaxyClient.exe` is an error:
    /// it can exit at once with `-1` although Galaxy goes on to start the game
    /// (seen on Windows 11 with Galaxy 2.0 already running), so an early exit
    /// status is only returned for the log, and the folder watch decides
    /// whether the game ran.
    pub(crate) async fn open(&self, command: &CommandSpec) -> Result<Option<ExitStatus>> {
        #[cfg(test)]
        if let Some(list) = self.recorded.lock().as_mut() {
            list.push(command.clone());
            return Ok(None);
        }
        irori_core_io::process::start_detached_within(command, DIRECT_LAUNCH_WAIT).await
    }

    #[cfg(test)]
    pub(crate) fn recorded_slot(&self) -> parking_lot::MutexGuard<'_, Option<Vec<CommandSpec>>> {
        self.recorded.lock()
    }

    #[cfg(test)]
    pub(crate) fn take_recorded(&self) -> Vec<CommandSpec> {
        self.recorded.lock().as_ref().cloned().unwrap_or_default()
    }
}

/// One game Galaxy lists as installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GalaxyInstall {
    pub app_name: String,
    pub path: PathBuf,
}

impl GalaxyInstall {
    fn key(&self) -> String {
        format!("{}|{}", self.app_name, self.path.display())
    }
}

/// The Galaxy installs to import: owned, not installed in Irori, and not
/// tried before at that folder.
pub(crate) fn to_import(
    found: Vec<GalaxyInstall>,
    owned: impl Fn(&str) -> bool,
    installed: impl Fn(&str) -> bool,
    tried: &BTreeSet<String>,
) -> Vec<GalaxyInstall> {
    found
        .into_iter()
        .filter(|g| owned(&g.app_name) && !installed(&g.app_name) && !tried.contains(&g.key()))
        .collect()
}

/// The folders already tried.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Tried {
    installs: BTreeSet<String>,
}

#[cfg(windows)]
fn read_registry() -> Vec<GalaxyInstall> {
    use windows_registry::LOCAL_MACHINE;
    let Ok(games) = LOCAL_MACHINE.open(r"SOFTWARE\WOW6432Node\GOG.com\Games") else {
        return Vec::new();
    };
    let Ok(ids) = games.keys() else {
        return Vec::new();
    };
    ids.filter_map(|id| {
        let key = games.open(&id).ok()?;
        let app_name = key.get_string("gameID").unwrap_or(id);
        let path = PathBuf::from(key.get_string("path").ok()?);
        (app_name.chars().all(|c| c.is_ascii_digit()) && path.is_dir())
            .then_some(GalaxyInstall { app_name, path })
    })
    .collect()
}

/// Galaxy exists only on Windows (and macOS, whose installs Irori doesn't
/// read).
#[cfg(not(windows))]
fn read_registry() -> Vec<GalaxyInstall> {
    Vec::new()
}

/// Normalize a Windows or Unix path for case-insensitive folder comparison.
#[cfg(any(windows, test))]
pub(crate) fn same_install_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
        if s.len() > 3 || (s.len() > 1 && !s.ends_with(":/")) {
            s.trim_end_matches('/').to_string()
        } else {
            s
        }
    };
    norm(a) == norm(b)
}

/// Strip trailing path separators except on a drive root (`C:\`) or `/`.
fn trim_trailing_sep(path: &str) -> &str {
    let bytes = path.as_bytes();
    if bytes.len() <= 1 || (bytes.len() == 3 && bytes.get(1) == Some(&b':')) {
        return path;
    }
    let trimmed = path.trim_end_matches(['\\', '/']);
    if trimmed.len() == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        path.get(..3).unwrap_or(trimmed)
    } else if trimmed.is_empty() {
        path.get(..1).unwrap_or(path)
    } else {
        trimmed
    }
}

/// Locate `GalaxyClient.exe` from the Windows registry.
#[cfg(windows)]
pub(crate) fn galaxy_client_exe() -> Option<PathBuf> {
    use windows_registry::LOCAL_MACHINE;
    for subkey in [
        r"SOFTWARE\WOW6432Node\GOG.com\GalaxyClient\paths",
        r"SOFTWARE\GOG.com\GalaxyClient\paths",
    ] {
        if let Ok(key) = LOCAL_MACHINE.open(subkey)
            && let Ok(dir) = key.get_string("client")
        {
            let exe = PathBuf::from(dir).join("GalaxyClient.exe");
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

#[cfg(not(windows))]
pub(crate) fn galaxy_client_exe() -> Option<PathBuf> {
    None
}

/// Whether GOG Galaxy's Windows registry currently lists `app_name` installed
/// at `install_path`. Covers games imported before `iroriGalaxyImport` existed.
#[cfg(windows)]
pub(crate) fn is_galaxy_owned_install(app_name: &str, install_path: &Path) -> bool {
    use windows_registry::LOCAL_MACHINE;
    for root in [
        r"SOFTWARE\WOW6432Node\GOG.com\Games",
        r"SOFTWARE\GOG.com\Games",
    ] {
        let Ok(games) = LOCAL_MACHINE.open(root) else {
            continue;
        };
        if let Ok(key) = games.open(app_name)
            && let Ok(path) = key.get_string("path")
            && same_install_path(Path::new(&path), install_path)
        {
            return true;
        }
    }
    false
}

#[cfg(not(windows))]
pub(crate) fn is_galaxy_owned_install(_app_name: &str, _install_path: &Path) -> bool {
    false
}

/// Async wrapper around [`is_galaxy_owned_install`] so callers on async
/// workers do not touch the Windows registry directly.
pub(crate) async fn is_galaxy_owned_path(app_name: &str, install_path: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let app = app_name.to_string();
    let path = install_path.to_path_buf();
    irori_core::task::spawn_blocking(move || is_galaxy_owned_install(&app, &path))
        .await
        .unwrap_or(false)
}

/// Decide whether this launch should be handed over to `GalaxyClient.exe`.
pub(crate) fn should_delegate_launch(
    mode: GogLaunchMode,
    global_galaxy: bool,
    galaxy_owned: bool,
    client_available: bool,
    has_override_exe: bool,
    offline: bool,
) -> bool {
    if has_override_exe || offline || !client_available {
        return false;
    }
    match mode {
        GogLaunchMode::Direct => false,
        GogLaunchMode::Galaxy => true,
        GogLaunchMode::Auto => global_galaxy && galaxy_owned,
    }
}

/// Build `GalaxyClient.exe /command=runGame /gameId=<id> /path="<install>"`.
/// Uses `raw_arg` + `windows_arg` so Windows receives `/path="C:\..."` rather
/// than CRT-quoted `"/path=C:\..."`.
pub(crate) fn galaxy_run_command(
    client_exe: &Path,
    app_name: &str,
    install_path: &Path,
) -> CommandSpec {
    let raw = install_path.to_string_lossy();
    let clean = trim_trailing_sep(&raw);
    let path_arg = format!("/path={}", windows_arg(clean));
    CommandSpec::new(client_exe)
        .arg("/command=runGame")
        .arg(format!("/gameId={app_name}"))
        .raw_arg(path_arg)
}

/// The launch plan's no-op command after `GalaxyClient.exe` has been handed
/// the game detached: exits immediately so `GalaxyFolderWatch` owns the session.
pub(crate) fn handed_over() -> CommandSpec {
    if cfg!(windows) {
        CommandSpec::new("cmd.exe")
            .args(["/d", "/c", "exit 0"])
            .console(ConsoleWindow::Hidden)
    } else {
        CommandSpec::new("true")
    }
}

/// Append a note to `log_file` recording the Galaxy handoff command, and
/// the exit status of `GalaxyClient.exe` when it ended at once.
pub(crate) async fn log_handover(
    log_file: &Path,
    command: &CommandSpec,
    exited: Option<ExitStatus>,
) {
    use tokio::io::AsyncWriteExt as _;
    let mut line = format!("Handed to GOG Galaxy: {command}\n");
    if let Some(status) = exited.filter(|s| !s.success()) {
        tracing::info!("GalaxyClient.exe exited at once ({status}); following the game's folder");
        line.push_str(&format!(
            "GalaxyClient.exe exited at once ({status}); waiting for the game to start\n"
        ));
    }
    let written = async {
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_file)
            .await?;
        file.write_all(line.as_bytes()).await?;
        file.flush().await
    };
    if let Err(e) = written.await {
        tracing::warn!("logging GOG Galaxy handover to {}: {e}", log_file.display());
    }
}

impl GogStore {
    #[cfg(test)]
    pub(crate) fn with_recorded_galaxy(
        bus: irori_core::EventBus,
        settings: irori_settings_schema::SettingsFn,
        paths: crate::GogPaths,
        client_exe: PathBuf,
    ) -> std::sync::Arc<Self> {
        let store = Self::with_paths(bus, settings, paths);
        *store.galaxy_client_override.lock() = Some(client_exe);
        *store.galaxy_opener.recorded_slot() = Some(Vec::new());
        store
    }

    #[cfg(test)]
    pub(crate) fn recorded_galaxy_commands(&self) -> Vec<CommandSpec> {
        self.galaxy_opener.take_recorded()
    }

    /// Import the games Galaxy installed that Irori has no install of.
    pub(crate) async fn import_galaxy_installs(&self) {
        let found = match irori_core::task::spawn_blocking(read_registry).await {
            Ok(found) if !found.is_empty() => found,
            _ => return,
        };
        let file = self.paths.config.join("galaxy-imports.json");
        let mut tried: Tried = json_store::read_or_default(&file);
        let todo = {
            let state = self.state.read();
            to_import(
                found,
                |app| state.view.get(app).is_some_and(|g| !g.is_dlc),
                |app| self.record(app).is_some(),
                &tried.installs,
            )
        };
        if todo.is_empty() {
            return;
        }
        for install in todo {
            match self
                .import_game(&install.app_name, &install.path, InstallPlatform::Windows)
                .await
            {
                Ok(()) => {
                    if let Err(e) = self
                        .modify_record(&install.app_name, |r| r.imported_from_galaxy = true)
                        .await
                    {
                        tracing::warn!("marking Galaxy import of {}: {e:#}", install.app_name);
                    }
                    tracing::info!(
                        "imported {} from GOG Galaxy's folder {}",
                        install.app_name,
                        install.path.display()
                    );
                }
                Err(e) => tracing::info!("GOG Galaxy's install of {}: {e:#}", install.app_name),
            }
            tried.installs.insert(install.key());
        }
        if let Err(e) = json_store::write(&file, &tried) {
            tracing::warn!("recording GOG Galaxy's installs: {e:#}");
        }
        self.bus
            .emit(irori_core::Event::LibraryChanged(irori_core::Runner::Gog));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_owned_games_irori_lacks_once_per_folder() {
        let at = |app: &str, path: &str| GalaxyInstall {
            app_name: app.into(),
            path: path.into(),
        };
        let found = vec![
            at("1", "C:/GOG Games/Owned"),
            at("2", "C:/GOG Games/Installed here"),
            at("3", "C:/GOG Games/Not owned"),
            at("4", "C:/GOG Games/Tried"),
        ];
        let tried = BTreeSet::from([at("4", "C:/GOG Games/Tried").key()]);
        let todo = to_import(found, |a| a != "3", |a| a == "2", &tried);
        assert_eq!(todo, [at("1", "C:/GOG Games/Owned")]);
        // A folder moved since counts as new.
        let moved = to_import(vec![at("4", "D:/Tried")], |_| true, |_| false, &tried);
        assert_eq!(moved.len(), 1);
    }

    #[test]
    fn builds_galaxy_run_command_with_windows_path_quoting() {
        let cmd = galaxy_run_command(
            Path::new(r"C:\Program Files (x86)\GOG Galaxy\GalaxyClient.exe"),
            "1487652667",
            Path::new(r"C:\Users\DavidMomu\Games\The Walking Dead The Telltale Definitive Series\"),
        );
        assert_eq!(
            cmd.program,
            PathBuf::from(r"C:\Program Files (x86)\GOG Galaxy\GalaxyClient.exe")
        );
        assert_eq!(cmd.args, vec!["/command=runGame", "/gameId=1487652667"]);
        assert_eq!(
            cmd.raw_args,
            vec![
                r#"/path="C:\Users\DavidMomu\Games\The Walking Dead The Telltale Definitive Series""#
            ]
        );
    }

    #[test]
    fn compares_install_paths_case_and_slash_insensitively() {
        assert!(same_install_path(
            Path::new(r"C:\Users\DavidMomu\Games\WDC\"),
            Path::new("c:/users/davidmomu/games/wdc")
        ));
        assert!(!same_install_path(
            Path::new(r"C:\Games\A"),
            Path::new(r"C:\Games\B")
        ));
    }

    #[test]
    fn delegates_launch_according_to_mode_and_constraints() {
        assert!(!should_delegate_launch(
            GogLaunchMode::Auto,
            false,
            true,
            true,
            false,
            false
        ));
        assert!(should_delegate_launch(
            GogLaunchMode::Auto,
            true,
            true,
            true,
            false,
            false
        ));
        assert!(!should_delegate_launch(
            GogLaunchMode::Auto,
            true,
            false,
            true,
            false,
            false
        ));
        assert!(should_delegate_launch(
            GogLaunchMode::Galaxy,
            false,
            false,
            true,
            false,
            false
        ));
        assert!(!should_delegate_launch(
            GogLaunchMode::Galaxy,
            true,
            true,
            false,
            false,
            false
        ));
        assert!(!should_delegate_launch(
            GogLaunchMode::Galaxy,
            true,
            true,
            true,
            true,
            false
        ));
        assert!(!should_delegate_launch(
            GogLaunchMode::Galaxy,
            true,
            true,
            true,
            false,
            true
        ));
        assert!(!should_delegate_launch(
            GogLaunchMode::Direct,
            true,
            true,
            true,
            false,
            false
        ));
    }
}

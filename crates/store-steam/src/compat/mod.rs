//! Steam's own per-game settings Irori changes: the Steam Play compatibility
//! tool (the Proton build) Steam runs a game with, from the tools installed
//! ([`tools`]) into Steam's `config/config.vdf` ([`mapping`]), and the
//! game's launch options in the account's `localconfig.vdf`
//! ([`launch_options`]), with the rules for changing them.
//!
//! Steam reads both files when it starts and writes them back when it
//! exits, so a change made while it runs would be lost and could clobber
//! Steam's own. The files are therefore written only while Steam is closed;
//! closing it is the user's call ([`close_steam`]), never in Steam's Game
//! Mode. Before each write the previous file is kept as
//! `<file>.irori-backup`, and the new one replaces it atomically.

mod launch_options;
pub(crate) mod login_switch;
mod mapping;
mod tools;

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::host;

pub use launch_options::{
    COMMAND, variable, with_dll_overrides, with_variable, without_dll_overrides,
};
pub(crate) use login_switch::prepare_account_for_launch;
pub use tools::{CompatTool, ToolSource};

/// What a game's launch options in Steam show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOptionsState {
    /// The line Steam starts the game with; `None` when there is none.
    pub line: Option<String>,
    /// Steam runs now, so the line can't be written.
    pub steam_running: bool,
    /// Irori may close Steam (not in Steam's Game Mode).
    pub can_close_steam: bool,
}

/// What the compatibility tool choice of one game shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatToolState {
    /// The installed tools, in the order to offer them.
    pub tools: Vec<CompatTool>,
    /// The tool Steam maps the game to; `None` for Steam's default.
    pub current: Option<String>,
    /// Steam runs now, so the choice can't be written.
    pub steam_running: bool,
    /// Irori may close Steam: false where Steam is the session itself
    /// (the Steam Deck's Game Mode, Big Picture sessions).
    pub can_close_steam: bool,
}

/// The choice can't be saved while Steam runs. Returned in the error chain
/// of [`set_compat_tool`], so callers can offer to close Steam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteamRunning;

impl fmt::Display for SteamRunning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Steam is running. Close Steam to change its settings for the game.")
    }
}

impl std::error::Error for SteamRunning {}

fn config_file(steam_dir: &Path) -> PathBuf {
    steam_dir.join("config").join("config.vdf")
}

fn backup_file(steam_dir: &Path) -> PathBuf {
    steam_dir.join("config").join("config.vdf.irori-backup")
}

/// The tools and the current choice of `app_id`.
pub(crate) async fn state(steam_dir: &Path, app_id: &str) -> Result<CompatToolState> {
    let dir = steam_dir.to_path_buf();
    let id = app_id.to_string();
    let (tools, current) = tokio::task::spawn_blocking(move || {
        let current = std::fs::read_to_string(config_file(&dir))
            .ok()
            .and_then(|text| mapping::compat_tool(&text, &id));
        (tools::installed_tools(&dir), current)
    })
    .await?;
    Ok(CompatToolState {
        tools,
        current,
        steam_running: steam_running().await?,
        can_close_steam: !irori_core::platform::in_steam_gamepad_ui(),
    })
}

/// Map `app_id` to `tool`, or back to Steam's default for `None`. Fails
/// with [`SteamRunning`] while Steam runs.
pub(crate) async fn set_compat_tool(
    steam_dir: &Path,
    app_id: &str,
    tool: Option<&str>,
) -> Result<()> {
    if steam_running().await? {
        return Err(SteamRunning.into());
    }
    let dir = steam_dir.to_path_buf();
    let id = app_id.to_string();
    let tool = tool.map(str::to_string);
    tokio::task::spawn_blocking(move || write_mapping(&dir, &id, tool.as_deref())).await??;
    Ok(())
}

/// Write the mapping into `steam_dir`'s settings file, keeping the previous
/// file as the backup. `false` when the file already said so. Blocking.
fn write_mapping(steam_dir: &Path, app_id: &str, tool: Option<&str>) -> Result<bool> {
    let changed = edit_file(&config_file(steam_dir), &backup_file(steam_dir), |text| {
        mapping::set_compat_tool(text, app_id, tool)
    })?;
    if !changed {
        return Ok(false);
    }
    tracing::info!(
        "Steam app {app_id} now uses {}",
        tool.unwrap_or("Steam's default compatibility tool")
    );
    Ok(true)
}

/// Rewrite one of Steam's settings files with `edit`, keeping the previous
/// file as `backup`. `false` when the edit changed nothing. Blocking.
fn edit_file(
    file: &Path,
    backup: &Path,
    edit: impl FnOnce(&str) -> Result<String>,
) -> Result<bool> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            bail!("Steam has no settings file yet. Start Steam once, close it and try again.")
        }
        Err(e) => return Err(e).with_context(|| format!("Couldn't read {}", file.display())),
    };
    let edited = edit(&text)?;
    if edited == text {
        return Ok(false);
    }
    irori_core::json_store::write_bytes(backup, text.as_bytes())
        .with_context(|| format!("Couldn't keep a copy of {}", file.display()))?;
    irori_core::json_store::write_bytes(file, edited.as_bytes())
        .with_context(|| format!("Couldn't save {}", file.display()))?;
    Ok(true)
}

/// The account's `localconfig.vdf`: the signed-in account's (`steamid`),
/// else the user Steam remembers as the latest here.
fn localconfig_file(steam_dir: &Path, steamid: Option<&str>) -> Result<PathBuf> {
    crate::hidden::user_dir(steam_dir, steamid)
        .map(|dir| dir.join("config").join("localconfig.vdf"))
        .context("Steam has no account on this computer yet. Sign in to Steam once and try again.")
}

/// The launch options of `app_id` and whether they can be written now.
pub(crate) async fn launch_options_state(
    steam_dir: &Path,
    steamid: Option<String>,
    app_id: &str,
) -> Result<LaunchOptionsState> {
    let dir = steam_dir.to_path_buf();
    let id = app_id.to_string();
    let line = tokio::task::spawn_blocking(move || -> Result<Option<String>> {
        let file = localconfig_file(&dir, steamid.as_deref())?;
        Ok(std::fs::read_to_string(file)
            .ok()
            .and_then(|text| launch_options::launch_options(&text, &id)))
    })
    .await??;
    Ok(LaunchOptionsState {
        line,
        steam_running: steam_running().await?,
        can_close_steam: !irori_core::platform::in_steam_gamepad_ui(),
    })
}

/// Set the launch options of `app_id` to `line`, or clear them for `None`.
/// Fails with [`SteamRunning`] while Steam runs.
pub(crate) async fn set_launch_options(
    steam_dir: &Path,
    steamid: Option<String>,
    app_id: &str,
    line: Option<String>,
) -> Result<()> {
    if steam_running().await? {
        return Err(SteamRunning.into());
    }
    let dir = steam_dir.to_path_buf();
    let id = app_id.to_string();
    tokio::task::spawn_blocking(move || {
        write_launch_options(
            &localconfig_file(&dir, steamid.as_deref())?,
            &id,
            line.as_deref(),
        )
    })
    .await??;
    Ok(())
}

/// Write the launch options into `file`, keeping the previous file as
/// `localconfig.vdf.irori-backup`. Blocking.
fn write_launch_options(file: &Path, app_id: &str, line: Option<&str>) -> Result<bool> {
    let backup = file.with_file_name("localconfig.vdf.irori-backup");
    let changed = edit_file(file, &backup, |text| {
        launch_options::set_launch_options(text, app_id, line)
    })?;
    if changed {
        // The line may hold anything the user typed; only say it changed.
        tracing::info!("Steam app {app_id}: launch options changed");
    }
    Ok(changed)
}

/// How long Steam gets to close.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long Steam's settings files must stay untouched before they are
/// edited: shutting down flushes them after the main process exits.
const FILES_SETTLE: Duration = Duration::from_secs(2);
/// How long to wait for the files to settle before giving up.
const FILES_TIMEOUT: Duration = Duration::from_secs(10);

/// Ask Steam to close (`steam -shutdown`, which also reaches Flatpak Steam)
/// and wait until it has, so its settings file is written and free.
pub(crate) async fn close_steam(steam_dir: &Path) -> Result<()> {
    if irori_core::platform::in_steam_gamepad_ui() {
        bail!("Steam runs this session, so Irori can't close it.");
    }
    if !steam_write_blocked().await? {
        return Ok(());
    }
    let command = match crate::client::steam_program(steam_dir).await {
        Some(steam) => steam.arg("-shutdown"),
        None => crate::client::open_url("steam://exit"),
    };
    irori_core::process::run(&command, Default::default())
        .await
        .context("Steam couldn't be asked to close")?;
    wait_for_steam_idle(steam_dir, CLOSE_TIMEOUT).await
}

/// Wait until nothing can still write Steam's settings files: no client
/// or companion flusher process, and the files themselves quiet.
/// Used after asking Steam to close, and before editing its files when
/// the main process is already gone but flushers may linger.
async fn wait_for_steam_idle(steam_dir: &Path, timeout: Duration) -> Result<()> {
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if !steam_write_blocked().await? {
            break;
        }
    }
    if steam_write_blocked().await? {
        bail!("Steam didn't close. Close it yourself and try again.");
    }
    for file in [
        steam_dir.join("config").join("loginusers.vdf"),
        steam_dir.join("registry.vdf"),
        config_file(steam_dir),
    ] {
        wait_for_quiet(file, FILES_SETTLE, FILES_TIMEOUT).await?;
    }
    Ok(())
}

/// Wait until `path` stops changing: its mtime stays unchanged for
/// `settle`, giving up after `timeout`. Missing files are already quiet.
async fn wait_for_quiet(path: PathBuf, settle: Duration, timeout: Duration) -> Result<()> {
    let start = tokio::time::Instant::now();
    let mut last_mtime: Option<std::time::SystemTime> = None;
    let mut last_change = start;
    loop {
        let mtime = tokio::task::spawn_blocking({
            let path = path.clone();
            move || std::fs::metadata(&path).and_then(|m| m.modified()).ok()
        })
        .await?;
        if mtime.is_none() {
            return Ok(());
        }
        // Already untouched longer than the settle window: no wait.
        if let Some(mtime) = mtime
            && let Ok(age) = std::time::SystemTime::now().duration_since(mtime)
            && age >= settle
        {
            return Ok(());
        }
        if mtime != last_mtime {
            last_mtime = mtime;
            last_change = tokio::time::Instant::now();
        }
        if last_change.elapsed() >= settle {
            return Ok(());
        }
        if start.elapsed() >= timeout {
            bail!("Steam didn't close. Close it yourself and try again.");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Whether the Steam client runs, on the host when Irori is a Flatpak.
async fn steam_running() -> Result<bool> {
    if cfg!(target_os = "linux") && host::is_flatpak() {
        let processes = host::processes(None)
            .await
            .context("Couldn't tell whether Steam is running")?;
        return Ok(processes
            .iter()
            .any(|p| p.args().first().is_some_and(|a| is_steam_program(a))));
    }
    tokio::task::spawn_blocking(|| {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
        );
        sys.processes().values().any(|p| {
            is_steam_program(&p.name().to_string_lossy())
                || p.exe()
                    .and_then(Path::file_name)
                    .is_some_and(|n| is_steam_program(&n.to_string_lossy()))
        })
    })
    .await
    .context("Couldn't tell whether Steam is running")
}

/// Whether anything that writes Steam's settings files still runs: the
/// client or a companion flusher. [`close_steam`] and the account switch
/// wait on this; the settings guards keep using [`steam_running`].
async fn steam_write_blocked() -> Result<bool> {
    if cfg!(target_os = "linux") && host::is_flatpak() {
        let processes = host::processes(None)
            .await
            .context("Couldn't tell whether Steam is running")?;
        return Ok(processes.iter().any(|p| {
            p.args()
                .first()
                .is_some_and(|a| is_steam_shutdown_blocker(a))
        }));
    }
    tokio::task::spawn_blocking(|| {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
        );
        sys.processes().values().any(|p| {
            is_steam_program(&p.name().to_string_lossy())
                || p.exe()
                    .is_some_and(|e| is_steam_shutdown_blocker(&e.to_string_lossy()))
        })
    })
    .await
    .context("Couldn't tell whether Steam is running")
}

/// Whether a program (a path or a process name) is the Steam client
/// itself, not one of its helpers (`steamwebhelper`, `steam.sh`).
fn is_steam_program(program: &str) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    matches!(
        name.to_ascii_lowercase().as_str(),
        "steam" | "steam.exe" | "steam_osx"
    )
}

/// Whether a program means Steam's settings files may still be written:
/// the client, or a Steam-owned companion flusher (`Steam Helper`).
/// Blocking version of [`is_steam_program`] for the shutdown wait in
/// [`close_steam`].
///
/// `ipcserver` is deliberately not a blocker even under a Steam path:
/// the URL dispatcher outlives shutdown, so waiting for it never ends.
/// A bare `ipcserver` (or any other app's helper) must never block, so
/// companions only count when the string shows Steam ownership.
fn is_steam_shutdown_blocker(program: &str) -> bool {
    if is_steam_program(program) {
        return true;
    }
    if !program.to_ascii_lowercase().contains("steam") {
        return false;
    }
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    matches!(name.to_ascii_lowercase().as_str(), "steam helper")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_waits_for_macos_companions_but_client_check_does_not() {
        // The main client keeps `Steam Helper` processes alive briefly
        // after `steam_osx` exits while they flush settings. Editing
        // before they are gone loses the switch.
        assert!(is_steam_shutdown_blocker("steam_osx"));
        assert!(is_steam_shutdown_blocker("Steam Helper"));
        assert!(is_steam_shutdown_blocker(
            "/Users/u/Library/Application Support/Steam/Steam.AppBundle/Steam/Contents/Frameworks/Steam Helper.app/Contents/MacOS/Steam Helper"
        ));
        // `ipcserver` outlives shutdown (URL dispatcher), so it must
        // never block: otherwise every switch waits out the timeout.
        assert!(!is_steam_shutdown_blocker("ipcserver"));
        assert!(!is_steam_shutdown_blocker(
            "/Users/u/Library/Application Support/Steam/Steam.AppBundle/Steam/Contents/MacOS/ipcserver"
        ));
        // Another app's helper with a colliding name must never block.
        assert!(!is_steam_shutdown_blocker("/usr/local/bin/ipcserver"));
        assert!(!is_steam_shutdown_blocker("steamwebhelper"));
        assert!(!is_steam_shutdown_blocker("/usr/bin/steam.sh"));
        assert!(!is_steam_shutdown_blocker("irori"));
        // The client-identity check itself is unchanged.
        assert!(!is_steam_program("Steam Helper"));
        assert!(!is_steam_program("ipcserver"));
    }

    #[test]
    fn quiet_files_need_no_wait_and_missing_files_are_quiet() {
        let dir = tempfile::tempdir().unwrap();
        // Missing file: already quiet.
        let missing = dir.path().join("loginusers.vdf");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(wait_for_quiet(
            missing,
            Duration::from_secs(60),
            Duration::from_secs(1),
        ))
        .unwrap();
        // Untouched file: mtime older than settle, returns at once.
        let file = dir.path().join("config.vdf");
        std::fs::write(&file, "x").unwrap();
        let age = std::time::SystemTime::now()
            .duration_since(std::fs::metadata(&file).unwrap().modified().unwrap())
            .unwrap();
        assert!(age < Duration::from_secs(60));
        rt.block_on(wait_for_quiet(
            file,
            Duration::from_millis(1),
            Duration::from_secs(5),
        ))
        .unwrap();
    }

    #[test]
    fn knows_the_client_from_its_helpers() {
        assert!(is_steam_program("steam"));
        assert!(is_steam_program(
            "/home/u/.local/share/Steam/ubuntu12_32/steam"
        ));
        assert!(is_steam_program(r"C:\Program Files (x86)\Steam\steam.exe"));
        assert!(is_steam_program("steam_osx"));
        assert!(!is_steam_program("steamwebhelper"));
        assert!(!is_steam_program("/usr/bin/steam.sh"));
        assert!(!is_steam_program("/usr/lib/steam/bin_steam.sh"));
        assert!(!is_steam_program("irori"));
    }

    #[test]
    fn writes_with_a_backup_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(write_mapping(dir.path(), "620", Some("proton_9")).is_err());
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        let original = "\"InstallConfigStore\"\n{\n\t\"Music\"\t\t\"1\"\n}\n";
        std::fs::write(config_file(dir.path()), original).unwrap();

        assert!(write_mapping(dir.path(), "620", Some("proton_9")).unwrap());
        let written = std::fs::read_to_string(config_file(dir.path())).unwrap();
        assert_eq!(
            mapping::compat_tool(&written, "620").as_deref(),
            Some("proton_9")
        );
        assert_eq!(
            std::fs::read_to_string(backup_file(dir.path())).unwrap(),
            original
        );
        // The same choice again writes nothing.
        assert!(!write_mapping(dir.path(), "620", Some("proton_9")).unwrap());
        assert!(write_mapping(dir.path(), "620", None).unwrap());
        let reset = std::fs::read_to_string(config_file(dir.path())).unwrap();
        assert_eq!(mapping::compat_tool(&reset, "620"), None);
        assert!(reset.contains("\"Music\""));
        assert_eq!(
            std::fs::read_to_string(backup_file(dir.path())).unwrap(),
            written
        );
        let files = std::fs::read_dir(dir.path().join("config"))
            .unwrap()
            .count();
        assert_eq!(files, 2, "only the file and its backup");
    }

    #[test]
    fn launch_options_are_written_with_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("localconfig.vdf");
        assert!(write_launch_options(&file, "620", Some("-novid")).is_err());
        let original = "\"UserLocalConfigStore\"\n{\n\t\"friends\"\n\t{\n\t}\n}\n";
        std::fs::write(&file, original).unwrap();
        assert!(write_launch_options(&file, "620", Some("-novid")).unwrap());
        let written = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            launch_options::launch_options(&written, "620").as_deref(),
            Some("-novid")
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("localconfig.vdf.irori-backup")).unwrap(),
            original
        );
        assert!(!write_launch_options(&file, "620", Some("-novid")).unwrap());
        assert!(write_launch_options(&file, "620", None).unwrap());
    }

    #[test]
    fn finds_the_accounts_settings_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(localconfig_file(dir.path(), None).is_err());
        let user = dir.path().join("userdata/1234/config");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(user.join("localconfig.vdf"), "").unwrap();
        assert_eq!(
            localconfig_file(dir.path(), None).unwrap(),
            user.join("localconfig.vdf")
        );
        // The signed-in account's own folder only.
        assert!(localconfig_file(dir.path(), Some("76561197960265729")).is_err());
        assert_eq!(
            localconfig_file(dir.path(), Some("76561197960266962")).unwrap(),
            user.join("localconfig.vdf")
        );
    }

    #[test]
    fn running_steam_is_its_own_error() {
        let e: anyhow::Error = anyhow::Error::from(SteamRunning).context("saving");
        assert!(e.downcast_ref::<SteamRunning>().is_some());
    }
}

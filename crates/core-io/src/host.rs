//! Programs and processes of the host system while Irori runs as a Flatpak.
//!
//! Inside the sandbox `/usr` is the runtime's, other apps' `~/.var/app`
//! folders are hidden and the host's processes can't be seen. Programs the
//! user installed (Steam, Ludusavi, another Flatpak) are therefore looked up,
//! started and followed on the host through `flatpak-spawn --host`, which the
//! manifest's `--talk-name=org.freedesktop.Flatpak` allows. Outside a Flatpak
//! every function here works on this system directly.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::Result;
pub use irori_core::platform::in_steam_game_mode;

use crate::process::{self, CommandSpec, RunOptions};

/// How external tools, desktop entries, shortcuts, and autostart invoke Irori.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalCommand {
    /// Executable name or path (for example `irori`, `flatpak`, or an AppImage path).
    pub program: String,
    /// Fixed leading arguments before Irori's own (for example `["run", "app.irori.Irori"]`).
    pub args: Vec<String>,
    /// Working directory to pair with the command (used for Steam's `StartDir`).
    pub working_dir: Option<PathBuf>,
}

impl ExternalCommand {
    /// Detect how external launchers should invoke this Irori process.
    ///
    /// Cached for the lifetime of the process so callers (including UI panels)
    /// do not repeat filesystem or `PATH` probes.
    pub fn detect() -> Option<Self> {
        static DETECTED: OnceLock<Option<ExternalCommand>> = OnceLock::new();
        DETECTED.get_or_init(detect_external_command).clone()
    }

    /// Detect the external launcher command, falling back to bare `irori`.
    pub fn detect_or_default() -> Self {
        Self::detect().unwrap_or_else(|| Self {
            program: "irori".into(),
            args: Vec::new(),
            working_dir: dirs::home_dir(),
        })
    }

    /// Full leading argument vector (`[program, args...]`).
    pub fn to_argv(&self) -> Vec<String> {
        let mut argv = Vec::with_capacity(self.args.len() + 1);
        argv.push(self.program.clone());
        argv.extend(self.args.iter().cloned());
        argv
    }
}

/// Detect how external launchers should invoke this Irori process.
pub fn external_command() -> Option<ExternalCommand> {
    ExternalCommand::detect()
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn detect_external_command() -> Option<ExternalCommand> {
    let flatpak_id =
        env_nonempty("FLATPAK_ID").or_else(|| is_flatpak().then(|| "app.irori.Irori".to_string()));
    let appimage = env_nonempty("APPIMAGE");
    let launcher_override = env_nonempty("IRORI_LAUNCHER");
    let current_exe = std::env::current_exe().ok();
    let on_path = if cfg!(target_os = "linux") {
        which::which("irori").ok()
    } else {
        None
    };
    let home = dirs::home_dir();
    resolve_external_command(
        flatpak_id.as_deref(),
        appimage.as_deref(),
        launcher_override.as_deref(),
        current_exe.as_deref(),
        on_path.as_deref(),
        home.as_deref(),
        cfg!(target_os = "linux"),
    )
}

fn nonempty_parent(path: &Path) -> Option<PathBuf> {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

fn is_nix_store_path(path: &Path) -> bool {
    path.starts_with("/nix/store")
}

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn looks_like_windows_path(raw: &str) -> bool {
    let trimmed = raw.trim_start_matches('"');
    trimmed.contains('\\')
        && (trimmed.starts_with(r"\\") || trimmed.as_bytes().get(1).is_some_and(|b| *b == b':'))
}

/// Resolve how external entries (desktop files, autostart, Steam shortcuts,
/// Sunshine, compositor bindings, and JSON export) should invoke Irori.
///
/// Precedence:
/// 1. Explicit override (`IRORI_LAUNCHER`) -> parsed launcher command
/// 2. Flatpak (`FLATPAK_ID`) -> `flatpak run <id>`
/// 3. AppImage (`APPIMAGE`) -> `<appimage>`
/// 4. Linux Nix store executable (`/nix/store/...`) -> `irori`
/// 5. Linux executable matching `irori` on `PATH` -> `irori`
/// 6. Current executable path directly
pub fn resolve_external_command(
    flatpak_id: Option<&str>,
    appimage: Option<&str>,
    launcher_override: Option<&str>,
    current_exe: Option<&Path>,
    on_path: Option<&Path>,
    home: Option<&Path>,
    is_linux: bool,
) -> Option<ExternalCommand> {
    let home_dir = home.map(Path::to_path_buf);

    if let Some(raw) = launcher_override.map(str::trim).filter(|s| !s.is_empty()) {
        let mut parts = if !is_linux && looks_like_windows_path(raw) {
            process::split_windows_args(raw)
        } else {
            process::split_unix_args(raw)
        };
        if let Some(program) = parts.first().cloned().filter(|p| !p.is_empty()) {
            parts.remove(0);
            return Some(ExternalCommand {
                program,
                args: parts,
                working_dir: home_dir,
            });
        }
    }

    if let Some(id) = flatpak_id.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(ExternalCommand {
            program: "flatpak".into(),
            args: vec!["run".into(), id.to_string()],
            working_dir: home_dir,
        });
    }

    if let Some(appimage) = appimage.map(str::trim).filter(|s| !s.is_empty()) {
        let working_dir = nonempty_parent(Path::new(appimage)).or(home_dir);
        return Some(ExternalCommand {
            program: appimage.to_string(),
            args: Vec::new(),
            working_dir,
        });
    }

    if is_linux && current_exe.is_some_and(is_nix_store_path) {
        return Some(ExternalCommand {
            program: "irori".into(),
            args: Vec::new(),
            working_dir: home_dir,
        });
    }

    if is_linux
        && let (Some(exe), Some(found)) = (current_exe, on_path)
        && paths_refer_to_same_file(exe, found)
    {
        return Some(ExternalCommand {
            program: "irori".into(),
            args: Vec::new(),
            working_dir: home_dir,
        });
    }

    let exe = current_exe?;
    let working_dir = nonempty_parent(exe).or(home_dir);
    Some(ExternalCommand {
        program: exe.to_string_lossy().into_owned(),
        args: Vec::new(),
        working_dir,
    })
}

/// Whether Irori runs inside a Flatpak sandbox.
pub fn is_flatpak() -> bool {
    std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists()
}

/// Resolve the host's XDG `applications` directory (`~/.local/share/applications`).
///
/// Inside a Flatpak sandbox, `XDG_DATA_HOME` points at
/// `~/.var/app/<app-id>/data`, so writing `.desktop` entries there hides them
/// from the host desktop environment's application menu. Using `home_dir`
/// resolves to the host's `~/.local/share/applications` (exposed via
/// `--filesystem=xdg-data/applications`).
pub fn resolve_host_applications_dir(
    is_flatpak: bool,
    data_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> PathBuf {
    if is_flatpak && let Some(home) = home_dir {
        return home.join(".local/share/applications");
    }
    data_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| {
            home_dir
                .unwrap_or_else(|| Path::new("/"))
                .join(".local/share")
        })
        .join("applications")
}

/// Resolve the host's XDG `autostart` directory (`~/.config/autostart`).
///
/// Inside a Flatpak sandbox, `XDG_CONFIG_HOME` points at
/// `~/.var/app/<app-id>/config`, which the host session manager does not scan
/// on login. Using `home_dir` resolves to the host's `~/.config/autostart`.
pub fn resolve_host_autostart_dir(
    is_flatpak: bool,
    config_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Option<PathBuf> {
    if is_flatpak {
        return home_dir.map(|h| h.join(".config/autostart"));
    }
    config_dir.map(|c| c.join("autostart"))
}

/// Host `~/.local/share/applications` directory, escaping Flatpak's sandboxed
/// `XDG_DATA_HOME`.
pub fn host_applications_dir() -> PathBuf {
    resolve_host_applications_dir(
        is_flatpak(),
        dirs::data_dir().as_deref(),
        dirs::home_dir().as_deref(),
    )
}

/// Host `~/.config/autostart` directory, escaping Flatpak's sandboxed
/// `XDG_CONFIG_HOME`.
pub fn host_autostart_dir() -> Option<PathBuf> {
    resolve_host_autostart_dir(
        is_flatpak(),
        dirs::config_dir().as_deref(),
        dirs::home_dir().as_deref(),
    )
}

/// Whether `flatpak-spawn --host` is allowed inside this Flatpak sandbox.
///
/// Probed once per process off the UI thread so Flathub builds (which ship
/// without `--talk-name=org.freedesktop.Flatpak`) fall back cleanly to
/// in-sandbox runtime tools and portals, while users who explicitly add a
/// Flatpak override still get host spawning automatically.
pub async fn can_spawn_host() -> bool {
    if !is_flatpak() {
        return false;
    }
    static ALLOWED: tokio::sync::OnceCell<bool> = tokio::sync::OnceCell::const_new();
    *ALLOWED
        .get_or_init(|| async {
            let probe = CommandSpec::new("flatpak-spawn").args(["--host", "true"]);
            process::run(&probe, RunOptions::default())
                .await
                .is_ok_and(|out| out.success())
        })
        .await
}

fn resolve_preferred_command(spec: CommandSpec, flatpak: bool, host_spawn: bool) -> CommandSpec {
    if flatpak && host_spawn {
        flatpak_spawn(spec, false)
    } else {
        spec
    }
}

/// Like [`command`], but runs `spec` directly inside the Flatpak sandbox when
/// `org.freedesktop.Flatpak` is unavailable (for tools present in the runtime
/// such as `xdg-open`, `pactl`, `gamemoderun`, and `update-desktop-database`).
pub async fn preferred_command(spec: CommandSpec) -> CommandSpec {
    let flatpak = is_flatpak();
    let host_spawn = if flatpak {
        can_spawn_host().await
    } else {
        false
    };
    resolve_preferred_command(spec, flatpak, host_spawn)
}

/// `spec` as it runs on the host: through `flatpak-spawn --host` inside a
/// Flatpak, unchanged otherwise. The host program outlives Irori, as a
/// client it starts (Steam) must.
pub fn command(spec: CommandSpec) -> CommandSpec {
    if is_flatpak() {
        flatpak_spawn(spec, false)
    } else {
        spec
    }
}

/// Like [`command`], but the host program ends when its `flatpak-spawn` does,
/// so cancelling the command or Irori quitting stops it too.
pub fn tied_command(spec: CommandSpec) -> CommandSpec {
    if is_flatpak() {
        flatpak_spawn(spec, true)
    } else {
        spec
    }
}

fn is_flatpak_spawn_program(program: &Path) -> bool {
    program
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "flatpak-spawn")
}

fn flatpak_spawn_option_takes_value(arg: &OsStr) -> bool {
    matches!(
        arg.to_str(),
        Some(
            "--directory"
                | "--env"
                | "--unset-env"
                | "--env-fd"
                | "--forward-fd"
                | "--app-path"
                | "--usr-path"
                | "--sandbox-flag"
                | "--sandbox-expose"
                | "--sandbox-expose-ro"
                | "--sandbox-expose-path"
                | "--sandbox-expose-path-ro"
                | "--sandbox-a11y-own-name"
                | "--sandbox-own-name"
        )
    )
}

fn try_merge_flatpak_spawn(spec: &mut CommandSpec, watch_bus: bool) -> bool {
    if !is_flatpak_spawn_program(&spec.program) {
        return false;
    }

    let mut has_host = false;
    let mut has_directory = false;
    let mut existing_env: HashMap<String, String> = HashMap::new();
    let mut existing_unset: HashSet<String> = HashSet::new();
    let mut watch_bus_indices: Vec<usize> = Vec::new();

    let mut i = 0;
    while let Some(arg) = spec.args.get(i) {
        if arg == "--" || arg == "-" || !arg.as_encoded_bytes().starts_with(b"-") {
            break;
        }
        if arg == "--host" {
            has_host = true;
        } else if arg == "--watch-bus" {
            watch_bus_indices.push(i);
        } else if arg == "--directory" || arg.as_encoded_bytes().starts_with(b"--directory=") {
            has_directory = true;
        } else if let Some(s) = arg.to_str() {
            if let Some(pair) = s.strip_prefix("--env=") {
                if let Some((k, v)) = pair.split_once('=') {
                    existing_env.insert(k.to_string(), v.to_string());
                }
            } else if let Some(key) = s.strip_prefix("--unset-env=") {
                existing_unset.insert(key.to_string());
            } else if s == "--env" {
                if let Some(pair) = spec.args.get(i + 1).and_then(|v| v.to_str())
                    && let Some((k, v)) = pair.split_once('=')
                {
                    existing_env.insert(k.to_string(), v.to_string());
                }
            } else if s == "--unset-env"
                && let Some(key) = spec.args.get(i + 1).and_then(|v| v.to_str())
            {
                existing_unset.insert(key.to_string());
            }
        }

        if flatpak_spawn_option_takes_value(arg) && i + 1 < spec.args.len() {
            i += 2;
        } else {
            i += 1;
        }
    }

    if !has_host {
        return false;
    }

    let mut options_end = i;
    let has_watch_bus = !watch_bus_indices.is_empty();
    if !watch_bus && has_watch_bus {
        for idx in watch_bus_indices.into_iter().rev() {
            spec.args.remove(idx);
            options_end -= 1;
        }
    }

    let mut to_insert: Vec<OsString> = Vec::new();
    if watch_bus && !has_watch_bus {
        to_insert.push(OsString::from("--watch-bus"));
    }
    if let Some(dir) = spec.cwd.take()
        && !has_directory
    {
        let mut option = OsString::from("--directory=");
        option.push(dir);
        to_insert.push(option);
    }
    for (key, value) in std::mem::take(&mut spec.env) {
        if existing_env.get(&key).map(String::as_str) != Some(value.as_str()) {
            to_insert.push(OsString::from(format!("--env={key}={value}")));
        }
    }
    for key in std::mem::take(&mut spec.env_remove) {
        if existing_unset.insert(key.clone()) {
            to_insert.push(OsString::from(format!("--unset-env={key}")));
        }
    }

    if !to_insert.is_empty() {
        spec.args.splice(options_end..options_end, to_insert);
    }
    true
}

/// `spec` wrapped in `flatpak-spawn --host`. Its variables, removed
/// variables and folder become `flatpak-spawn` options, since the host
/// program starts from the host session's environment, not the sandbox's.
/// `watch_bus` ends the host program when `flatpak-spawn` exits.
///
/// If `spec` already invokes `flatpak-spawn --host` (for example via a host
/// Gamescope wrapper), options are merged into the existing invocation instead
/// of double-wrapping, synchronizing `--watch-bus` and forwarding any remaining
/// `cwd`, `env`, and `env_remove` before the target command.
pub fn flatpak_spawn(mut spec: CommandSpec, watch_bus: bool) -> CommandSpec {
    if try_merge_flatpak_spawn(&mut spec, watch_bus) {
        return spec;
    }
    let mut wrapped = CommandSpec::new("flatpak-spawn").arg("--host");
    if watch_bus {
        wrapped = wrapped.arg("--watch-bus");
    }
    if let Some(dir) = &spec.cwd {
        let mut option = OsString::from("--directory=");
        option.push(dir);
        wrapped = wrapped.arg(option);
    }
    for (key, value) in &spec.env {
        wrapped = wrapped.arg(format!("--env={key}={value}"));
    }
    for key in &spec.env_remove {
        wrapped = wrapped.arg(format!("--unset-env={key}"));
    }
    wrapped.arg(spec.program).args(spec.args)
}

/// Where the host finds the program `name` (a name looked up on `PATH`, or
/// a path that must be an executable file). `None` when it has none or when
/// running inside a Flatpak without `org.freedesktop.Flatpak` host-spawn access.
pub async fn find_program(name: &str) -> Option<PathBuf> {
    if !is_flatpak() {
        return which::which(name).ok();
    }
    if !can_spawn_host().await {
        return None;
    }
    let spec = flatpak_spawn(
        CommandSpec::new("sh").args(["-c", r#"command -v "$1""#, "sh", name]),
        false,
    );
    let out = process::run(&spec, RunOptions::default()).await.ok()?;
    if !out.success() {
        return None;
    }
    // `command -v` names shell builtins and functions without a path.
    out.stdout
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with('/'))
        .map(PathBuf::from)
}

/// Like [`find_program`], but falls back to the Flatpak runtime's own `PATH`
/// when host-spawn is unavailable. Pair with [`preferred_command`] for tools
/// shipped inside the runtime (such as `pactl`).
pub async fn find_preferred_program(name: &str) -> Option<PathBuf> {
    if !is_flatpak() || !can_spawn_host().await {
        return which::which(name).ok();
    }
    find_program(name).await
}

/// Whether the Flatpak app `id` is installed on the host, for this user or
/// system-wide.
pub async fn has_flatpak_app(id: &str) -> bool {
    let Some(flatpak) = find_program("flatpak").await else {
        return false;
    };
    let spec = command(CommandSpec::new(flatpak).args(["info", "--show-ref", id]));
    process::run(&spec, RunOptions::default())
        .await
        .is_ok_and(|out| out.success())
}

/// A process running on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostProcess {
    pub pid: u32,
    /// Its command line, arguments joined by spaces.
    pub command_line: String,
}

impl HostProcess {
    /// The command line split on spaces: an argument holding a space comes
    /// back as several.
    pub fn args(&self) -> Vec<String> {
        self.command_line
            .split_whitespace()
            .map(String::from)
            .collect()
    }
}

/// The host's processes, or only those of `pids` when given. Used inside a
/// Flatpak, whose own process list holds just the sandbox's.
pub async fn processes(pids: Option<&[u32]>) -> Result<Vec<HostProcess>> {
    let mut ps = CommandSpec::new("ps").args(["-ww", "-o", "pid=", "-o", "args="]);
    match pids {
        Some([]) => return Ok(Vec::new()),
        Some(pids) => {
            let list: Vec<String> = pids.iter().map(u32::to_string).collect();
            ps = ps.arg("-p").arg(list.join(","));
        }
        None => ps = ps.arg("-e"),
    }
    // `ps` exits with 1 when none of the processes asked for exists.
    let out = process::run(&command(ps), RunOptions::default()).await?;
    if !out.success() && !out.stdout.trim().is_empty() {
        anyhow::bail!("{}", out.error_summary());
    }
    Ok(parse_ps(&out.stdout))
}

/// Sends the host processes `pids` SIGTERM, or SIGKILL when `force`.
pub async fn signal(pids: &[u32], force: bool) -> Result<()> {
    if pids.is_empty() {
        return Ok(());
    }
    let kill = CommandSpec::new("kill")
        .arg(if force { "-KILL" } else { "-TERM" })
        .args(pids.iter().map(u32::to_string));
    process::run(&command(kill), RunOptions::default()).await?;
    Ok(())
}

/// `ps -o pid= -o args=` output: one process per line, its PID first.
fn parse_ps(stdout: &str) -> Vec<HostProcess> {
    stdout
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let (pid, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            Some(HostProcess {
                pid: pid.parse().ok()?,
                command_line: rest.trim().to_string(),
            })
        })
        .filter(|p| !p.command_line.is_empty())
        .collect()
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;

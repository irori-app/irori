//! Programs and processes of the host system while Irori runs as a Flatpak.
//!
//! Inside the sandbox `/usr` is the runtime's, other apps' `~/.var/app`
//! folders are hidden and the host's processes can't be seen. Programs the
//! user installed (Steam, Ludusavi, another Flatpak) are therefore looked up,
//! started and followed on the host through `flatpak-spawn --host`, which the
//! manifest's `--talk-name=org.freedesktop.Flatpak` allows. Outside a Flatpak
//! every function here works on this system directly.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::Result;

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

/// `spec` wrapped in `flatpak-spawn --host`. Its variables, removed
/// variables and folder become `flatpak-spawn` options, since the host
/// program starts from the host session's environment, not the sandbox's.
/// `watch_bus` ends the host program when `flatpak-spawn` exits.
pub fn flatpak_spawn(spec: CommandSpec, watch_bus: bool) -> CommandSpec {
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
mod tests {
    use super::*;

    fn argv(spec: &CommandSpec) -> Vec<String> {
        std::iter::once(spec.program.to_string_lossy().into_owned())
            .chain(spec.args.iter().map(|a| a.to_string_lossy().into_owned()))
            .collect()
    }

    #[test]
    fn wraps_a_command_for_the_host() {
        let mut spec = CommandSpec::new("/usr/bin/ludusavi")
            .args(["backup", "--api"])
            .env("LANG", "de_DE.UTF-8")
            .cwd("/home/u/Games");
        spec.env_remove.push("LD_PRELOAD".into());
        let wrapped = flatpak_spawn(spec, true);
        assert_eq!(
            argv(&wrapped),
            [
                "flatpak-spawn",
                "--host",
                "--watch-bus",
                "--directory=/home/u/Games",
                "--env=LANG=de_DE.UTF-8",
                "--unset-env=LD_PRELOAD",
                "/usr/bin/ludusavi",
                "backup",
                "--api",
            ]
        );
        // The variables travel as options, not on flatpak-spawn itself.
        assert!(wrapped.env.is_empty());
        assert!(wrapped.cwd.is_none());

        let plain = flatpak_spawn(CommandSpec::new("steam").arg("-applaunch"), false);
        assert_eq!(
            argv(&plain),
            ["flatpak-spawn", "--host", "steam", "-applaunch"]
        );
    }

    #[test]
    fn preferred_command_uses_sandbox_when_host_spawn_is_unavailable() {
        let local = CommandSpec::new("xdg-open").arg("steam://rungameid/620");
        assert_eq!(
            argv(&resolve_preferred_command(local.clone(), false, false)),
            ["xdg-open", "steam://rungameid/620"]
        );
        assert_eq!(
            argv(&resolve_preferred_command(local.clone(), true, false)),
            ["xdg-open", "steam://rungameid/620"]
        );
        assert_eq!(
            argv(&resolve_preferred_command(local, true, true)),
            [
                "flatpak-spawn",
                "--host",
                "xdg-open",
                "steam://rungameid/620"
            ]
        );
    }

    #[test]
    fn reads_the_process_list() {
        let out = "      1 /sbin/init splash\n\
                   4242 /home/u/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=440 -- hl2.sh\n\
                    77 \n\
                   garbage line\n";
        let list = parse_ps(out);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].pid, 1);
        assert_eq!(list[0].command_line, "/sbin/init splash");
        assert_eq!(list[1].pid, 4242);
        assert_eq!(
            list[1].args()[..3],
            [
                "/home/u/.local/share/Steam/ubuntu12_32/reaper",
                "SteamLaunch",
                "AppId=440"
            ]
        );
    }

    #[test]
    fn resolves_host_applications_dir_for_flatpak_and_native() {
        let sandbox_data = Path::new("/home/u/.var/app/app.irori.Irori/data");
        let xdg_data = Path::new("/custom/data");
        let home = Path::new("/home/u");

        assert_eq!(
            resolve_host_applications_dir(true, Some(sandbox_data), Some(home)),
            PathBuf::from("/home/u/.local/share/applications")
        );
        assert_eq!(
            resolve_host_applications_dir(false, Some(xdg_data), Some(home)),
            PathBuf::from("/custom/data/applications")
        );
        assert_eq!(
            resolve_host_applications_dir(false, None, Some(home)),
            PathBuf::from("/home/u/.local/share/applications")
        );
        assert_eq!(
            resolve_host_applications_dir(true, Some(sandbox_data), None),
            PathBuf::from("/home/u/.var/app/app.irori.Irori/data/applications")
        );
    }

    #[test]
    fn resolves_host_autostart_dir_for_flatpak_and_native() {
        let sandbox_cfg = Path::new("/home/u/.var/app/app.irori.Irori/config");
        let xdg_cfg = Path::new("/custom/config");
        let home = Path::new("/home/u");

        assert_eq!(
            resolve_host_autostart_dir(true, Some(sandbox_cfg), Some(home)),
            Some(PathBuf::from("/home/u/.config/autostart"))
        );
        assert_eq!(
            resolve_host_autostart_dir(false, Some(xdg_cfg), Some(home)),
            Some(PathBuf::from("/custom/config/autostart"))
        );
        assert_eq!(resolve_host_autostart_dir(false, None, Some(home)), None);
        assert_eq!(
            resolve_host_autostart_dir(true, Some(sandbox_cfg), None),
            None
        );
    }

    #[test]
    fn resolves_flatpak_appimage_override_and_nixos_external_commands() {
        let home = Path::new("/home/alex");
        let nix_wrapped =
            Path::new("/nix/store/0123456789abcdef-irori-unwrapped-1.5.0/bin/.irori-wrapped");
        let nix_unwrapped = Path::new("/nix/store/0123456789abcdef-irori-1.5.0/bin/irori");
        let nix_profile = Path::new("/run/current-system/sw/bin/irori");

        // 1. Explicit IRORI_LAUNCHER override takes top precedence, even if a
        // parent process exported APPIMAGE or FLATPAK_ID.
        assert_eq!(
            resolve_external_command(
                Some("app.irori.Irori"),
                Some("/opt/other/Parent.AppImage"),
                Some("/run/current-system/sw/bin/irori"),
                Some(nix_wrapped),
                Some(nix_profile),
                Some(home),
                true,
            ),
            Some(ExternalCommand {
                program: "/run/current-system/sw/bin/irori".into(),
                args: vec![],
                working_dir: Some(home.to_path_buf()),
            })
        );
        assert_eq!(
            resolve_external_command(
                None,
                Some("/opt/other/Parent.AppImage"),
                Some("steam-run irori"),
                Some(nix_wrapped),
                None,
                Some(home),
                true,
            ),
            Some(ExternalCommand {
                program: "steam-run".into(),
                args: vec!["irori".into()],
                working_dir: Some(home.to_path_buf()),
            })
        );

        // 2. Flatpak comes next when IRORI_LAUNCHER is unset or blank.
        assert_eq!(
            resolve_external_command(
                Some("app.irori.Irori"),
                Some("/home/alex/Irori.AppImage"),
                Some("  "),
                Some(nix_wrapped),
                Some(nix_profile),
                Some(home),
                true,
            ),
            Some(ExternalCommand {
                program: "flatpak".into(),
                args: vec!["run".into(), "app.irori.Irori".into()],
                working_dir: Some(home.to_path_buf()),
            })
        );

        // 3. AppImage comes next and keeps its parent folder as working_dir.
        assert_eq!(
            resolve_external_command(
                Some("  "),
                Some("/home/alex/Apps/Irori.AppImage"),
                None,
                Some(nix_wrapped),
                None,
                Some(home),
                true,
            ),
            Some(ExternalCommand {
                program: "/home/alex/Apps/Irori.AppImage".into(),
                args: vec![],
                working_dir: Some(PathBuf::from("/home/alex/Apps")),
            })
        );

        // 4. NixOS store paths (wrapped or unwrapped, with or without PATH hit) resolve to `irori`.
        for nix_exe in [nix_wrapped, nix_unwrapped] {
            for on_path in [None, Some(nix_profile)] {
                let cmd = resolve_external_command(
                    None,
                    None,
                    None,
                    Some(nix_exe),
                    on_path,
                    Some(home),
                    true,
                )
                .unwrap();
                assert_eq!(cmd.program, "irori");
                assert!(cmd.args.is_empty());
                assert_eq!(cmd.working_dir.as_deref(), Some(home));
                assert_eq!(cmd.to_argv(), ["irori"]);
            }
        }

        // 5. Regular Linux binary matching `irori` on PATH resolves to `irori`.
        let usr_bin = Path::new("/usr/bin/irori");
        assert_eq!(
            resolve_external_command(
                None,
                None,
                None,
                Some(usr_bin),
                Some(usr_bin),
                Some(home),
                true,
            ),
            Some(ExternalCommand {
                program: "irori".into(),
                args: vec![],
                working_dir: Some(home.to_path_buf()),
            })
        );

        // 6. Regular Linux binary NOT on PATH keeps its full path and parent dir.
        let local = Path::new("/opt/irori/irori");
        assert_eq!(
            resolve_external_command(
                None,
                None,
                None,
                Some(local),
                Some(usr_bin),
                Some(home),
                true,
            ),
            Some(ExternalCommand {
                program: "/opt/irori/irori".into(),
                args: vec![],
                working_dir: Some(PathBuf::from("/opt/irori")),
            })
        );

        // 7. macOS and Windows keep their current executable path directly.
        let mac_exe = Path::new("/Applications/Irori.app/Contents/MacOS/irori");
        assert_eq!(
            resolve_external_command(
                None,
                None,
                None,
                Some(mac_exe),
                Some(mac_exe),
                Some(home),
                false,
            ),
            Some(ExternalCommand {
                program: "/Applications/Irori.app/Contents/MacOS/irori".into(),
                args: vec![],
                working_dir: Some(PathBuf::from("/Applications/Irori.app/Contents/MacOS")),
            })
        );
        let win_exe = Path::new(r"C:\Program Files\Irori\irori.exe");
        let expected_win_dir = if cfg!(windows) {
            PathBuf::from(r"C:\Program Files\Irori")
        } else {
            home.to_path_buf()
        };
        assert_eq!(
            resolve_external_command(None, None, None, Some(win_exe), None, Some(home), false),
            Some(ExternalCommand {
                program: r"C:\Program Files\Irori\irori.exe".into(),
                args: vec![],
                working_dir: Some(expected_win_dir),
            })
        );
        assert_eq!(
            resolve_external_command(
                None,
                None,
                Some(r#""C:\Program Files\Irori\irori.exe""#),
                Some(win_exe),
                None,
                Some(home),
                false,
            ),
            Some(ExternalCommand {
                program: r"C:\Program Files\Irori\irori.exe".into(),
                args: vec![],
                working_dir: Some(home.to_path_buf()),
            })
        );

        // Missing executable with no overrides returns None.
        assert_eq!(
            resolve_external_command(None, None, None, None, None, Some(home), true),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolves_symlinked_linux_path_match_to_irori() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("opt-irori");
        let link = dir.path().join("irori");
        std::fs::write(&target, b"").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let cmd = resolve_external_command(
            None,
            None,
            None,
            Some(&target),
            Some(&link),
            Some(dir.path()),
            true,
        )
        .unwrap();
        assert_eq!(cmd.program, "irori");
        assert!(cmd.args.is_empty());
        assert_eq!(cmd.working_dir.as_deref(), Some(dir.path()));
    }
}

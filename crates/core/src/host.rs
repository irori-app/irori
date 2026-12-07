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

use anyhow::Result;

use crate::process::{self, CommandSpec, RunOptions};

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
/// a path that must be an executable file). `None` when it has none.
pub async fn find_program(name: &str) -> Option<PathBuf> {
    if !is_flatpak() {
        return which::which(name).ok();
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
}

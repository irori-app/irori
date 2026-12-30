//! Launching a package-manager update command in the user's system terminal.
//!
//! Only static commands from [`super::InstallKind::update_command`] are ever
//! passed here. Running the package manager inside an interactive terminal
//! keeps `sudo` prompts, conflicts, and progress visible instead of running
//! privileged upgrades blindly in the background.

use anyhow::Result;

/// Known Linux terminal emulators, in preference order after `$TERMINAL` and
/// `xdg-terminal-exec`.
#[cfg(any(target_os = "linux", test))]
const LINUX_TERMINALS: &[&str] = &[
    "xdg-terminal-exec",
    "konsole",
    "ptyxis",
    "gnome-terminal",
    "kgx",
    "cosmic-term",
    "xfce4-terminal",
    "alacritty",
    "kitty",
    "foot",
    "ghostty",
    "wezterm",
    "tilix",
    "mate-terminal",
    "lxterminal",
    "x-terminal-emulator",
    "xterm",
];

/// Build a POSIX `sh -c` script that displays `command`, runs it interactively,
/// reports the outcome, and waits for Enter before closing.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn shell_script(
    heading: &str,
    command: &str,
    success_message: &str,
    failure_label: &str,
) -> String {
    let escaped_heading = heading.replace('\'', "'\\''");
    let escaped_label = command.replace('\'', "'\\''");
    let escaped_success = success_message.replace('\'', "'\\''");
    let escaped_failure = failure_label.replace('\'', "'\\''");
    format!(
        "printf '\\n  %s\\n  > %s\\n\\n' '{escaped_heading}' '{escaped_label}'\n\
         {command}\n\
         status=$?\n\
         printf '\\n'\n\
         if [ \"$status\" -eq 0 ]; then\n\
           printf '%s\\n' '{escaped_success}'\n\
         else\n\
           printf '%s exited with code %s.\\n' '{escaped_failure}' \"$status\"\n\
         fi\n\
         printf 'Press Enter to close...'\n\
         IFS= read -r _\n\
         exit \"$status\"\n"
    )
}

/// Build the POSIX `sh -c` script that displays `update_command`, runs it
/// interactively, reports the outcome, and waits for Enter before closing.
#[cfg(test)]
pub(crate) fn update_shell_script(update_command: &str) -> String {
    shell_script(
        "Irori update",
        update_command,
        "Update finished. Restart Irori to use the new version.",
        "Update",
    )
}

/// Build the argument vector for launching `script` through `terminal_bin`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn terminal_args(terminal_bin: &str, script: &str) -> Vec<String> {
    let base = std::path::Path::new(terminal_bin)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(terminal_bin);
    let mut args = match base {
        "xdg-terminal-exec" | "foot" => Vec::new(),
        "ptyxis" | "gnome-terminal" | "kgx" | "kitty" => vec!["--".to_string()],
        "xfce4-terminal" | "mate-terminal" => vec!["-x".to_string()],
        "wezterm" => vec!["start".to_string(), "--".to_string()],
        _ => vec!["-e".to_string()],
    };
    args.push("sh".to_string());
    args.push("-c".to_string());
    args.push(script.to_string());
    args
}

/// Choose the best available Linux terminal binary, honoring `$TERMINAL` first.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn pick_terminal(
    env_terminal: Option<&str>,
    mut resolve: impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    if let Some(candidate) = env_terminal
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
        && let Some(found) = resolve(candidate)
    {
        return Some(found);
    }
    for name in LINUX_TERMINALS {
        if let Some(found) = resolve(name) {
            return Some(found);
        }
    }
    None
}

/// Detect whether a usable system terminal exists for running update commands.
pub fn has_terminal() -> bool {
    #[cfg(target_os = "linux")]
    {
        detect_linux_terminal().is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Whether this Flatpak install tracks a configured remote repository (such as
/// Flathub) rather than a standalone `.flatpak` bundle without a remote URL.
/// Defaults to `true` if the host `flatpak` CLI cannot be queried so Flathub
/// installs never regress.
pub(super) fn detect_flatpak_has_remote() -> bool {
    #[cfg(target_os = "linux")]
    {
        let app_id = std::env::var("FLATPAK_ID")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "app.irori.Irori".to_string());
        let output = std::process::Command::new("flatpak-spawn")
            .args([
                "--host",
                "sh",
                "-c",
                "origin=$(flatpak info --show-origin \"$1\" 2>/dev/null) || exit 1; printf '%s\\n---\\n' \"$origin\"; flatpak remotes --show-disabled --columns=name,url 2>/dev/null || true",
                "sh",
                &app_id,
            ])
            .output();
        let Ok(out) = output else {
            return true;
        };
        if !out.status.success() {
            return true;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let Some((origin, remotes)) = stdout.split_once("\n---\n") else {
            return true;
        };
        super::flatpak_origin_has_remote(origin, remotes)
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Launch `command` in a detached system terminal window.
pub fn launch_command(
    heading: &str,
    command: &str,
    success_message: &str,
    failure_label: &str,
) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use anyhow::Context as _;
        let terminal = detect_linux_terminal().context(
            "No supported terminal emulator was found. Copy the command and run it in your terminal.",
        )?;
        let script = shell_script(heading, command, success_message, failure_label);
        let args = terminal_args(&terminal, &script);
        let spec = irori_core_io::host::command(
            irori_core::cmd_spec::CommandSpec::new(&terminal).args(args),
        );
        spawn_detached(&spec).with_context(|| format!("Couldn't start {terminal}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (heading, command, success_message, failure_label);
        anyhow::bail!("Running commands in a terminal is only supported on Linux");
    }
}

/// Launch `update_command` in a detached system terminal window.
pub(crate) fn launch_update(update_command: &'static str) -> Result<()> {
    launch_command(
        "Irori update",
        update_command,
        "Update finished. Restart Irori to use the new version.",
        "Update",
    )
}

#[cfg(target_os = "linux")]
fn detect_linux_terminal() -> Option<String> {
    let env_terminal = std::env::var("TERMINAL").ok();
    if irori_core_io::host::is_flatpak() {
        let mut names: Vec<&str> = Vec::with_capacity(LINUX_TERMINALS.len() + 1);
        if let Some(t) = env_terminal
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
        {
            names.push(t);
        }
        names.extend_from_slice(LINUX_TERMINALS);
        return probe_host_terminal(&names);
    }
    pick_terminal(env_terminal.as_deref(), |name| {
        which::which(name)
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
    })
}

/// Resolve the first available host terminal inside a Flatpak sandbox with one
/// fast `flatpak-spawn --host` invocation.
#[cfg(target_os = "linux")]
fn probe_host_terminal(candidates: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new("flatpak-spawn");
    cmd.args([
        "--host",
        "sh",
        "-c",
        "for t in \"$@\"; do p=$(command -v \"$t\" 2>/dev/null) && case \"$p\" in /*) printf '%s\\n' \"$p\"; exit 0;; esac; done; exit 1",
        "sh",
    ]);
    cmd.args(candidates);
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with('/'))
        .map(str::to_string)
}

#[cfg(target_os = "linux")]
fn spawn_detached(spec: &irori_core::cmd_spec::CommandSpec) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt as _;
    let mut command = std::process::Command::new(&spec.program);
    command
        .args(&spec.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0);
    if let Some(dir) = &spec.cwd {
        command.current_dir(dir);
    }
    for (k, v) in &spec.env {
        command.env(k, v);
    }
    for k in &spec.env_remove {
        command.env_remove(k);
    }
    command.spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_env_terminal_before_fallbacks() {
        let picked = pick_terminal(Some("ghostty"), |name| match name {
            "ghostty" => Some("/usr/bin/ghostty".into()),
            "konsole" => Some("/usr/bin/konsole".into()),
            _ => None,
        });
        assert_eq!(picked.as_deref(), Some("/usr/bin/ghostty"));
    }

    #[test]
    fn ignores_blank_or_multiword_env_terminal_and_falls_back() {
        let picked = pick_terminal(Some("konsole --new-tab"), |name| match name {
            "konsole" => Some("/usr/bin/konsole".into()),
            _ => None,
        });
        assert_eq!(picked.as_deref(), Some("/usr/bin/konsole"));

        let none = pick_terminal(Some("  "), |_| None);
        assert_eq!(none, None);
    }

    #[test]
    fn builds_expected_terminal_arg_conventions() {
        assert_eq!(
            terminal_args("/usr/bin/xdg-terminal-exec", "echo ok"),
            vec!["sh", "-c", "echo ok"]
        );
        assert_eq!(
            terminal_args("/usr/bin/konsole", "echo ok"),
            vec!["-e", "sh", "-c", "echo ok"]
        );
        assert_eq!(
            terminal_args("/usr/bin/ptyxis", "echo ok"),
            vec!["--", "sh", "-c", "echo ok"]
        );
        assert_eq!(
            terminal_args("/usr/bin/gnome-terminal", "echo ok"),
            vec!["--", "sh", "-c", "echo ok"]
        );
        assert_eq!(
            terminal_args("/usr/bin/xfce4-terminal", "echo ok"),
            vec!["-x", "sh", "-c", "echo ok"]
        );
        assert_eq!(
            terminal_args("/usr/bin/wezterm", "echo ok"),
            vec!["start", "--", "sh", "-c", "echo ok"]
        );
        assert_eq!(
            terminal_args("/usr/bin/kitty", "echo ok"),
            vec!["--", "sh", "-c", "echo ok"]
        );
        assert_eq!(
            terminal_args("/usr/bin/foot", "echo ok"),
            vec!["sh", "-c", "echo ok"]
        );
    }

    #[test]
    fn update_shell_script_prints_and_runs_command_cleanly() {
        let script = update_shell_script("sudo pacman -Syu irori");
        assert!(script.contains("sudo pacman -Syu irori"));
        assert!(script.contains("Press Enter to close..."));
        assert!(script.contains("exit \"$status\""));
    }
}

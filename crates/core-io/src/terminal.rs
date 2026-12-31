//! Direct-argv Linux terminal emulator detection and command wrapping for
//! freedesktop `.desktop` entries with `Terminal=true`.
//!
//! Never spawns an intermediate `sh -c` shell when launching a game inside a
//! terminal: arguments are passed directly as argv after the terminal's
//! execute separator (`-e`, `-x`, `--`, `start --`, etc.).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::host;
use crate::process::{self, CommandSpec, RunOptions};

/// A detected Linux terminal emulator and the leading arguments required before
/// the target program's argv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSpec {
    pub program: PathBuf,
    pub exec_args: Vec<String>,
}

/// Ordered candidate Linux terminal emulators and their direct-argv flags.
///
/// Entries are looked up by variable name so Nix packaging tests treat them as
/// user-installed host terminals rather than bundled runtime tools.
pub const LINUX_TERMINALS: &[(&str, &[&str])] = &[
    ("x-terminal-emulator", &["-e"]),
    ("xdg-terminal-exec", &[]),
    ("kgx", &["-e"]),
    ("ptyxis", &["--"]),
    ("gnome-terminal", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("mate-terminal", &["-x"]),
    ("kitty", &["--"]),
    ("alacritty", &["-e"]),
    ("wezterm", &["start", "--"]),
    ("foot", &["--"]),
    ("ghostty", &["-e"]),
    ("tilix", &["-e"]),
    ("terminator", &["-x"]),
    ("lxterminal", &["-e"]),
    ("urxvt", &["-e"]),
    ("xterm", &["-e"]),
];

/// Static host probe script for Flatpak sandboxes: checks `$TERMINAL` first,
/// then each candidate binary passed via `"$@"`, printing `ENV\t<raw>` or
/// `BIN\t<resolved_path>`.
const HOST_TERMINAL_PROBE_SCRIPT: &str = r#"
if [ -n "$TERMINAL" ]; then
    printf 'ENV\t%s\n' "$TERMINAL"
fi
for bin in "$@"; do
    found=$(command -v "$bin" 2>/dev/null || true)
    case "$found" in
        /*) printf 'BIN\t%s\n' "$found"; exit 0 ;;
    esac
done
"#;

const HOST_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Default execute-flag vector for a terminal binary name (basename).
pub(crate) fn default_exec_args_for(program: &Path) -> Vec<String> {
    let base = program
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    for &(name, flags) in LINUX_TERMINALS {
        if base.eq_ignore_ascii_case(name) {
            return flags.iter().map(|s| (*s).to_string()).collect();
        }
    }
    vec!["-e".into()]
}

/// Resolve a `$TERMINAL` value (e.g. `alacritty`, `wezterm start --`, or
/// `/usr/bin/kitty --`) into a [`TerminalSpec`] using `lookup` for bare names.
pub(crate) fn resolve_env_terminal(
    raw: &str,
    lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<TerminalSpec> {
    let mut parts = process::split_unix_args(raw.trim()).into_iter();
    let bin = parts.next().filter(|s| !s.is_empty())?;
    let extra: Vec<String> = parts.collect();
    let program = if bin.contains('/') {
        let path = irori_core::paths::expand_home(&bin);
        lookup(path.to_string_lossy().as_ref()).or_else(|| path.is_file().then_some(path))?
    } else {
        lookup(&bin)?
    };
    let exec_args = if extra.is_empty() {
        default_exec_args_for(&program)
    } else {
        extra
    };
    Some(TerminalSpec { program, exec_args })
}

/// Detect the preferred Linux terminal emulator using an explicit `$TERMINAL`
/// value (if any) and a `PATH`/executable lookup closure.
pub(crate) fn detect_terminal_with(
    env_terminal: Option<&str>,
    lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<TerminalSpec> {
    if let Some(raw) = env_terminal.map(str::trim).filter(|s| !s.is_empty())
        && let Some(spec) = resolve_env_terminal(raw, lookup)
    {
        return Some(spec);
    }
    for &(name, flags) in LINUX_TERMINALS {
        if let Some(program) = lookup(name) {
            return Some(TerminalSpec {
                program,
                exec_args: flags.iter().map(|s| (*s).to_string()).collect(),
            });
        }
    }
    None
}

/// Detect a Linux terminal emulator on the current host (including through
/// `flatpak-spawn --host` when running inside a Flatpak sandbox).
pub async fn detect_host_terminal() -> Option<TerminalSpec> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    if host::is_flatpak() {
        if !host::can_spawn_host().await {
            return None;
        }
        return detect_flatpak_host_terminal().await;
    }
    let env_term = std::env::var("TERMINAL").ok();
    irori_core::task::spawn_blocking(move || {
        detect_terminal_with(env_term.as_deref(), &|name| which::which(name).ok())
    })
    .await
    .ok()
    .flatten()
}

async fn detect_flatpak_host_terminal() -> Option<TerminalSpec> {
    let mut spec = CommandSpec::new("sh").args(["-c", HOST_TERMINAL_PROBE_SCRIPT, "sh"]);
    for &(name, _) in LINUX_TERMINALS {
        spec = spec.arg(name);
    }
    let wrapped = host::flatpak_spawn(spec, false);
    let (out, timed_out) =
        process::run_with_timeout(&wrapped, RunOptions::default(), HOST_PROBE_TIMEOUT)
            .await
            .ok()?;
    if timed_out || out.aborted {
        return None;
    }
    let mut env_raw: Option<String> = None;
    let mut fallback_bin: Option<PathBuf> = None;
    for line in out.stdout.lines() {
        if let Some(val) = line.strip_prefix("ENV\t") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                env_raw = Some(trimmed.to_string());
            }
        } else if let Some(val) = line.strip_prefix("BIN\t") {
            let trimmed = val.trim();
            if trimmed.starts_with('/') {
                fallback_bin = Some(PathBuf::from(trimmed));
            }
        }
    }
    if let Some(raw) = env_raw {
        let mut parts = process::split_unix_args(&raw).into_iter();
        if let Some(bin) = parts.next().filter(|s| !s.is_empty())
            && let Some(resolved) = host::find_program(&bin).await
        {
            let extra: Vec<String> = parts.collect();
            let exec_args = if extra.is_empty() {
                default_exec_args_for(&resolved)
            } else {
                extra
            };
            return Some(TerminalSpec {
                program: resolved,
                exec_args,
            });
        }
    }
    fallback_bin.map(|program| TerminalSpec {
        exec_args: default_exec_args_for(&program),
        program,
    })
}

/// Wrap `(program, args)` directly inside `term` without any shell invocation.
pub fn wrap_exec_in_terminal(
    term: &TerminalSpec,
    program: &Path,
    args: &[String],
) -> (PathBuf, Vec<String>) {
    let mut out = Vec::with_capacity(term.exec_args.len() + 1 + args.len());
    out.extend(term.exec_args.iter().cloned());
    out.push(program.to_string_lossy().into_owned());
    out.extend(args.iter().cloned());
    (term.program.clone(), out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_terminal_takes_precedence_and_preserves_extra_args() {
        let lookup = |name: &str| match name {
            "wezterm" => Some(PathBuf::from("/usr/bin/wezterm")),
            "xterm" => Some(PathBuf::from("/usr/bin/xterm")),
            _ => None,
        };
        let spec = detect_terminal_with(Some("wezterm start --always-new-process --"), &lookup)
            .expect("terminal");
        assert_eq!(spec.program, PathBuf::from("/usr/bin/wezterm"));
        assert_eq!(spec.exec_args, vec!["start", "--always-new-process", "--"]);
    }

    #[test]
    fn env_terminal_without_flags_uses_known_default_separator() {
        let lookup = |name: &str| match name {
            "kitty" => Some(PathBuf::from("/usr/bin/kitty")),
            _ => None,
        };
        let spec = detect_terminal_with(Some("kitty"), &lookup).expect("kitty");
        assert_eq!(spec.program, PathBuf::from("/usr/bin/kitty"));
        assert_eq!(spec.exec_args, vec!["--"]);
    }

    #[test]
    fn falls_back_through_standard_terminal_order() {
        let lookup = |name: &str| match name {
            "konsole" => Some(PathBuf::from("/usr/bin/konsole")),
            "xterm" => Some(PathBuf::from("/usr/bin/xterm")),
            _ => None,
        };
        let spec = detect_terminal_with(Some("nonexistent-term"), &lookup).expect("konsole");
        assert_eq!(spec.program, PathBuf::from("/usr/bin/konsole"));
        assert_eq!(spec.exec_args, vec!["-e"]);
    }

    #[test]
    fn wrap_exec_in_terminal_passes_direct_argv_without_shell() {
        let term = TerminalSpec {
            program: PathBuf::from("/usr/bin/alacritty"),
            exec_args: vec!["-e".into()],
        };
        let (prog, argv) = wrap_exec_in_terminal(
            &term,
            Path::new("/usr/games/nethack"),
            &["-u".into(), "Hero; rm -rf /".into()],
        );
        assert_eq!(prog, PathBuf::from("/usr/bin/alacritty"));
        assert_eq!(
            argv,
            vec!["-e", "/usr/games/nethack", "-u", "Hero; rm -rf /"]
        );
        assert!(!argv.iter().any(|a| a == "sh" || a == "-c"));
    }
}

//! Pure helpers and POSIX shell trampoline for combining Gamescope with the
//! Linux bubblewrap (`bwrap`) sandbox.
//!
//! When Gamescope wraps `bwrap`, Gamescope creates its nested Xwayland display
//! (`DISPLAY`), Wayland compositor socket (`GAMESCOPE_WAYLAND_DISPLAY` and
//! optionally `WAYLAND_DISPLAY` with `--expose-wayland`), and session variables
//! at runtime. The trampoline captures only those allowlisted runtime values
//! and validated sockets before `exec`'ing `env -i bwrap`, so session secrets
//! never enter `bwrap` and host display sockets stay hidden.

use std::path::Path;

/// POSIX `/bin/sh` trampoline run by Gamescope before `env -i bwrap`.
///
/// Positional parameters: `$1` = host `XDG_RUNTIME_DIR` (or empty),
/// `$2` = `env` binary path (or empty), `$3` = `bwrap` path, `$4..` = static
/// `bwrap` flags (without `--clearenv`, `--tmpfs /tmp`, `--tmpfs /run`, or
/// `--perms 0700 --dir $XDG_RUNTIME_DIR`), `--`, and the game command.
const GAMESCOPE_SANDBOX_SH: &str = concat!(
    "r=$1; e=$2; b=$3; shift 3\n",
    "gs_wl=${GAMESCOPE_WAYLAND_DISPLAY-}\n",
    "case $gs_wl in \"\"|.|..|*/*) gs_wl= ;; esac\n",
    "wl=${WAYLAND_DISPLAY-}\n",
    "case $wl in \"\"|.|..|*/*) wl= ;; esac\n",
    "if [ -n \"${ENABLE_GAMESCOPE_WSI+x}\" ]; then set -- --setenv ENABLE_GAMESCOPE_WSI \"$ENABLE_GAMESCOPE_WSI\" \"$@\"; fi\n",
    "if [ -n \"${STEAM_GAME_DISPLAY_0+x}\" ]; then set -- --setenv STEAM_GAME_DISPLAY_0 \"$STEAM_GAME_DISPLAY_0\" \"$@\"; fi\n",
    "if [ -n \"${XDG_CURRENT_DESKTOP+x}\" ]; then set -- --setenv XDG_CURRENT_DESKTOP \"$XDG_CURRENT_DESKTOP\" \"$@\"; fi\n",
    "if [ -n \"${XDG_SESSION_TYPE+x}\" ]; then set -- --setenv XDG_SESSION_TYPE \"$XDG_SESSION_TYPE\" \"$@\"; fi\n",
    "if [ -n \"$gs_wl\" ]; then set -- --setenv GAMESCOPE_WAYLAND_DISPLAY \"$gs_wl\" \"$@\"; fi\n",
    "if [ -n \"$wl\" ] && { [ -z \"${GAMESCOPE_WAYLAND_DISPLAY-}\" ] || [ \"$wl\" = \"$gs_wl\" ]; }; then set -- --setenv WAYLAND_DISPLAY \"$wl\" \"$@\"; fi\n",
    "if [ -n \"${DISPLAY+x}\" ]; then set -- --setenv DISPLAY \"$DISPLAY\" \"$@\"; fi\n",
    "if [ -n \"$r\" ]; then\n",
    "  ws=$gs_wl\n",
    "  if [ -z \"${GAMESCOPE_WAYLAND_DISPLAY-}\" ]; then ws=$wl; fi\n",
    "  if [ -n \"$ws\" ]; then set -- --ro-bind-try \"$r/$ws\" \"$r/$ws\" \"$@\"; fi\n",
    "  set -- --perms 0700 --dir \"$r\" \"$@\"\n",
    "fi\n",
    "d1=${DISPLAY-}\n",
    "d2=${STEAM_GAME_DISPLAY_0-}\n",
    "if [ \"$d2\" = \"$d1\" ]; then d2=; fi\n",
    "for d in \"$d2\" \"$d1\"; do\n",
    "  case $d in :*) rest=${d#:} ;; unix:*) rest=${d#unix:} ;; *) rest= ;; esac\n",
    "  num=${rest%%.*}\n",
    "  case $num in \"\"|*[!0123456789]*) ;; *) set -- --ro-bind-try \"/tmp/.X11-unix/X$num\" \"/tmp/.X11-unix/X$num\" \"$@\" ;; esac\n",
    "done\n",
    "set -- --clearenv --tmpfs /tmp --tmpfs /run \"$@\"\n",
    "if [ -n \"$e\" ]; then exec \"$e\" -i \"$b\" \"$@\"; else exec \"$b\" \"$@\"; fi",
);

/// Leading argv tokens for launching `bwrap` inside a Gamescope wrapper.
pub fn trampoline_prefix(
    runtime_dir: Option<&Path>,
    env_program: Option<&Path>,
    bwrap: &str,
) -> Vec<String> {
    vec![
        "/bin/sh".into(),
        "-c".into(),
        GAMESCOPE_SANDBOX_SH.into(),
        "irori-sandbox-gamescope".into(),
        runtime_dir
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        env_program
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        bwrap.to_string(),
    ]
}

/// Whether `key` is a display or session variable owned by Gamescope at runtime
/// and therefore omitted from static pre-Gamescope `host.env` `--setenv` pairs.
pub fn is_gamescope_runtime_env(key: &str) -> bool {
    matches!(
        key,
        "DISPLAY"
            | "WAYLAND_DISPLAY"
            | "GAMESCOPE_WAYLAND_DISPLAY"
            | "XDG_SESSION_TYPE"
            | "XDG_CURRENT_DESKTOP"
            | "XAUTHORITY"
            | "ENABLE_GAMESCOPE_WSI"
    ) || key.starts_with("STEAM_GAME_DISPLAY_")
}

/// Whether `socket` is a host Wayland/Gamescope display socket under
/// `runtime_dir` that must not be statically bound into a Gamescope sandbox.
pub fn is_host_display_socket(
    socket: &Path,
    runtime_dir: &Path,
    host_wayland: Option<&str>,
) -> bool {
    if host_wayland.is_some_and(|w| !w.is_empty() && socket == runtime_dir.join(w)) {
        return true;
    }
    socket.parent() == Some(runtime_dir)
        && socket
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("wayland-") || n.starts_with("gamescope-"))
}

/// Whether `exe` (matched by basename) is an outer user wrapper that launches
/// Gamescope (`gamescope`, `scopebuddy`, `scb`).
pub fn is_outer_gamescope_wrapper(exe: &str) -> bool {
    Path::new(exe.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| matches!(name, "gamescope" | "scopebuddy" | "scb"))
}

#[cfg(test)]
#[path = "gamescope_sandbox_tests.rs"]
mod tests;

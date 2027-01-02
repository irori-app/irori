use std::path::Path;

use super::{
    is_gamescope_runtime_env, is_host_display_socket, is_outer_gamescope_wrapper, trampoline_prefix,
};

#[test]
fn gamescope_runtime_env_filter_matches_only_display_and_session_vars() {
    for key in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "GAMESCOPE_WAYLAND_DISPLAY",
        "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
        "XAUTHORITY",
        "ENABLE_GAMESCOPE_WSI",
        "STEAM_GAME_DISPLAY_0",
        "STEAM_GAME_DISPLAY_1",
    ] {
        assert!(is_gamescope_runtime_env(key), "expected filtered: {key}");
    }
    for key in [
        "LANG",
        "HOME",
        "PATH",
        "XDG_RUNTIME_DIR",
        "MANGOHUD_CONFIGFILE",
        "GAMESCOPE_FPS_LIMIT",
        "PULSE_SERVER",
        "WINEPREFIX",
    ] {
        assert!(!is_gamescope_runtime_env(key), "expected kept: {key}");
    }
}

#[test]
fn host_display_socket_filter_drops_wayland_and_keeps_audio() {
    let rt = Path::new("/run/user/1000");
    for hidden in [
        "/run/user/1000/wayland-0",
        "/run/user/1000/wayland-1",
        "/run/user/1000/gamescope-0",
        "/run/user/1000/custom-compositor",
    ] {
        assert!(
            is_host_display_socket(Path::new(hidden), rt, Some("custom-compositor")),
            "expected hidden: {hidden}"
        );
    }
    for kept in [
        "/run/user/1000/pipewire-0",
        "/run/user/1000/pulse/native",
        "/tmp/pulse-sock",
    ] {
        assert!(
            !is_host_display_socket(Path::new(kept), rt, Some("wayland-0")),
            "expected kept: {kept}"
        );
    }
}

#[test]
fn outer_gamescope_wrapper_matches_gamescope_and_scopebuddy_only() {
    for matched in [
        "gamescope",
        "/usr/bin/gamescope",
        "scopebuddy",
        "/usr/local/bin/scopebuddy",
        "scb",
        "/usr/bin/scb",
    ] {
        assert!(is_outer_gamescope_wrapper(matched), "{matched}");
    }
    for other in [
        "gamemoderun",
        "/usr/bin/gamemoderun",
        "game-performance",
        "mangohud",
        "strace",
        "",
    ] {
        assert!(!is_outer_gamescope_wrapper(other), "{other}");
    }
}

#[test]
fn trampoline_prefix_preserves_empty_placeholders() {
    let with_both = trampoline_prefix(
        Some(Path::new("/run/user/1000")),
        Some(Path::new("/usr/bin/env")),
        "/usr/bin/bwrap",
    );
    assert_eq!(with_both.len(), 7);
    assert_eq!(with_both[0], "/bin/sh");
    assert_eq!(with_both[1], "-c");
    assert_eq!(with_both[3], "irori-sandbox-gamescope");
    assert_eq!(with_both[4], "/run/user/1000");
    assert_eq!(with_both[5], "/usr/bin/env");
    assert_eq!(with_both[6], "/usr/bin/bwrap");

    let empty = trampoline_prefix(None, None, "/usr/bin/bwrap");
    assert_eq!(empty[4], "");
    assert_eq!(empty[5], "");
    assert_eq!(empty[6], "/usr/bin/bwrap");
}

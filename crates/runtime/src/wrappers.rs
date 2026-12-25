//! The wrapper chain placed in front of a game: gamescope, the user's
//! wrappers, MangoHud, GameMode, the sandbox and (for native games on the
//! Steam runtime) umu-run.

use irori_core::GameSettings;
use irori_core::GamescopeSettings;
use irori_core::process::split_args;

/// Installed `gamescope` version string, or `None` when not on `PATH`.
pub async fn gamescope_version() -> Option<String> {
    let spec = irori_core::process::CommandSpec::new("gamescope").arg("--version");
    let out = crate::discovery::run_with_timeout(&spec, std::time::Duration::from_secs(3)).await?;
    let text = if out.stdout.trim().is_empty() {
        out.stderr
    } else {
        out.stdout
    };
    parse_gamescope_version(&text).map(str::to_owned)
}

fn parse_gamescope_version(text: &str) -> Option<&str> {
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once("gamescope version")
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return rest
                .split_whitespace()
                .next()
                .filter(|token| !token.starts_with('('));
        }
    }
    text.lines()
        .find_map(|line| line.split_whitespace().next_back())
}

/// Whether games run inside gamescope.
pub fn gamescope_enabled(gs: &GamescopeSettings) -> bool {
    gs.is_enabled()
}

/// gamescope arguments after the binary, ending with `--`.
///
/// `new_cli` selects the 3.12+ flags (`-F`/`-S`), detected by looking for
/// `-F, --filter` in `gamescope --help`. With `show_mangohud`, MangoHud runs
/// inside gamescope through `--mangoapp`.
pub fn gamescope_args(gs: &GamescopeSettings, show_mangohud: bool, new_cli: bool) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let set = |s: &str| !s.trim().is_empty();
    if gs.sets_window() {
        for (flag, value) in [
            ("-w", &gs.game_width),
            ("-h", &gs.game_height),
            ("-W", &gs.upscale_width),
            ("-H", &gs.upscale_height),
        ] {
            if set(value) {
                args.push(flag.into());
                args.push(value.trim().into());
            }
        }
        if gs.enable_upscaling {
            match (gs.upscale_method.as_str(), new_cli) {
                ("fsr", true) => args.extend(["-F".into(), "fsr".into()]),
                ("fsr", false) => args.push("-U".into()),
                ("nis", true) => args.extend(["-F".into(), "nis".into()]),
                ("nis", false) => args.push("-Y".into()),
                ("integer", true) => args.extend(["-S".into(), "integer".into()]),
                ("integer", false) => args.push("-i".into()),
                ("stretch", true) => args.extend(["-S".into(), "stretch".into()]),
                _ => {}
            }
        }
        match gs.window_type.as_str() {
            "fullscreen" => args.push("-f".into()),
            "borderless" => args.push("-b".into()),
            _ => {}
        }
    }
    let extra = split_args(&gs.additional_options);
    if gs.enable_limiter {
        if set(&gs.fps_limiter) {
            let cap = gs.fps_limiter.trim();
            args.push("-r".into());
            args.push(cap.into());
            if new_cli
                && !extra
                    .iter()
                    .any(|a| a == "--framerate-limit" || a.starts_with("--framerate-limit="))
            {
                args.push("--framerate-limit".into());
                args.push(cap.into());
            }
        }
        if set(&gs.fps_limiter_no_focus) {
            args.push("-o".into());
            args.push(gs.fps_limiter_no_focus.trim().into());
        }
    }
    if gs.enable_force_grab_cursor {
        args.push("--force-grab-cursor".into());
    }
    if gs.sets_window()
        && gs.enable_upscaling
        && matches!(gs.upscale_method.as_str(), "fsr" | "nis")
        && let Ok(sharp) = gs.sharpness.trim().parse::<u8>()
        && !extra
            .iter()
            .any(|a| a == "--sharpness" || a.starts_with("--sharpness="))
    {
        args.push("--sharpness".into());
        args.push(sharp.min(20).to_string());
    }
    if set(&gs.prefer_output)
        && !extra
            .iter()
            .any(|a| a == "-O" || a == "--prefer-output" || a.starts_with("--prefer-output="))
    {
        args.push("--prefer-output".into());
        args.push(gs.prefer_output.trim().into());
    }
    if gs.enable_adaptive_sync && !extra.iter().any(|a| a == "--adaptive-sync") {
        args.push("--adaptive-sync".into());
    }
    if gs.enable_hdr && !extra.iter().any(|a| a == "--hdr-enabled") {
        args.push("--hdr-enabled".into());
    }
    if gs.expose_wayland && !extra.iter().any(|a| a == "--expose-wayland") {
        args.push("--expose-wayland".into());
    }
    if gs.steam_integration && !extra.iter().any(|a| a == "-e" || a == "--steam") {
        args.push("-e".into());
    }
    if show_mangohud {
        args.push("--mangoapp".into());
    }
    args.extend(extra);
    args.push("--".into());
    args
}

/// Resolved wrapper programs for one launch.
#[derive(Debug, Clone, Default)]
pub struct WrapperParts {
    /// `[gamescope, args…, --]`; empty when gamescope is off or missing.
    pub gamescope: Vec<String>,
    /// Optional `[mangohud, ...]` wrapper for Linux games (OpenGL + Vulkan).
    pub mangohud: Vec<String>,
    /// `gamemoderun` when GameMode is enabled.
    pub gamemode: Option<String>,
    /// `[mako-launch]` when MAKO generates the game's frames.
    pub frame_generation: Vec<String>,
    /// `[umu-run]` for native games on the Steam runtime.
    pub steam_runtime: Vec<String>,
    /// `[bwrap, options…, --]` when the game runs sandboxed
    /// ([`crate::sandbox`]).
    pub sandbox: Vec<String>,
}

/// The wrapper chain, outermost first, in Heroic's order: gamescope, user
/// wrappers, MAKO's launcher (Irori's own), MangoHud (only without
/// gamescope, which uses `--mangoapp` instead), gamemoderun, then umu-run.
/// Empty arguments are dropped from non-sandbox wrappers, but preserved in
/// `parts.sandbox` where positional pairs like `--setenv LANGUAGE ""` need them.
///
/// A sandboxed game has gamescope and gamemoderun outside the sandbox, as
/// they need the compositor and D-Bus (gamemoderun then registers the
/// sandbox, which lives as long as the game), and the rest inside it.
/// Like [`setup_wrappers`], consuming `parts` by value to avoid cloning
/// wrapper argv vectors.
pub fn setup_wrappers_owned(gs: &GameSettings, parts: WrapperParts) -> Vec<Vec<String>> {
    let mut chain: Vec<Vec<String>> = Vec::new();
    let push_cleaned = |chain: &mut Vec<Vec<String>>, cmd: Vec<String>| {
        let cleaned: Vec<String> = cmd.into_iter().filter(|a| !a.is_empty()).collect();
        if !cleaned.is_empty() {
            chain.push(cleaned);
        }
    };
    let has_gamescope = !parts.gamescope.is_empty();
    if has_gamescope {
        push_cleaned(&mut chain, parts.gamescope);
    }
    let sandboxed = parts.sandbox.first().is_some_and(|exe| !exe.is_empty());
    let mut gamemode = parts.gamemode;
    if sandboxed {
        if let Some(gm) = gamemode.take() {
            push_cleaned(&mut chain, vec![gm]);
        }
        chain.push(parts.sandbox);
    }
    for w in &gs.wrapper_options {
        let exe = w.exe.trim();
        if exe.is_empty() {
            continue;
        }
        let mut cmd = vec![exe.to_string()];
        cmd.extend(split_args(&w.args));
        push_cleaned(&mut chain, cmd);
    }
    if !parts.frame_generation.is_empty() {
        push_cleaned(&mut chain, parts.frame_generation);
    }
    let user_has_mangohud = gs.wrapper_options.iter().any(|w| {
        std::path::Path::new(w.exe.trim())
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "mangohud")
    });
    if !has_gamescope && !parts.mangohud.is_empty() && !user_has_mangohud {
        push_cleaned(&mut chain, parts.mangohud);
    }
    if let Some(gm) = gamemode {
        push_cleaned(&mut chain, vec![gm]);
    }
    if !parts.steam_runtime.is_empty() {
        push_cleaned(&mut chain, parts.steam_runtime);
    }
    chain
}

pub fn setup_wrappers(gs: &GameSettings, parts: &WrapperParts) -> Vec<Vec<String>> {
    setup_wrappers_owned(gs, parts.clone())
}

/// Join an argv into one shell-quoted string (Python `shlex.join` style), as
/// store helpers take wrappers through a single `--wrapper` argument.
pub fn shell_join(argv: &[String]) -> String {
    argv.iter()
        .map(|a| shlex_quote(a))
        .collect::<Vec<_>>()
        .join(" ")
}

fn shlex_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".into();
    }
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\"'\"'"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn gamescope_version_ignores_the_compiler() {
        let output = "[gamescope] [Info] console: gamescope version 3.17.1 (gcc 16.2.0)\n";
        assert_eq!(parse_gamescope_version(output), Some("3.17.1"));
        assert_eq!(
            parse_gamescope_version("gamescope version 3.16.24"),
            Some("3.16.24")
        );
        assert_eq!(
            parse_gamescope_version("gamescope version 3.17.1-rc1 (clang 20.1.0)"),
            Some("3.17.1-rc1")
        );
    }

    #[test]
    fn gamescope_version_handles_colored_logs_after_a_warning() {
        let output = "warning: preload failed\n\
            [gamescope] [\x1b[0;34mInfo\x1b[0m]  \x1b[0;37mconsole:\x1b[0m \
            gamescope version 3.17.1 (gcc 16.2.0)\n";
        assert_eq!(parse_gamescope_version(output), Some("3.17.1"));
    }

    #[test]
    fn gamescope_version_stops_at_the_end_of_the_line() {
        let output = "gamescope version \n[gamescope] [Warn] fallback\n";
        assert_eq!(parse_gamescope_version(output), None);
        assert_eq!(parse_gamescope_version("gamescope version\n"), None);
    }

    #[test]
    fn gamescope_version_rejects_compiler_details_without_a_version() {
        let output = "gamescope version  (gcc 16.2.0)";
        assert_eq!(parse_gamescope_version(output), None);
    }

    #[test]
    fn gamescope_version_preserves_the_short_output_fallback() {
        assert_eq!(parse_gamescope_version("gamescope 3.17.1"), Some("3.17.1"));
        assert_eq!(parse_gamescope_version("3.17.1"), Some("3.17.1"));
        assert_eq!(parse_gamescope_version("  \n"), None);
    }

    #[test]
    fn any_gamescope_option_enables_it() {
        let mut gs = GamescopeSettings::default();
        assert!(!gamescope_enabled(&gs));
        gs.additional_options = "  ".into();
        assert!(!gamescope_enabled(&gs));
        gs.additional_options = "--hdr-enabled".into();
        assert!(gamescope_enabled(&gs));
        assert_eq!(gamescope_args(&gs, false, true), ["--hdr-enabled", "--"]);
        let grab = GamescopeSettings {
            enable_force_grab_cursor: true,
            ..Default::default()
        };
        assert!(gamescope_enabled(&grab));
    }

    #[test]
    fn the_switch_decides_when_it_is_set() {
        let on = GamescopeSettings {
            enabled: Some(true),
            window_type: "borderless".into(),
            game_width: "1920".into(),
            game_height: "1080".into(),
            ..Default::default()
        };
        assert!(gamescope_enabled(&on));
        assert_eq!(
            gamescope_args(&on, false, true),
            ["-w", "1920", "-h", "1080", "-b", "--"]
        );
        let off = GamescopeSettings {
            enabled: Some(false),
            enable_upscaling: true,
            enable_limiter: true,
            ..Default::default()
        };
        assert!(!gamescope_enabled(&off));
    }

    use super::*;
    use irori_core::Wrapper;

    fn scope() -> GamescopeSettings {
        GamescopeSettings {
            enabled: None,
            enable_upscaling: true,
            enable_limiter: true,
            enable_force_grab_cursor: true,
            enable_hdr: false,
            window_type: "borderless".into(),
            game_width: "1280".into(),
            game_height: "720".into(),
            upscale_width: "2560".into(),
            upscale_height: "".into(),
            upscale_method: "fsr".into(),
            fps_limiter: "60".into(),
            fps_limiter_no_focus: "15".into(),
            additional_options: "--hdr-enabled -e".into(),
            ..Default::default()
        }
    }

    #[test]
    fn gamescope_new_cli() {
        assert_eq!(
            gamescope_args(&scope(), true, true),
            vec![
                "-w",
                "1280",
                "-h",
                "720",
                "-W",
                "2560",
                "-F",
                "fsr",
                "-b",
                "-r",
                "60",
                "--framerate-limit",
                "60",
                "-o",
                "15",
                "--force-grab-cursor",
                "--mangoapp",
                "--hdr-enabled",
                "-e",
                "--"
            ]
        );
    }

    #[test]
    fn gamescope_old_cli_and_methods() {
        let mut gs = scope();
        gs.enable_limiter = false;
        gs.enable_force_grab_cursor = false;
        gs.additional_options.clear();
        gs.window_type = "fullscreen".into();
        assert_eq!(
            gamescope_args(&gs, false, false),
            vec!["-w", "1280", "-h", "720", "-W", "2560", "-U", "-f", "--"]
        );
        for (method, new, old) in [
            ("nis", vec!["-F", "nis"], vec!["-Y"]),
            ("integer", vec!["-S", "integer"], vec!["-i"]),
            ("stretch", vec!["-S", "stretch"], vec![]),
        ] {
            let g = GamescopeSettings {
                enable_upscaling: true,
                upscale_method: method.into(),
                window_type: "windowed".into(),
                ..Default::default()
            };
            let mut n: Vec<&str> = new.clone();
            n.push("--");
            let mut o: Vec<&str> = old.clone();
            o.push("--");
            assert_eq!(gamescope_args(&g, false, true), n);
            assert_eq!(gamescope_args(&g, false, false), o);
        }
    }

    #[test]
    fn wrapper_order() {
        let gs = GameSettings {
            wrapper_options: vec![
                Wrapper {
                    exe: "strace".into(),
                    args: r#"-f -o "/tmp/a b""#.into(),
                },
                Wrapper {
                    exe: " ".into(),
                    args: "x".into(),
                },
            ],
            ..Default::default()
        };
        let mut parts = WrapperParts {
            gamescope: vec!["/usr/bin/gamescope".into(), "-f".into(), "--".into()],
            mangohud: vec!["/usr/bin/mangohud".into(), "--dlsym".into()],
            gamemode: Some("/usr/bin/gamemoderun".into()),
            steam_runtime: vec!["/usr/bin/umu-run".into()],
            sandbox: Vec::new(),
            frame_generation: Vec::new(),
        };
        assert_eq!(
            setup_wrappers(&gs, &parts),
            vec![
                vec!["/usr/bin/gamescope", "-f", "--"],
                vec!["strace", "-f", "-o", "/tmp/a b"],
                vec!["/usr/bin/gamemoderun"],
                vec!["/usr/bin/umu-run"],
            ]
        );
        parts.gamescope.clear();
        assert_eq!(
            setup_wrappers(&gs, &parts),
            vec![
                vec!["strace", "-f", "-o", "/tmp/a b"],
                vec!["/usr/bin/mangohud", "--dlsym"],
                vec!["/usr/bin/gamemoderun"],
                vec!["/usr/bin/umu-run"],
            ]
        );
        // MAKO's launcher sits inside the user's wrappers, around MangoHud.
        parts.frame_generation = vec!["/home/u/.local/bin/mako-launch".into()];
        assert_eq!(
            setup_wrappers(&gs, &parts)[1..3],
            [
                vec!["/home/u/.local/bin/mako-launch"],
                vec!["/usr/bin/mangohud", "--dlsym"],
            ]
        );
        assert!(setup_wrappers(&GameSettings::default(), &WrapperParts::default()).is_empty());
    }

    #[test]
    fn skips_mangohud_wrapper_when_user_already_configured_one() {
        for user_exe in ["mangohud", "/usr/bin/mangohud"] {
            let gs = GameSettings {
                wrapper_options: vec![Wrapper {
                    exe: user_exe.into(),
                    args: "--dlsym".into(),
                }],
                ..Default::default()
            };
            let parts = WrapperParts {
                mangohud: vec!["/usr/bin/mangohud".into(), "--dlsym".into()],
                gamemode: Some("/usr/bin/gamemoderun".into()),
                ..Default::default()
            };
            assert_eq!(
                setup_wrappers(&gs, &parts),
                vec![vec![user_exe, "--dlsym"], vec!["/usr/bin/gamemoderun"],]
            );
        }
    }

    #[test]
    fn the_sandbox_holds_everything_but_gamescope_and_gamemode() {
        let gs = GameSettings {
            wrapper_options: vec![Wrapper {
                exe: "strace".into(),
                args: "-f".into(),
            }],
            ..Default::default()
        };
        let parts = WrapperParts {
            gamescope: vec!["/usr/bin/gamescope".into(), "--".into()],
            mangohud: vec!["/usr/bin/mangohud".into()],
            gamemode: Some("/usr/bin/gamemoderun".into()),
            steam_runtime: vec!["/usr/bin/umu-run".into()],
            sandbox: vec!["/usr/bin/bwrap".into(), "--unshare-net".into(), "--".into()],
            ..Default::default()
        };
        assert_eq!(
            setup_wrappers(&gs, &parts),
            vec![
                vec!["/usr/bin/gamescope", "--"],
                vec!["/usr/bin/gamemoderun"],
                vec!["/usr/bin/bwrap", "--unshare-net", "--"],
                vec!["strace", "-f"],
                vec!["/usr/bin/umu-run"],
            ]
        );
    }

    #[test]
    fn sandbox_preserves_empty_setenv_values() {
        let gs = GameSettings {
            wrapper_options: vec![Wrapper {
                exe: "strace".into(),
                args: r#"-f """#.into(),
            }],
            ..Default::default()
        };
        let parts = WrapperParts {
            sandbox: vec![
                "/usr/bin/bwrap".into(),
                "--clearenv".into(),
                "--setenv".into(),
                "LANG".into(),
                "en_US.UTF-8".into(),
                "--setenv".into(),
                "LANGUAGE".into(),
                "".into(),
                "--setenv".into(),
                "LC_COLLATE".into(),
                "C.UTF-8".into(),
                "--".into(),
            ],
            ..Default::default()
        };
        let chain = setup_wrappers(&gs, &parts);
        assert_eq!(chain[0], parts.sandbox);
        assert_eq!(chain[1], vec!["strace", "-f"]);
        assert!(shell_join(&chain[0]).contains("--setenv LANGUAGE '' --setenv LC_COLLATE"));
    }

    #[test]
    fn joins_like_shlex() {
        let argv = vec![
            "strace".to_string(),
            "-o".into(),
            "/tmp/a b".into(),
            "it's".into(),
            "".into(),
        ];
        assert_eq!(shell_join(&argv), r#"strace -o '/tmp/a b' 'it'"'"'s' ''"#);
    }

    #[test]
    fn gamescope_hdr_toggle_emits_flag_once() {
        let mut gs = GamescopeSettings {
            enable_hdr: true,
            ..Default::default()
        };
        assert!(gs.is_enabled());
        let args = gamescope_args(&gs, false, true);
        assert_eq!(
            args.iter()
                .filter(|a| a.as_str() == "--hdr-enabled")
                .count(),
            1
        );

        gs.additional_options = "--hdr-enabled --adaptive-sync".into();
        let dedup = gamescope_args(&gs, false, true);
        assert_eq!(
            dedup
                .iter()
                .filter(|a| a.as_str() == "--hdr-enabled")
                .count(),
            1
        );
        assert!(dedup.contains(&"--adaptive-sync".to_string()));
    }

    #[test]
    fn gamescope_vrr_sharpness_output_and_wayland_flags_deduplicate() {
        let mut gs = GamescopeSettings {
            enabled: Some(true),
            enable_upscaling: true,
            upscale_method: "fsr".into(),
            sharpness: "25".into(),
            prefer_output: "DP-1".into(),
            enable_adaptive_sync: true,
            expose_wayland: true,
            steam_integration: true,
            ..Default::default()
        };
        let args = gamescope_args(&gs, false, true);
        assert!(args.windows(2).any(|w| w == ["--sharpness", "20"]));
        assert!(args.windows(2).any(|w| w == ["--prefer-output", "DP-1"]));
        assert!(args.contains(&"--adaptive-sync".to_string()));
        assert!(args.contains(&"--expose-wayland".to_string()));
        assert!(args.contains(&"-e".to_string()));

        // Deduplicate if the user already put the same flags in additional_options.
        gs.additional_options = "--adaptive-sync --sharpness 3 -O HDMI-A-1 -e".into();
        let dedup = gamescope_args(&gs, false, true);
        assert_eq!(
            dedup
                .iter()
                .filter(|a| a.as_str() == "--adaptive-sync")
                .count(),
            1
        );
        assert_eq!(
            dedup.iter().filter(|a| a.as_str() == "--sharpness").count(),
            1
        );
        assert!(!dedup.contains(&"--prefer-output".to_string()));
        assert_eq!(dedup.iter().filter(|a| a.as_str() == "-e").count(), 1);
    }
}

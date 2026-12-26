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
    let valid = |token: &&str| {
        token.split_once('.').is_some_and(|(major, rest)| {
            major.parse::<u32>().is_ok() && rest.starts_with(|c: char| c.is_ascii_digit())
        })
    };
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once("gamescope version")
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return rest.split_whitespace().next().filter(valid);
        }
    }
    text.lines().find_map(|line| {
        let short = line
            .trim()
            .strip_prefix("gamescope ")
            .unwrap_or(line.trim());
        short.split_whitespace().next().filter(valid)
    })
}

/// The binary inside Irori's environment, including the matching Flatpak
/// extension. The launcher uses this same PATH, not the host's PATH.
#[derive(Clone, Debug)]
pub struct GamescopeProbe {
    pub installed: bool,
    pub version: Option<String>,
    pub new_cli: bool,
    pub has_mango: bool,
}

impl GamescopeProbe {
    pub async fn detect() -> Self {
        let bin = which::which("gamescope").ok();
        let (version, new_cli) = match bin.as_deref() {
            Some(bin) => tokio::join!(gamescope_version(), crate::gamescope_new_cli(bin)),
            None => (None, true),
        };
        Self {
            installed: bin.is_some(),
            version,
            new_cli,
            has_mango: which::which("mangohud").is_ok() || which::which("mangoapp").is_ok(),
        }
    }
}

/// Preview just the wrapper, including the HUD and unified cap. An inactive
/// wrapper is previewed as if enabled, but existing implicit switches retain
/// their legacy window semantics. This never probes, launches or writes.
pub fn gamescope_preview(
    app: &irori_core::AppSettings,
    game: &GameSettings,
    native: bool,
    steam: bool,
    probe: Option<&GamescopeProbe>,
) -> (String, Option<crate::frame_limit::FrameLimit>) {
    use crate::hud::launch_env::{HudLaunchInput, build_hud_launch_plan};
    use irori_core::{HudBackend, InstallPlatform};
    let activated;
    let settings = if game.gamescope.is_enabled() {
        game
    } else {
        activated = {
            let mut next = game.clone();
            next.gamescope.enabled = Some(true);
            next
        };
        &activated
    };
    let resolved = irori_core::hud::resolve_effective_hud(
        &app.hud,
        &settings.game_hud,
        settings.show_mangohud,
        settings.show_fps,
        HudBackend::MangoHud,
    );
    let hud = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &resolved,
        config_file: None,
        presets_file: None,
        mangohud_dir: None,
        mangohud_bin_path: None,
        gamescope_enabled: true,
        deck_game_mode: false,
    });
    let platform = if native || settings.no_wine {
        InstallPlatform::Linux
    } else {
        InstallPlatform::Windows
    };
    let (game, limit, mango) = crate::launch_prep::resolve_frame_limits(
        app,
        settings,
        platform,
        false,
        false,
        &hud,
        || probe.is_some_and(|p| p.has_mango),
    );
    let new_cli = steam || probe.is_none_or(|p| p.new_cli);
    let show = hud.use_mangoapp
        || mango.limit_only && (!steam || game.vsync != irori_core::HudVsync::Default);
    let args = gamescope_args(&game.gamescope, show, new_cli);
    (format!("gamescope {}", shell_join(&args)), limit)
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
mod tests;

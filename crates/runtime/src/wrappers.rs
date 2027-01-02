//! The wrapper chain placed in front of a game: gamescope, the user's
//! wrappers, MangoHud, GameMode, the sandbox and (for native games on the
//! Steam runtime) umu-run.

use irori_core::cmd_spec::split_args;
use irori_settings_schema::{GameSettings, GamescopeSettings};

/// Where `gamescope` was found: directly on this process's `PATH` (native
/// install or Flatpak VulkanLayer extension) or on the host via
/// `flatpak-spawn --host`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GamescopeBin {
    Local(std::path::PathBuf),
    Host(std::path::PathBuf),
}

/// Locate `gamescope` on `PATH` or, inside a Flatpak with host-spawn access,
/// on the host system.
pub async fn find_gamescope() -> Option<GamescopeBin> {
    if let Ok(bin) = which::which("gamescope") {
        crate::perf_probes::record_gamescope_bin(true);
        return Some(GamescopeBin::Local(bin));
    }
    if irori_core_io::host::is_flatpak() {
        let found = if irori_core_io::host::can_spawn_host().await {
            irori_core_io::host::find_program("gamescope")
                .await
                .map(GamescopeBin::Host)
        } else {
            None
        };
        crate::perf_probes::record_gamescope_bin(found.is_some());
        return found;
    }
    None
}

/// Leading argv prefix for launching a resolved [`GamescopeBin`].
pub(crate) fn gamescope_wrapper_prefix(found: &GamescopeBin) -> Vec<String> {
    match found {
        GamescopeBin::Local(bin) => vec![bin.to_string_lossy().into_owned()],
        GamescopeBin::Host(bin) => vec![
            "flatpak-spawn".into(),
            "--host".into(),
            "--watch-bus".into(),
            bin.to_string_lossy().into_owned(),
        ],
    }
}

/// Forward composed launch environment variables and removals into a
/// `flatpak-spawn --host --watch-bus <gamescope> ...` wrapper so host-spawned
/// `gamescope` receives `WINEPREFIX`, `PROTONPATH`, `MANGOHUD_CONFIGFILE`,
/// user env vars, and `env_remove` instead of dropping them at the Flatpak
/// boundary.
pub(crate) fn attach_host_gamescope_env(
    gamescope: &mut Vec<String>,
    vars: &crate::env::EnvMap,
    env_remove: &[String],
) {
    const PREFIX: [&str; 3] = ["flatpak-spawn", "--host", "--watch-bus"];
    if gamescope.len() <= PREFIX.len()
        || gamescope
            .get(..PREFIX.len())
            .is_none_or(|head| head.iter().map(String::as_str).ne(PREFIX))
    {
        return;
    }
    let mut forwarded = Vec::with_capacity(env_remove.len() + vars.len());
    for key in env_remove {
        if !key.is_empty() {
            forwarded.push(format!("--unset-env={key}"));
        }
    }
    for (key, value) in vars {
        if !key.is_empty() {
            forwarded.push(format!("--env={key}={value}"));
        }
    }
    gamescope.splice(PREFIX.len()..PREFIX.len(), forwarded);
}

/// Whether `gamescope` on the host (invoked through `flatpak-spawn --host`)
/// supports the 3.12+ CLI (`-F, --filter` in `--help`).
pub async fn gamescope_host_new_cli(bin: &std::path::Path) -> bool {
    static CACHE: once_cell::sync::Lazy<
        parking_lot::Mutex<std::collections::HashMap<std::path::PathBuf, bool>>,
    > = once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(std::collections::HashMap::new()));
    if let Some(&v) = CACHE.lock().get(bin) {
        return v;
    }
    let spec =
        irori_core_io::host::command(irori_core::cmd_spec::CommandSpec::new(bin).arg("--help"));
    let new = crate::discovery::run_with_timeout(&spec, std::time::Duration::from_secs(10))
        .await
        .is_some_and(|r| r.stderr.contains("-F, --filter") || r.stdout.contains("-F, --filter"));
    CACHE.lock().insert(bin.to_path_buf(), new);
    new
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum GamescopeVersionKey {
    Local(std::path::PathBuf, u64, Option<std::time::SystemTime>),
    Host(std::path::PathBuf),
}

fn gamescope_version_key(found: &GamescopeBin) -> Option<GamescopeVersionKey> {
    match found {
        GamescopeBin::Local(bin) => {
            let meta = std::fs::metadata(bin).ok()?;
            Some(GamescopeVersionKey::Local(
                bin.clone(),
                meta.len(),
                meta.modified().ok(),
            ))
        }
        GamescopeBin::Host(bin) => Some(GamescopeVersionKey::Host(bin.clone())),
    }
}

/// Probe and positively cache `gamescope --version` for a resolved
/// [`GamescopeBin`]. Unrecognized or failed invocations are not cached.
async fn gamescope_version_for(found: &GamescopeBin) -> Option<String> {
    static CACHE: once_cell::sync::Lazy<
        parking_lot::Mutex<std::collections::HashMap<GamescopeVersionKey, String>>,
    > = once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(std::collections::HashMap::new()));
    let key = gamescope_version_key(found);
    if let Some(k) = &key
        && let Some(cached) = CACHE.lock().get(k)
    {
        return Some(cached.clone());
    }
    let spec = match found {
        GamescopeBin::Local(bin) => irori_core::cmd_spec::CommandSpec::new(bin).arg("--version"),
        GamescopeBin::Host(bin) => irori_core_io::host::command(
            irori_core::cmd_spec::CommandSpec::new(bin).arg("--version"),
        ),
    };
    let version = crate::discovery::run_with_timeout(&spec, std::time::Duration::from_secs(3))
        .await
        .and_then(|out| parse_gamescope_output(&out.stdout, &out.stderr));
    if let (Some(k), Some(ver)) = (key, &version) {
        CACHE.lock().insert(k, ver.clone());
    }
    version
}

/// Installed `gamescope` version string (empty string when `gamescope` is
/// detected on `PATH` or the host, even if `--version` output is unrecognized),
/// or `None` when not found.
pub async fn gamescope_version() -> Option<String> {
    let found = find_gamescope().await?;
    Some(gamescope_version_for(&found).await.unwrap_or_default())
}

fn parse_gamescope_output(stdout: &str, stderr: &str) -> Option<String> {
    let combined = match (stdout.trim().is_empty(), stderr.trim().is_empty()) {
        (true, true) => return None,
        (false, true) => stdout.to_owned(),
        (true, false) => stderr.to_owned(),
        (false, false) => format!("{stdout}\n{stderr}"),
    };
    parse_gamescope_version(&combined).map(str::to_owned)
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
/// extension or host binary via `flatpak-spawn --host`.
#[derive(Clone, Debug)]
pub struct GamescopeProbe {
    pub installed: bool,
    pub version: Option<String>,
    pub new_cli: bool,
    pub has_mango: bool,
}

impl GamescopeProbe {
    pub async fn detect() -> Self {
        let bin = find_gamescope().await;
        let (version, new_cli) = match bin.as_ref() {
            Some(found @ GamescopeBin::Local(path)) => {
                let (ver, new_cli) =
                    tokio::join!(gamescope_version_for(found), crate::gamescope_new_cli(path));
                (ver.filter(|v| !v.trim().is_empty()), new_cli)
            }
            Some(found @ GamescopeBin::Host(path)) => {
                let (ver, new_cli) =
                    tokio::join!(gamescope_version_for(found), gamescope_host_new_cli(path));
                (ver.filter(|v| !v.trim().is_empty()), new_cli)
            }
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
    app: &irori_settings_schema::AppSettings,
    game: &GameSettings,
    native: bool,
    steam: bool,
    probe: Option<&GamescopeProbe>,
) -> (String, Option<crate::frame_limit::FrameLimit>) {
    use crate::hud::launch_env::{HudLaunchInput, build_hud_launch_plan};
    use irori_core::InstallPlatform;
    use irori_settings_schema::HudBackend;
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
    let resolved = irori_settings_schema::hud::resolve_effective_hud(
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
        || mango.limit_only && (!steam || game.vsync != irori_settings_schema::HudVsync::Default);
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
    let has_extra_r = extra
        .iter()
        .any(|a| a == "-r" || a == "--nested-refresh" || a.starts_with("--nested-refresh="));
    if let Some(hz) = gs.parsed_refresh_rate()
        && !has_extra_r
    {
        args.extend(["-r".into(), hz.to_string()]);
    }
    if gs.enable_limiter {
        if set(&gs.fps_limiter) {
            let cap = gs.fps_limiter.trim();
            if gs.parsed_refresh_rate().is_none() && !has_extra_r {
                args.extend(["-r".into(), cap.into()]);
            }
            if new_cli
                && !extra
                    .iter()
                    .any(|a| a == "--framerate-limit" || a.starts_with("--framerate-limit="))
            {
                args.extend(["--framerate-limit".into(), cap.into()]);
            }
        }
        if set(&gs.fps_limiter_no_focus) {
            args.extend(["-o".into(), gs.fps_limiter_no_focus.trim().into()]);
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

/// Host session/daemon wrappers allowed outside the bubblewrap sandbox when
/// per-game sandboxing is enabled (matched by executable basename).
const OUTER_SANDBOX_WRAPPERS: &[&str] = &[
    "game-performance",
    "scopebuddy",
    "scb",
    "gamescope",
    "gamemoderun",
];

/// Split a user-configured [`irori_settings_schema::Wrapper`] into its cleaned argv,
/// splitting multi-word `exe` fields (unless `exe` names an existing file path
/// directly) and stripping Steam-style `%command%` placeholder tokens.
pub fn parse_wrapper_argv(w: &irori_settings_schema::Wrapper) -> Vec<String> {
    let exe = w.exe.trim();
    if exe.is_empty() {
        return Vec::new();
    }
    let mut argv = if std::path::Path::new(exe).is_file() {
        vec![exe.to_string()]
    } else {
        split_args(exe)
    };
    argv.extend(split_args(&w.args));
    argv.retain(|tok| !tok.is_empty() && !tok.eq_ignore_ascii_case("%command%"));
    argv
}

/// Whether `exe` (matched by basename) is an allowlisted host session/daemon
/// wrapper that runs outside `bwrap` when per-game sandboxing is enabled.
pub fn is_outer_sandbox_wrapper(exe: &str) -> bool {
    std::path::Path::new(exe.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| OUTER_SANDBOX_WRAPPERS.contains(&name))
}

/// Whether user `wrapper_options` include an outer Gamescope wrapper.
pub(crate) fn has_outer_gamescope_wrapper(gs: &GameSettings) -> bool {
    gs.wrapper_options.iter().any(|w| {
        parse_wrapper_argv(w)
            .first()
            .is_some_and(|exe| irori_core_io::gamescope_sandbox::is_outer_gamescope_wrapper(exe))
    })
}

/// Whether `gs` launches inside Gamescope (built-in or outer user wrapper).
pub(crate) fn uses_gamescope(gs: &GameSettings) -> bool {
    gamescope_enabled(&gs.gamescope) || has_outer_gamescope_wrapper(gs)
}

/// Wrapper chain, outermost first: gamescope, user wrappers, MAKO, MangoHud
/// (without gamescope), gamemoderun, then umu-run. Preserves empty args in
/// `parts.sandbox`; keeps gamescope, gamemoderun, and allowlisted host session
/// wrappers outside `bwrap` while other user wrappers stay inside it.
pub fn setup_wrappers_owned(gs: &GameSettings, parts: WrapperParts) -> Vec<Vec<String>> {
    let mut chain: Vec<Vec<String>> = Vec::new();
    let push_cleaned = |chain: &mut Vec<Vec<String>>, cmd: Vec<String>| {
        let cleaned: Vec<String> = cmd.into_iter().filter(|a| !a.is_empty()).collect();
        if !cleaned.is_empty() {
            chain.push(cleaned);
        }
    };
    let parsed_user_wrappers: Vec<Vec<String>> = gs
        .wrapper_options
        .iter()
        .map(parse_wrapper_argv)
        .filter(|argv| !argv.is_empty())
        .collect();
    let user_has_mangohud = parsed_user_wrappers.iter().any(|argv| {
        argv.first()
            .and_then(|exe| std::path::Path::new(exe).file_name())
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "mangohud")
    });
    let has_gamescope = !parts.gamescope.is_empty();
    if has_gamescope {
        push_cleaned(&mut chain, parts.gamescope);
    }
    let sandboxed = parts.sandbox.first().is_some_and(|exe| !exe.is_empty());
    let mut gamemode = parts.gamemode;
    if sandboxed {
        let mut inner_wrappers: Vec<Vec<String>> = Vec::new();
        for argv in parsed_user_wrappers {
            if argv
                .first()
                .is_some_and(|exe| is_outer_sandbox_wrapper(exe))
            {
                push_cleaned(&mut chain, argv);
            } else {
                inner_wrappers.push(argv);
            }
        }
        if let Some(gm) = gamemode.take() {
            push_cleaned(&mut chain, vec![gm]);
        }
        chain.push(parts.sandbox);
        for argv in inner_wrappers {
            push_cleaned(&mut chain, argv);
        }
    } else {
        for argv in parsed_user_wrappers {
            push_cleaned(&mut chain, argv);
        }
    }
    if !parts.frame_generation.is_empty() {
        push_cleaned(&mut chain, parts.frame_generation);
    }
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

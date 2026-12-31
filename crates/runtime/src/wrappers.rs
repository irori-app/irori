//! The wrapper chain placed in front of a game: gamescope, the user's
//! wrappers, MangoHud, GameMode, the sandbox and (for native games on the
//! Steam runtime) umu-run.

use irori_core::cmd_spec::split_args;
pub use irori_core_io::gamescope_caps::GamescopeHelpCaps;
use irori_settings_schema::{GameSettings, GamescopeSettings};

/// Where `gamescope` was found: directly on this process's `PATH` (native
/// install or Flatpak VulkanLayer extension) or on the host via
/// `flatpak-spawn --host`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GamescopeBin {
    Local(std::path::PathBuf),
    Host(std::path::PathBuf),
}

/// Locate `gamescope` on `PATH` or, inside a Flatpak with host-spawn access,
/// on the host system.
pub(crate) async fn find_gamescope() -> Option<GamescopeBin> {
    find_gamescope_for("").await
}

/// Locate a custom Gamescope executable (`custom_path`), or fall back to
/// `IRORI_GAMESCOPE_BIN`, `PATH`, or host-spawn lookup when `custom_path` is empty.
/// Returns `None` when a non-empty `custom_path` is invalid or missing.
pub(crate) async fn find_gamescope_for(custom_path: &str) -> Option<GamescopeBin> {
    match irori_core_io::gamescope_caps::resolve_custom_gamescope_bin(custom_path) {
        Ok(Some(bin)) => {
            crate::perf_probes::record_gamescope_bin(true);
            return Some(GamescopeBin::Local(bin));
        }
        Err(bad) => {
            if irori_core_io::host::is_flatpak()
                && irori_core_io::gamescope_caps::is_safe_gamescope_bin_str(&bad)
            {
                let host_bin = irori_core::paths::expand_home(&bad);
                if let Some(bin) =
                    irori_core_io::host::find_program(&host_bin.to_string_lossy()).await
                {
                    crate::perf_probes::record_gamescope_bin(true);
                    return Some(GamescopeBin::Host(bin));
                }
            }
            return None;
        }
        Ok(None) => {}
    }
    if let Ok(env_bin) = std::env::var("IRORI_GAMESCOPE_BIN")
        && let Ok(Some(bin)) = irori_core_io::gamescope_caps::resolve_custom_gamescope_bin(&env_bin)
    {
        crate::perf_probes::record_gamescope_bin(true);
        return Some(GamescopeBin::Local(bin));
    }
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

/// Probe and cache `gamescope --help` capabilities (`new_cli`, `supports_sgsr`,
/// `supports_hide_cursor_delay`, `is_anatase`) for a resolved [`GamescopeBin`].
pub(crate) async fn gamescope_help_caps(found: &GamescopeBin) -> GamescopeHelpCaps {
    static CACHE: once_cell::sync::Lazy<
        parking_lot::Mutex<std::collections::HashMap<GamescopeVersionKey, GamescopeHelpCaps>>,
    > = once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(std::collections::HashMap::new()));
    let key = gamescope_version_key(found);
    if let Some(k) = &key
        && let Some(&v) = CACHE.lock().get(k)
    {
        return v;
    }
    let spec = match found {
        GamescopeBin::Local(bin) => irori_core::cmd_spec::CommandSpec::new(bin).arg("--help"),
        GamescopeBin::Host(bin) => {
            irori_core_io::host::command(irori_core::cmd_spec::CommandSpec::new(bin).arg("--help"))
        }
    };
    let caps = crate::discovery::run_with_timeout(&spec, std::time::Duration::from_secs(10))
        .await
        .map_or_else(
            || GamescopeHelpCaps {
                new_cli: false,
                ..Default::default()
            },
            |r| irori_core_io::gamescope_caps::parse_gamescope_help(&r.stdout, &r.stderr),
        );
    if let Some(k) = key {
        CACHE.lock().insert(k, caps);
    }
    caps
}

/// Locate `custom_path` (or system `gamescope`) and return its cached `--help` capabilities.
pub async fn detect_gamescope_caps(custom_path: &str) -> GamescopeHelpCaps {
    match find_gamescope_for(custom_path).await {
        Some(found) => gamescope_help_caps(&found).await,
        None => GamescopeHelpCaps::default(),
    }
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
        .and_then(|out| {
            irori_core_io::gamescope_caps::parse_gamescope_version_output(&out.stdout, &out.stderr)
        });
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

/// The binary inside Irori's environment, including the matching Flatpak
/// extension or host binary via `flatpak-spawn --host`.
#[derive(Clone, Debug, Default)]
pub struct GamescopeProbe {
    pub installed: bool,
    pub version: Option<String>,
    pub binary_path: Option<std::path::PathBuf>,
    pub custom_path_missing: bool,
    pub new_cli: bool,
    pub supports_sgsr: bool,
    pub is_anatase: bool,
    pub has_mango: bool,
}

impl GamescopeProbe {
    pub async fn detect() -> Self {
        Self::detect_for("").await
    }

    pub async fn detect_for(custom_path: &str) -> Self {
        let trimmed = custom_path.trim();
        let bin = find_gamescope_for(trimmed).await;
        let custom_path_missing = !trimmed.is_empty() && bin.is_none();
        let binary_path = bin.as_ref().map(|b| match b {
            GamescopeBin::Local(p) | GamescopeBin::Host(p) => p.clone(),
        });
        let (version, caps) = match bin.as_ref() {
            Some(found) => {
                let (ver, caps) =
                    tokio::join!(gamescope_version_for(found), gamescope_help_caps(found));
                (ver.filter(|v| !v.trim().is_empty()), caps)
            }
            None => (None, GamescopeHelpCaps::default()),
        };
        Self {
            installed: bin.is_some(),
            version,
            binary_path,
            custom_path_missing,
            new_cli: caps.new_cli,
            supports_sgsr: caps.supports_sgsr,
            is_anatase: caps.is_anatase,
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
    let caps = GamescopeHelpCaps {
        new_cli: steam || probe.is_none_or(|p| p.new_cli),
        supports_sgsr: probe.is_some_and(|p| p.supports_sgsr),
        is_anatase: probe.is_some_and(|p| p.is_anatase),
        supports_hide_cursor_delay: false,
    };
    let show = hud.use_mangoapp
        || mango.limit_only && (!steam || game.vsync != irori_settings_schema::HudVsync::Default);
    let args = gamescope_args_with_caps(&game.gamescope, show, caps);
    let bin = app.gamescope_path.trim();
    let bin = if bin.is_empty() { "gamescope" } else { bin };
    (
        format!("{} {}", shell_join(&[bin.to_string()]), shell_join(&args)),
        limit,
    )
}

/// Whether games run inside gamescope.
pub fn gamescope_enabled(gs: &GamescopeSettings) -> bool {
    gs.is_enabled()
}

/// gamescope arguments after the binary, ending with `--`.
pub fn gamescope_args(gs: &GamescopeSettings, show_mangohud: bool, new_cli: bool) -> Vec<String> {
    gamescope_args_with_caps(
        gs,
        show_mangohud,
        GamescopeHelpCaps {
            new_cli,
            ..Default::default()
        },
    )
}

/// gamescope arguments after the binary, ending with `--`, honoring probed
/// [`GamescopeHelpCaps`] (`-F sgsr` fallback on mainline) and decoupled refresh
/// rate (`-r <hz>`) vs game frame cap (`--framerate-limit <fps>`).
pub fn gamescope_args_with_caps(
    gs: &GamescopeSettings,
    show_mangohud: bool,
    caps: GamescopeHelpCaps,
) -> Vec<String> {
    irori_core_io::gamescope_caps::build_gamescope_args(
        &irori_core_io::gamescope_caps::GamescopeArgsInput {
            sets_window: gs.sets_window(),
            enable_upscaling: gs.enable_upscaling,
            upscale_method: &gs.upscale_method,
            window_type: &gs.window_type,
            game_width: &gs.game_width,
            game_height: &gs.game_height,
            upscale_width: &gs.upscale_width,
            upscale_height: &gs.upscale_height,
            enable_limiter: gs.enable_limiter,
            fps_limiter: &gs.fps_limiter,
            fps_limiter_no_focus: &gs.fps_limiter_no_focus,
            refresh_rate: gs.parsed_refresh_rate(),
            enable_frame_gen: gs.enable_frame_gen,
            enable_force_grab_cursor: gs.enable_force_grab_cursor,
            sharpness: &gs.sharpness,
            prefer_output: &gs.prefer_output,
            enable_adaptive_sync: gs.enable_adaptive_sync,
            enable_hdr: gs.enable_hdr,
            expose_wayland: gs.expose_wayland,
            steam_integration: gs.steam_integration,
            additional_options: &gs.additional_options,
        },
        show_mangohud,
        caps,
    )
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
/// wrapper that must run outside `bwrap` when per-game sandboxing is enabled.
pub fn is_outer_sandbox_wrapper(exe: &str) -> bool {
    std::path::Path::new(exe.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| OUTER_SANDBOX_WRAPPERS.contains(&name))
}

/// The wrapper chain, outermost first, in Heroic's order: gamescope, user
/// wrappers, MAKO's launcher (Irori's own), MangoHud (only without
/// gamescope, which uses `--mangoapp` instead), gamemoderun, then umu-run.
/// Empty arguments are dropped from non-sandbox wrappers, but preserved in
/// `parts.sandbox` where positional pairs like `--setenv LANGUAGE ""` need them.
///
/// A sandboxed game keeps gamescope, gamemoderun, and allowlisted host
/// session/daemon wrappers (`game-performance`, `scopebuddy`, `scb`,
/// `gamescope`, `gamemoderun`) outside `bwrap`, while other user wrappers
/// (such as `mangohud`, `obs-gamecapture`, `env`, `strace`) stay inside it.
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

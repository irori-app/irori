//! Pure launch-target resolution and Steam-style `--launch-options` composition
//! for the optional external Aurelia backend.
//!
//! Aurelia parses per-game `--launch-options` Steam-style:
//! leading `KEY=VALUE` assignments before `%command%` become environment
//! variables (with `WINEDLLOVERRIDES` merged per DLL), words between env
//! assignments and `%command%` wrap the game executable outermost-first, and
//! words after `%command%` are passed as game arguments.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use irori_core::{
    GameInfo, InstallPlatform, Paths, WineKind,
    cmd_spec::{CommandSpec, is_secret_var, split_args},
};
use irori_runtime::env::{EnvMap, HostEnv};
use irori_runtime::hud::launch_env::steam_launch_snippet;
use irori_runtime::wrappers::{WrapperParts, gamescope_args, gamescope_enabled, setup_wrappers};
use irori_settings_schema::{
    AppSettings, AureliaSteamMode, FrameGenLayer, GameHudMode, GameSettings, HudBackend,
    LaunchRequest, ResolvedHud, WineInstallation,
};

use super::types::AureliaLaunchTarget;

/// Resolved `aurelia play` target flags and whether the selected build runs on
/// Windows (via Proton on Linux or natively on Windows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLaunchTarget {
    /// Flags appended to `aurelia play <app_id>` (e.g. `--platform windows --steam-mode host`).
    pub flags: Vec<String>,
    /// Whether `--proton <path>` is valid for this target. False for native Linux
    /// and macOS targets because Aurelia treats `--proton` as forcing Windows.
    pub is_windows: bool,
}

/// Resolve Irori's configured [`WineInstallation`] to the on-disk runner root
/// directory (or binary path) that `aurelia play --proton` expects.
///
/// Aurelia's `--proton` flag is Linux-only and rejects non-Linux hosts. Passing
/// only the display name (e.g. `GE-Proton11-17`, `GE-Proton-latest (11-17)`, or
/// `Custom Proton - /path/proton`) fails whenever the runtime lives outside
/// Aurelia's search paths (such as Irori's own `tools/proton/`, Heroic,
/// Bottles, custom folders, or `irori-*` VDF registrations in Steam's
/// `compatibilitytools.d`). Passing the absolute on-disk root directory
/// short-circuits Aurelia's search-path lookup, classifies the build accurately
/// as Proton (`<dir>/proton`) or Wine (`<dir>/bin/wine[64]`), and feeds
/// `build_runner_command`, `proton_bundled_bare_wine`, and `PROTONPATH`.
///
/// Returns `None` when not on Linux, for macOS-only runtimes, when no binary is
/// configured, or when the configured path does not exist on disk (letting
/// Aurelia fall back to its own default runner).
pub fn resolve_aurelia_runner(
    wine: &WineInstallation,
    is_linux: bool,
    on_host_from_flatpak: bool,
) -> Option<PathBuf> {
    if !is_linux {
        return None;
    }
    match wine.kind {
        WineKind::Proton | WineKind::Wine => {}
        WineKind::Crossover | WineKind::Toolkit => return None,
    }

    let raw = wine.bin.trim();
    if raw.is_empty() {
        return None;
    }
    let unquoted = irori_runtime::discovery::unquote(raw);
    let trimmed = unquoted.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = irori_core::paths::expand_home(trimmed);
    let path = if expanded.is_absolute() {
        expanded
    } else {
        std::path::absolute(&expanded).ok()?
    };

    if on_host_from_flatpak && path.starts_with("/app") {
        // `/app` only exists inside the Flatpak sandbox and is unreachable from
        // an Aurelia binary running on the host via `flatpak-spawn --host`.
        return None;
    }
    if !path.exists() {
        return None;
    }

    match wine.kind {
        WineKind::Proton => resolve_proton_root(&path),
        WineKind::Wine => resolve_wine_root(&path),
        WineKind::Crossover | WineKind::Toolkit => None,
    }
}

fn is_proton_dir(dir: &Path) -> bool {
    dir.join("proton").is_file()
        || dir.join("files/bin/wine").is_file()
        || dir.join("files/bin/wine64").is_file()
}

fn resolve_proton_root(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        return is_proton_dir(path).then(|| path.to_path_buf());
    }
    if !path.is_file() {
        return None;
    }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if path.file_name().and_then(|n| n.to_str()) == Some("proton")
        || parent.is_some_and(is_proton_dir)
    {
        return parent.map(Path::to_path_buf);
    }
    Some(path.to_path_buf())
}

fn is_wine_dir(dir: &Path) -> bool {
    dir.join("bin/wine").is_file() || dir.join("bin/wine64").is_file()
}

fn resolve_wine_root(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        return is_wine_dir(path).then(|| path.to_path_buf());
    }
    if !path.is_file() {
        return None;
    }
    let file_name = path.file_name().and_then(|n| n.to_str());
    if matches!(file_name, Some("wine" | "wine64"))
        && let Some(bin_dir) = path.parent()
        && bin_dir.file_name().and_then(|n| n.to_str()) == Some("bin")
        && let Some(root) = bin_dir.parent().filter(|p| !p.as_os_str().is_empty())
    {
        return Some(root.to_path_buf());
    }
    Some(path.to_path_buf())
}

/// Host tool probes cached across launches so `try_aurelia_launch` avoids
/// repeated PATH scans and subprocesses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AureliaLaunchHost {
    pub has_mangohud_bin: bool,
    pub mako_bin: Option<String>,
    pub gamescope_new_cli: bool,
    pub hud_backend: HudBackend,
}

impl AureliaLaunchHost {
    pub async fn detect(settings: &GameSettings) -> Self {
        let gamescope_new_cli =
            if cfg!(target_os = "linux") && gamescope_enabled(&settings.gamescope) {
                cached_gamescope_new_cli().await
            } else {
                true
            };
        Self {
            has_mangohud_bin: cached_has_mangohud_bin(),
            mako_bin: cached_mako_bin().map(str::to_string),
            gamescope_new_cli,
            hud_backend: HudBackend::current(),
        }
    }
}

fn cached_has_mangohud_bin() -> bool {
    static HAS_MANGOHUD: OnceLock<bool> = OnceLock::new();
    *HAS_MANGOHUD.get_or_init(|| cfg!(target_os = "linux") && which::which("mangohud").is_ok())
}

fn cached_mako_bin() -> Option<&'static str> {
    static MAKO_BIN: OnceLock<Option<String>> = OnceLock::new();
    MAKO_BIN
        .get_or_init(|| {
            if !cfg!(target_os = "linux") {
                return None;
            }
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            irori_runtime::graphics::find_mako(&HostEnv::current(), &home)
                .map(|p| p.to_string_lossy().into_owned())
        })
        .as_deref()
}

async fn cached_gamescope_new_cli() -> bool {
    static GAMESCOPE_NEW: OnceLock<bool> = OnceLock::new();
    if let Some(&cached) = GAMESCOPE_NEW.get() {
        return cached;
    }
    let new_cli = match irori_runtime::wrappers::find_gamescope().await {
        Some(irori_runtime::wrappers::GamescopeBin::Local(bin)) => {
            let spec = CommandSpec::new(bin).arg("--help");
            irori_core_io::process::run_with_timeout(
                &spec,
                irori_core_io::process::RunOptions::default(),
                Duration::from_secs(5),
            )
            .await
            .ok()
            .is_some_and(|(out, timed_out)| {
                !timed_out
                    && (out.stderr.contains("-F, --filter") || out.stdout.contains("-F, --filter"))
            })
        }
        Some(irori_runtime::wrappers::GamescopeBin::Host(bin)) => {
            irori_runtime::wrappers::gamescope_host_new_cli(&bin).await
        }
        None => true,
    };
    *GAMESCOPE_NEW.get_or_init(|| new_cli)
}

/// Normalize `launch-targets` output across Aurelia versions.
///
/// Aurelia 0.5.7 emitted a single native `linux` row without a separate
/// `linux-host` (`--steam`) row; newer Aurelia emits both. Synthesizing the
/// missing `*-host` row lets `AureliaSteamMode::Host` work consistently on both.
fn normalize_targets(targets: &[AureliaLaunchTarget]) -> Vec<AureliaLaunchTarget> {
    let host_missing = targets
        .iter()
        .any(|t| t.missing.as_deref() == Some("host-steam"));
    let has_linux_host = targets.iter().any(|t| {
        t.id == "linux-host" || (t.platform == "linux" && t.steam_mode.as_deref() == Some("host"))
    });
    let has_macos_host = targets.iter().any(|t| {
        t.id == "macos-host" || (t.platform == "macos" && t.steam_mode.as_deref() == Some("host"))
    });

    let mut out = Vec::with_capacity(targets.len() + 2);
    for target in targets {
        let mut t = target.clone();
        if t.steam_mode.is_none() {
            let inferred = if t.flags.iter().any(|f| f == "--steam") {
                "host"
            } else {
                "none"
            };
            t.steam_mode = Some(inferred.to_string());
        }
        let is_plain_linux = t.platform == "linux" && t.steam_mode.as_deref() == Some("none");
        let is_plain_macos = t.platform == "macos" && t.steam_mode.as_deref() == Some("none");
        out.push(t.clone());

        if is_plain_linux && !has_linux_host {
            let mut flags: Vec<String> = t
                .flags
                .iter()
                .filter(|f| f.as_str() != "--steam")
                .cloned()
                .collect();
            flags.push("--steam".into());
            let missing = t
                .missing
                .clone()
                .or_else(|| host_missing.then(|| "host-steam".into()));
            out.push(AureliaLaunchTarget {
                id: "linux-host".into(),
                platform: "linux".into(),
                steam_mode: Some("host".into()),
                flags,
                available: t.available && !host_missing,
                missing,
                default: false,
            });
        } else if is_plain_macos && !has_macos_host {
            let mut flags: Vec<String> = t
                .flags
                .iter()
                .filter(|f| f.as_str() != "--steam")
                .cloned()
                .collect();
            flags.push("--steam".into());
            let missing = t
                .missing
                .clone()
                .or_else(|| host_missing.then(|| "host-steam".into()));
            out.push(AureliaLaunchTarget {
                id: "macos-host".into(),
                platform: "macos".into(),
                steam_mode: Some("host".into()),
                flags,
                available: t.available && !host_missing,
                missing,
                default: false,
            });
        }
    }
    out
}

/// Resolve the `aurelia play` target flags from the user's `AureliaSteamMode`,
/// the list returned by `aurelia --json launch-targets <app_id>`, and the
/// game's installed platform (used as fallback if `launch-targets` is empty).
pub fn resolve_launch_target(
    mode: AureliaSteamMode,
    raw_targets: &[AureliaLaunchTarget],
    installed_platform: Option<InstallPlatform>,
) -> ResolvedLaunchTarget {
    let targets = normalize_targets(raw_targets);
    let fallback_is_windows = match installed_platform {
        Some(InstallPlatform::Linux | InstallPlatform::Mac) => false,
        Some(InstallPlatform::Windows) => true,
        _ => cfg!(windows),
    };

    if targets.is_empty() {
        return fallback_target(mode, fallback_is_windows);
    }

    let default_target = targets
        .iter()
        .find(|t| t.default && t.available)
        .or_else(|| targets.iter().find(|t| t.default))
        .or_else(|| targets.iter().find(|t| t.available))
        .unwrap_or(&targets[0]);

    let chosen: Option<&AureliaLaunchTarget> = match mode {
        AureliaSteamMode::Auto => Some(default_target),
        AureliaSteamMode::Host => pick_for_mode(&targets, &default_target.platform, "host"),
        AureliaSteamMode::None => pick_for_mode(&targets, &default_target.platform, "none"),
        AureliaSteamMode::Wine => pick_for_mode(&targets, "windows", "wine"),
    };

    if let Some(target) = chosen {
        return ResolvedLaunchTarget {
            flags: target.flags.clone(),
            is_windows: target.platform.eq_ignore_ascii_case("windows"),
        };
    }

    fallback_target(
        mode,
        default_target.platform.eq_ignore_ascii_case("windows"),
    )
}

/// Whether `resolved` (or the requested `mode`) requires connecting to the host
/// Steam client, which is unreachable when Aurelia runs inside a Linux Flatpak
/// sandbox without `org.freedesktop.Flatpak` host-spawn access.
pub(crate) fn host_steam_blocked_in_sandbox(
    mode: AureliaSteamMode,
    resolved: &ResolvedLaunchTarget,
    is_flatpak: bool,
    on_host: bool,
) -> bool {
    if !is_flatpak || on_host {
        return false;
    }
    if mode == AureliaSteamMode::Host {
        return true;
    }
    let flags = &resolved.flags;
    flags.iter().any(|f| {
        matches!(f.as_str(), "-s" | "--steam")
            || f.strip_prefix("--steam-mode=")
                .or_else(|| f.strip_prefix("-m="))
                .is_some_and(|v| v.eq_ignore_ascii_case("host"))
    }) || flags.windows(2).any(|pair| {
        matches!(pair[0].as_str(), "--steam-mode" | "-m") && pair[1].eq_ignore_ascii_case("host")
    })
}

/// Format a concise launch log line describing the resolved Aurelia target,
/// runner, and Flatpak sandbox state.
pub(crate) fn format_launch_summary(
    resolved: &ResolvedLaunchTarget,
    proton: Option<&Path>,
    sandboxed_flatpak: bool,
) -> String {
    let target = if resolved.flags.is_empty() {
        "default".to_string()
    } else {
        resolved.flags.join(" ")
    };
    let mut details: Vec<String> = Vec::new();
    if let Some(runner) = proton {
        details.push(format!("runner: {}", runner.display()));
    }
    if sandboxed_flatpak {
        details.push("sandboxed Flatpak".into());
    }
    if details.is_empty() {
        format!("Aurelia launch target: {target}\n")
    } else {
        format!("Aurelia launch target: {target} ({})\n", details.join(", "))
    }
}

fn pick_for_mode<'a>(
    targets: &'a [AureliaLaunchTarget],
    preferred_platform: &str,
    steam_mode: &str,
) -> Option<&'a AureliaLaunchTarget> {
    let matches_mode = |t: &&AureliaLaunchTarget| t.steam_mode.as_deref() == Some(steam_mode);
    // 1. Available target on the game's preferred platform.
    targets
        .iter()
        .find(|t| t.available && t.platform == preferred_platform && matches_mode(t))
        // 2. Any available target matching the requested Steam mode.
        .or_else(|| targets.iter().find(|t| t.available && matches_mode(t)))
        // 3. Even if marked unavailable, prefer the matching platform target so
        // Aurelia surfaces an actionable error instead of silently dropping the mode.
        .or_else(|| {
            targets
                .iter()
                .find(|t| t.platform == preferred_platform && matches_mode(t))
        })
        .or_else(|| targets.iter().find(|t| matches_mode(t)))
}

fn fallback_target(mode: AureliaSteamMode, is_windows: bool) -> ResolvedLaunchTarget {
    match mode {
        AureliaSteamMode::Auto => ResolvedLaunchTarget {
            flags: Vec::new(),
            is_windows,
        },
        AureliaSteamMode::Host => {
            let flags = if is_windows {
                vec!["--steam-mode".into(), "host".into()]
            } else {
                vec!["--steam".into()]
            };
            ResolvedLaunchTarget { flags, is_windows }
        }
        AureliaSteamMode::None => {
            let flags = if is_windows {
                vec!["--steam-mode".into(), "none".into()]
            } else {
                Vec::new()
            };
            ResolvedLaunchTarget { flags, is_windows }
        }
        AureliaSteamMode::Wine => ResolvedLaunchTarget {
            flags: vec![
                "--platform".into(),
                "windows".into(),
                "--steam-mode".into(),
                "wine".into(),
            ],
            is_windows: true,
        },
    }
}

/// Composed `--launch-options` line plus redacted log variant and skipped invalid
/// environment variable names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltAureliaLaunchOptions {
    /// Raw Steam-style launch options line passed to `aurelia config game --launch-options`,
    /// or `None` when nothing needs to be set (so `--no-launch-options` clears stale values).
    pub line: Option<String>,
    /// Log-safe variant with secret-looking environment variable values redacted.
    pub redacted_line: Option<String>,
    /// User environment variable keys dropped because they are not valid shell identifiers.
    pub skipped_env: Vec<String>,
}

/// Match Aurelia's `env_assignment` validation: `[A-Za-z_][A-Za-z0-9_]*`.
pub fn is_valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Single-quote a token when needed in a format Aurelia's `split_command_line`
/// parses losslessly without variable or command expansion.
pub fn shell_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn format_env_assignment(key: &str, value: &str) -> String {
    if value.is_empty() {
        format!("{key}=''")
    } else if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c))
    {
        format!("{key}={value}")
    } else {
        format!("{key}={}", shell_quote(value))
    }
}

/// Build the Steam-style `--launch-options` string from Irori's merged
/// `AppSettings`, `GameSettings`, and `LaunchRequest`.
pub fn build_aurelia_launch_options(
    app: &AppSettings,
    game: &GameInfo,
    request: &LaunchRequest,
    is_windows: bool,
    host: &AureliaLaunchHost,
) -> BuiltAureliaLaunchOptions {
    let settings = &request.settings;
    let paths = Paths::get();
    let mut env_order: Vec<String> = Vec::new();
    let mut env_map: BTreeMap<String, String> = BTreeMap::new();
    let mut push_env = |key: String, value: String| {
        if !env_map.contains_key(&key) {
            env_order.push(key.clone());
        }
        env_map.insert(key, value);
    };

    // 1. In-game controller remap (`SDL_GAMECONTROLLERCONFIG_FILE`).
    let ctrl_override = {
        let v = settings.controller_profile.trim();
        (!v.is_empty()).then_some(v)
    };
    if let Some(profile_id) = app
        .controller
        .resolved_profile_id_for_override(ctrl_override)
        .filter(|pid| {
            app.controller
                .sdl_gamecontrollerconfig_for_profile(pid, None)
                .is_some()
        })
    {
        let path = paths.controller_profile_file(profile_id);
        push_env(
            "SDL_GAMECONTROLLERCONFIG_FILE".into(),
            path.to_string_lossy().into_owned(),
        );
    }

    // 2. Linux graphics layers and NVIDIA Prime.
    let mut mako_wrapper: Vec<String> = Vec::new();
    if cfg!(target_os = "linux") {
        if settings.nvidia_prime {
            push_env("DRI_PRIME".into(), "1".into());
            push_env("__NV_PRIME_RENDER_OFFLOAD".into(), "1".into());
            push_env("__GLX_VENDOR_LIBRARY_NAME".into(), "nvidia".into());
            push_env("__VK_LAYER_NV_optimus".into(), "NVIDIA_only".into());
        }
        if settings.smooth_motion {
            push_env("NVPRESENT_ENABLE_SMOOTH_MOTION".into(), "1".into());
        }
        if settings.afmf.enabled {
            let mut afmf_vars = EnvMap::new();
            irori_runtime::afmf_env::apply_afmf_env(&settings.afmf, &mut afmf_vars);
            for (k, v) in afmf_vars {
                push_env(k, v);
            }
        }
        if let Some(layer) = settings.lsfg.active_layer() {
            match layer {
                FrameGenLayer::Mako => {
                    let mut mako_vars = EnvMap::new();
                    irori_runtime::mako_env::apply_mako_env(&settings.lsfg, &mut mako_vars);
                    for (k, v) in mako_vars {
                        push_env(k, v);
                    }
                    mako_wrapper.push(
                        host.mako_bin
                            .clone()
                            .unwrap_or_else(|| "mako-launch".into()),
                    );
                }
                FrameGenLayer::LsfgVk => {
                    let mut lsfg_vars = irori_runtime::env::EnvMap::new();
                    irori_runtime::mako_env::apply_lsfg_vk_env(&settings.lsfg, &mut lsfg_vars);
                    for (k, v) in lsfg_vars {
                        push_env(k, v);
                    }
                }
            }
        }
        if settings.vkbasalt.is_active() {
            let scope_name = format!("steam_{}", game.app_name);
            let conf_path = paths.vkbasalt_config_file(&scope_name);
            push_env("ENABLE_VKBASALT".into(), "1".into());
            push_env(
                "VKBASALT_CONFIG_FILE".into(),
                conf_path.to_string_lossy().into_owned(),
            );
        }
    }

    // 3. Performance HUD (MangoHud on Linux / Metal HUD on macOS).
    let resolved_hud = irori_settings_schema::hud::resolve_effective_hud(
        &app.hud,
        &settings.game_hud,
        settings.show_mangohud,
        settings.show_fps,
        host.hud_backend,
    );
    let mut mangohud_wrapper: Vec<String> = Vec::new();
    let hud_active_for_gamescope = matches!(
        resolved_hud,
        ResolvedHud::MangoHudProfile(_) | ResolvedHud::MangoHudUserConfig
    );
    if !matches!(resolved_hud, ResolvedHud::Off) {
        let conf_name = if settings.game_hud.mode == GameHudMode::Custom {
            format!("steam_{}", game.app_name)
        } else {
            "global".to_string()
        };
        let conf = paths.mangohud_config_file(&conf_name);
        let presets = paths.mangohud_presets_file(&conf_name);
        let gamescope_on = cfg!(target_os = "linux") && gamescope_enabled(&settings.gamescope);
        let use_wrapper_bin = host.has_mangohud_bin && mako_wrapper.is_empty() && !gamescope_on;
        if gamescope_on && hud_active_for_gamescope {
            push_env("MANGOHUD".into(), "0".into());
        }
        if let Some(snippet) = steam_launch_snippet(
            host.hud_backend,
            &resolved_hud,
            &conf,
            &presets,
            use_wrapper_bin,
        ) {
            let before = snippet
                .split_once("%command%")
                .map_or(snippet.as_str(), |(b, _)| b);
            for tok in split_args(before) {
                if let Some((k, v)) = tok.split_once('=')
                    && is_valid_env_name(k)
                {
                    if gamescope_on && hud_active_for_gamescope && k == "MANGOHUD" {
                        continue;
                    }
                    push_env(k.to_string(), v.to_string());
                } else {
                    mangohud_wrapper.push(tok);
                }
            }
        }
    }

    // 4. Wine DLL overrides for Windows builds (Aurelia merges per DLL).
    if is_windows && !settings.dll_overrides.is_empty() {
        let pairs: Vec<String> = settings
            .dll_overrides
            .iter()
            .filter_map(|o| o.wine_pair().map(|(dll, mode)| format!("{dll}={mode}")))
            .collect();
        if !pairs.is_empty() {
            push_env("WINEDLLOVERRIDES".into(), pairs.join(";"));
        }
    }

    // 5. User-defined environment variables (applied last so user overrides win).
    let mut skipped_env = Vec::new();
    for entry in &settings.environment_options {
        let key = entry.key.trim();
        if key.is_empty() {
            continue;
        }
        if !is_valid_env_name(key) {
            skipped_env.push(key.to_string());
            continue;
        }
        push_env(key.to_string(), entry.value.clone());
    }

    // 6. Wrapper chain (outermost first: gamescope, user wrappers, MAKO, MangoHud, GameMode).
    let mut parts = WrapperParts {
        frame_generation: mako_wrapper,
        mangohud: mangohud_wrapper,
        ..Default::default()
    };
    if cfg!(target_os = "linux") {
        if gamescope_enabled(&settings.gamescope) {
            let mut gs = vec!["gamescope".to_string()];
            gs.extend(gamescope_args(
                &settings.gamescope,
                hud_active_for_gamescope,
                host.gamescope_new_cli,
            ));
            parts.gamescope = gs;
        }
        if settings.use_game_mode {
            parts.gamemode = Some("gamemoderun".into());
        }
    }
    let wrapper_chain = setup_wrappers(settings, &parts);

    // 7. Trailing game arguments (`launcher_args` + one-off `extra_args`).
    let mut game_args: Vec<String> = split_args(&settings.launcher_args);
    for arg in &request.extra_args {
        let trimmed = arg.trim();
        if !trimmed.is_empty() {
            game_args.push(trimmed.to_string());
        }
    }

    if env_order.is_empty() && wrapper_chain.is_empty() && game_args.is_empty() {
        return BuiltAureliaLaunchOptions {
            line: None,
            redacted_line: None,
            skipped_env,
        };
    }

    let mut raw_tokens: Vec<String> = Vec::new();
    let mut redacted_tokens: Vec<String> = Vec::new();
    for key in &env_order {
        if let Some(value) = env_map.get(key) {
            raw_tokens.push(format_env_assignment(key, value));
            if is_secret_var(key) {
                redacted_tokens.push(format!("{key}=<redacted>"));
            } else {
                redacted_tokens.push(format_env_assignment(key, value));
            }
        }
    }
    for wrapper in &wrapper_chain {
        for tok in wrapper {
            let quoted = shell_quote(tok);
            raw_tokens.push(quoted.clone());
            redacted_tokens.push(quoted);
        }
    }
    raw_tokens.push("%command%".into());
    redacted_tokens.push("%command%".into());
    for arg in &game_args {
        let quoted = shell_quote(arg);
        raw_tokens.push(quoted.clone());
        redacted_tokens.push(quoted);
    }

    BuiltAureliaLaunchOptions {
        line: Some(raw_tokens.join(" ")),
        redacted_line: Some(redacted_tokens.join(" ")),
        skipped_env,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;
    use irori_settings_schema::Wrapper;

    #[test]
    fn build_aurelia_launch_options_splits_multiword_wrappers_and_strips_command() {
        let app = AppSettings::default();
        let game = GameInfo {
            runner: Some(Runner::Steam),
            app_name: "1091500".into(),
            title: "Cyberpunk 2077".into(),
            ..GameInfo::default()
        };
        let host = AureliaLaunchHost {
            has_mangohud_bin: false,
            mako_bin: None,
            gamescope_new_cli: true,
            hud_backend: HudBackend::Unsupported,
        };
        let req = LaunchRequest {
            settings: GameSettings {
                wrapper_options: vec![
                    Wrapper {
                        exe: "scb --".into(),
                        args: String::new(),
                    },
                    Wrapper {
                        exe: "game-performance %command%".into(),
                        args: String::new(),
                    },
                ],
                ..GameSettings::default()
            },
            environment: Default::default(),
            option: None,
            extra_args: Vec::new(),
            offline: false,
            skip_version_check: false,
            log_file: PathBuf::new(),
        };
        let built = build_aurelia_launch_options(&app, &game, &req, true, &host);
        assert_eq!(
            built.line.as_deref(),
            Some("scb -- game-performance %command%")
        );
    }
}

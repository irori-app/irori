//! Canonical Steam Launch Options composer combining every active Irori
//! feature (Controller remap, Gamescope with automatic `--mangoapp`, unified
//! Frame Rate & VSync, GameMode, MangoHud / Metal HUD, Frame Interpolation via
//! MAKO / lsfg-vk / AFMF / Smooth Motion, Linux vkBasalt, GPU selection,
//! Proton Display & Upscalers, ReShade / OptiScaler / Mod DLL overrides, and
//! trailing args) into one canonical command with surgical `localconfig.vdf`
//! merging.

mod backend;
mod merge;
#[cfg(test)]
use merge::merge_into_steam_line;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use irori_core::{GameId, Paths};
use irori_runtime::env::{EnvMap, HostEnv};
use irori_runtime::frame_limit::{LimitContext, Limiter};
use irori_runtime::graphics::HostGraphics;
use irori_settings_schema::{
    AppSettings, FrameGenLayer, GameSettings, HudBackend, HudVsync, MangoHudProfile, ResolvedHud,
    hud,
};

use crate::vkbasalt::vkbasalt_scope_name;

pub use backend::{cached_has_gamemode_bin, cached_mako_bin};
use backend::{push_steam_vkbasalt, steam_mangohud_will_load};
pub use merge::{SteamProposal, propose_steam_line};
use merge::{WrapperChainInput, append_canonical_wrappers};

/// Whether Steam Launch Options are being composed globally or for one game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamLaunchScope {
    Global,
    PerGame(GameId),
}

/// Active feature badge included in a [`SteamLaunchComposition`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamLaunchFeature {
    Controller(String),
    Gamescope,
    GameMode,
    FpsCap(u32),
    Vsync,
    Hud(String),
    FrameGen(String),
    VkBasalt,
    OptiScaler,
    ReShade,
    ModDlls,
    ProtonDisplay,
    ProtonUpscalers,
    GpuOffload,
    ModArgs,
}

/// Sidecar MangoHud config to write on disk when Copy or Save to Steam runs.
#[derive(Debug, Clone, PartialEq)]
pub struct SteamMangoHudSidecar {
    pub conf_name: String,
    pub profile: Box<MangoHudProfile>,
}

/// Async-loaded per-game extras used by the pure Steam composer (never blocks
/// the UI thread).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamGameLaunchExtras {
    /// True when the Steam game runs a Windows build under Proton on Linux.
    pub is_proton_build: bool,
    /// Extra env vars from OptiScaler (`PROTON_ENABLE_NVAPI`, `PROTON_FSR4_*`,
    /// `PROTON_MLFG_UPGRADE`).
    pub optiscaler_env: BTreeMap<String, String>,
    /// Active DLL override base names from ReShade, OptiScaler, and Mods.
    pub active_dll_overrides: Vec<String>,
    /// Disabled or removed DLL override base names to strip during surgical merge.
    pub inactive_dll_overrides: Vec<String>,
    /// Extra CLI arguments from installed mods.
    pub extra_mod_args: Vec<String>,
    /// Probed host graphics adapters and frame-gen layers.
    pub graphics: HostGraphics,
    /// Presence flags for UI badges.
    pub has_optiscaler: bool,
    pub has_reshade: bool,
    pub has_mod_dlls: bool,
    /// Whether Feral GameMode's `gamemoderun` binary is available on `$PATH`
    /// on Linux (guards against injecting a broken wrapper on distros such as
    /// Bazzite that omit Feral GameMode).
    pub has_gamemode_bin: bool,
}

/// Complete composed Steam Launch Options result shared by every UI surface.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SteamLaunchComposition {
    /// Full standalone `ENV=VAL ... [wrappers] %command% [args]` string, or
    /// `None` when no Irori feature requires Steam Launch Options.
    pub command: Option<String>,
    /// Ordered Irori env pairs (excluding `WINEDLLOVERRIDES`).
    pub env_vars: Vec<(String, String)>,
    /// Active DLL overrides (`dxgi`, `d3d11`, …) merged into `WINEDLLOVERRIDES`.
    pub dll_overrides: Vec<String>,
    /// Ordered wrapper tokens placed between env vars and `%command%`.
    pub wrappers: Vec<String>,
    /// Trailing CLI args placed after `%command%`.
    pub trailing_args: Vec<String>,
    /// Active feature badges included in `command`.
    pub features: Vec<SteamLaunchFeature>,
    /// When a controller profile is included, its `(profile_id, file_path)`.
    pub controller_file: Option<(String, PathBuf)>,
    /// When vkBasalt is included, its `(scope_name, conf_path)`.
    pub vkbasalt_file: Option<(String, PathBuf)>,
    /// When MangoHud is active (overlay, FPS limiter, or VSync), its resolved
    /// sidecar config to write on disk.
    pub mangohud_sidecar: Option<SteamMangoHudSidecar>,
    /// Cleaned, shell-quoted user wrapper argv sequences emitted into `wrappers`,
    /// used by `merge_into_steam_line` to keep repeated saves idempotent.
    pub(crate) user_wrapper_argvs: Vec<Vec<String>>,
}

/// Format a `KEY=VALUE` shell token, quoting values that contain whitespace or
/// shell metacharacters like `;`.
pub(crate) fn format_env_token(key: &str, value: &str) -> String {
    if value.contains(char::is_whitespace) || value.contains('"') || value.contains(';') {
        let escaped = value.replace('"', "\\\"");
        format!("{key}=\"{escaped}\"")
    } else {
        format!("{key}={value}")
    }
}

fn push_unique_env(env_pairs: &mut Vec<(String, String)>, key: String, value: String) {
    if value.trim().is_empty() {
        return;
    }
    if let Some((_, existing)) = env_pairs.iter_mut().find(|(k, _)| k == &key) {
        *existing = value;
    } else {
        env_pairs.push((key, value));
    }
}

fn is_asi_override(name: &str) -> bool {
    name.trim().to_ascii_lowercase().ends_with(".asi")
}

pub fn normalize_dll_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || is_asi_override(trimmed) {
        return None;
    }
    let clean = trimmed
        .strip_suffix(".dll")
        .or_else(|| trimmed.strip_suffix(".DLL"))
        .unwrap_or(trimmed);
    (!clean.is_empty()).then(|| clean.to_string())
}

/// Pure, synchronous canonical composer used by callers without per-game extras.
pub fn compose_steam_launch_for_settings(
    app: &AppSettings,
    game: &GameSettings,
    scope: &SteamLaunchScope,
    has_mangohud_bin: bool,
    mako_bin: Option<&str>,
    extra_mod_args: &[String],
) -> SteamLaunchComposition {
    compose_steam_launch_for_settings_with_backend(
        app,
        game,
        scope,
        HudBackend::current(),
        has_mangohud_bin,
        mako_bin,
        extra_mod_args,
    )
}

/// Same as [`compose_steam_launch_for_settings`], with an explicit [`HudBackend`].
pub fn compose_steam_launch_for_settings_with_backend(
    app: &AppSettings,
    game: &GameSettings,
    scope: &SteamLaunchScope,
    hud_backend: HudBackend,
    has_mangohud_bin: bool,
    mako_bin: Option<&str>,
    extra_mod_args: &[String],
) -> SteamLaunchComposition {
    let extras = SteamGameLaunchExtras {
        extra_mod_args: extra_mod_args.to_vec(),
        has_gamemode_bin: cached_has_gamemode_bin(),
        ..Default::default()
    };
    compose_steam_launch_for_settings_with_extras(
        app,
        game,
        scope,
        hud_backend,
        has_mangohud_bin,
        mako_bin,
        &extras,
    )
}

#[cfg(target_os = "linux")]
fn next_hud_supported() -> bool {
    irori_runtime::next_hud::supported()
}
#[cfg(not(target_os = "linux"))]
fn next_hud_supported() -> bool {
    false
}
fn is_hud_shown(resolved_hud: &ResolvedHud) -> bool {
    matches!(
        resolved_hud,
        ResolvedHud::MangoHudProfile(_) | ResolvedHud::MangoHudUserConfig
    )
}
fn steam_next_wrapper(
    use_next: bool,
    gamescope_on: bool,
    resolved_hud: &ResolvedHud,
) -> Option<String> {
    steam_next_wrapper_for(
        use_next,
        gamescope_on,
        resolved_hud,
        next_hud_supported(),
        std::env::var_os("APPIMAGE").as_deref(),
        std::env::current_exe().ok().as_deref(),
    )
}
fn steam_next_wrapper_for(
    use_next: bool,
    gamescope_on: bool,
    resolved_hud: &ResolvedHud,
    supported: bool,
    appimage: Option<&std::ffi::OsStr>,
    current_exe: Option<&std::path::Path>,
) -> Option<String> {
    if gamescope_on || !use_next || !supported || !is_hud_shown(resolved_hud) {
        return None;
    }
    let bin = appimage
        .filter(|v| !v.is_empty())
        .and_then(|v| v.to_str())
        .or_else(|| current_exe.and_then(|p| p.to_str()))
        .filter(|s| !s.contains(['\n', '\r', '%']))?;
    Some(format!("'{}' --steam-next-hud", bin.replace('\'', "'\\''")))
}
fn resolve_steam_frame_limit_with_context(
    app: &AppSettings,
    game: &GameSettings,
    cx: LimitContext,
    hud_disabled: bool,
) -> Option<irori_runtime::frame_limit::FrameLimit> {
    if !game.enable_dxvk_fps_limit && game.dxvk_fps_cap.trim() == "0" {
        return None;
    }
    if game.enable_dxvk_fps_limit {
        return irori_runtime::frame_limit::resolve(game, cx);
    }
    let hud_fps = match (hud_disabled, game.game_hud.mode) {
        (true, _) => None,
        (_, irori_settings_schema::GameHudMode::Custom) => game
            .game_hud
            .custom_mangohud
            .as_ref()
            .and_then(|p| p.fps_limit),
        _ => app.hud.mangohud.fps_limit,
    };
    if let Some(fps) = hud_fps.filter(|&n| n > 0) {
        let limiter = irori_runtime::frame_limit::select_limiter(game.fps_limiter, cx)?;
        return Some(irori_runtime::frame_limit::FrameLimit { limiter, fps });
    }
    irori_runtime::frame_limit::resolve(game, cx)
}
fn resolve_steam_frame_limit(
    app: &AppSettings,
    game: &GameSettings,
    resolved_hud: &ResolvedHud,
    flags: (bool, bool, bool, bool, bool),
) -> Option<irori_runtime::frame_limit::FrameLimit> {
    let (is_linux, gamescope_on, mangohud_available, has_mangohud_bin, is_proton_build) = flags;
    let hud_shown = is_hud_shown(resolved_hud);
    let next_active = mangohud_available
        && !gamescope_on
        && hud_shown
        && game.game_hud.use_next.unwrap_or(app.hud.use_next)
        && next_hud_supported();
    let cx = LimitContext {
        linux: is_linux,
        gamescope: gamescope_on,
        mangohud: mangohud_available && (has_mangohud_bin || next_active),
        mangohud_shown: hud_shown,
        wine: is_proton_build,
    };
    resolve_steam_frame_limit_with_context(
        app,
        game,
        cx,
        matches!(resolved_hud, ResolvedHud::Disabled),
    )
}

fn steam_trailing_args(
    is_per_game: bool,
    game: &GameSettings,
    extras: &SteamGameLaunchExtras,
) -> Vec<String> {
    let mut trailing_args: Vec<String> = Vec::new();
    if is_per_game {
        for tok in irori_core::cmd_spec::split_args(&game.launcher_args) {
            if !tok.is_empty() && !trailing_args.contains(&tok) {
                trailing_args.push(tok);
            }
        }
    }
    for arg in &extras.extra_mod_args {
        let t = arg.trim();
        if !t.is_empty() && !trailing_args.iter().any(|x| x == t) {
            trailing_args.push(t.to_string());
        }
    }
    trailing_args
}

/// Full pure canonical Steam Launch Options composer integrating every Linux
/// and cross-platform feature cleanly without duplicating runtime rules.
pub fn compose_steam_launch_for_settings_with_extras(
    app: &AppSettings,
    game: &GameSettings,
    scope: &SteamLaunchScope,
    hud_backend: HudBackend,
    has_mangohud_bin: bool,
    mako_bin: Option<&str>,
    extras: &SteamGameLaunchExtras,
) -> SteamLaunchComposition {
    let paths = Paths::get();
    let is_linux = cfg!(target_os = "linux");
    let is_per_game = matches!(scope, SteamLaunchScope::PerGame(_));
    let mut env_pairs: Vec<(String, String)> = Vec::new();
    let mut wrappers: Vec<String> = Vec::new();
    let mut features: Vec<SteamLaunchFeature> = Vec::new();
    let mut controller_file: Option<(String, PathBuf)> = None;
    let mut vkbasalt_file: Option<(String, PathBuf)> = None;
    let mut mangohud_sidecar: Option<SteamMangoHudSidecar> = None;

    // 1. In-game Controller remap (`SDL_GAMECONTROLLERCONFIG_FILE`)
    let ctrl_override = match scope {
        SteamLaunchScope::PerGame(_) => {
            let v = game.controller_profile.trim();
            (!v.is_empty()).then_some(v)
        }
        SteamLaunchScope::Global => None,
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
        push_unique_env(
            &mut env_pairs,
            "SDL_GAMECONTROLLERCONFIG_FILE".into(),
            path.to_string_lossy().into_owned(),
        );
        let name = app
            .controller
            .game_profiles
            .iter()
            .find(|p| p.id == profile_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| profile_id.to_string());
        features.push(SteamLaunchFeature::Controller(name));
        controller_file = Some((profile_id.to_string(), path));
    }

    // 2. Gamescope & unified Frame Rate / VSync resolution (Linux per-game)
    let gamescope_on =
        is_linux && is_per_game && irori_runtime::wrappers::gamescope_enabled(&game.gamescope);
    let resolved_hud = hud::resolve_effective_hud(
        &app.hud,
        &game.game_hud,
        game.show_mangohud,
        game.show_fps,
        hud_backend,
    );
    let mangohud_available = is_linux && hud_backend == HudBackend::MangoHud;
    let frame_limit = is_per_game
        .then(|| {
            resolve_steam_frame_limit(
                app,
                game,
                &resolved_hud,
                (
                    is_linux,
                    gamescope_on,
                    mangohud_available,
                    has_mangohud_bin,
                    extras.is_proton_build,
                ),
            )
        })
        .flatten();
    let effective_game = irori_runtime::frame_limit::apply(game, frame_limit);
    if let Some(limit) = frame_limit {
        features.push(SteamLaunchFeature::FpsCap(limit.fps));
    }

    // 3. Proton Display, Upscalers, Reflex, and Multi-GPU selection (Linux per-game)
    if is_linux && is_per_game {
        let gpu_env = irori_runtime::graphics::gpu_selection_env(&effective_game, &extras.graphics);
        if !gpu_env.is_empty() {
            for (k, v) in gpu_env {
                push_unique_env(&mut env_pairs, k, v);
            }
            features.push(SteamLaunchFeature::GpuOffload);
        }

        let mut has_mesa_graphics = false;
        if effective_game.amd_anti_lag {
            push_unique_env(
                &mut env_pairs,
                "ENABLE_LAYER_MESA_ANTI_LAG".into(),
                "1".into(),
            );
            has_mesa_graphics = true;
        }
        if effective_game.mesa_glthread {
            push_unique_env(&mut env_pairs, "mesa_glthread".into(), "true".into());
            has_mesa_graphics = true;
        }
        if has_mesa_graphics && !features.contains(&SteamLaunchFeature::GpuOffload) {
            features.push(SteamLaunchFeature::GpuOffload);
        }

        if extras.is_proton_build {
            let proton_env =
                irori_runtime::env::proton_display_and_upscaler_env(&effective_game, gamescope_on);
            let has_display = proton_env.contains_key("PROTON_ENABLE_WAYLAND")
                || proton_env.contains_key("PROTON_ENABLE_HDR")
                || proton_env.contains_key("WINE_FULLSCREEN_FSR")
                || proton_env.contains_key("DXVK_NVAPI_VKREFLEX");
            let has_upscalers = proton_env.contains_key("PROTON_DLSS_UPGRADE")
                || proton_env.contains_key("PROTON_DLSS_INDICATOR")
                || proton_env.contains_key("PROTON_FSR4_RDNA3_UPGRADE")
                || proton_env.contains_key("PROTON_FSR4_UPGRADE")
                || proton_env.contains_key("PROTON_XESS_UPGRADE");
            for (k, v) in proton_env {
                push_unique_env(&mut env_pairs, k, v);
            }
            if has_display {
                features.push(SteamLaunchFeature::ProtonDisplay);
            }
            if has_upscalers {
                features.push(SteamLaunchFeature::ProtonUpscalers);
            }
            if matches!(
                frame_limit,
                Some(irori_runtime::frame_limit::FrameLimit {
                    limiter: Limiter::Dxvk,
                    ..
                })
            ) {
                let mut dxvk_env = EnvMap::new();
                irori_runtime::env::apply_fps_limit(
                    &mut dxvk_env,
                    &effective_game,
                    &HostEnv::default(),
                    true,
                );
                for (k, v) in dxvk_env {
                    push_unique_env(&mut env_pairs, k, v);
                }
            }
        }
    }

    // 4. OptiScaler / ReShade / Mod DLL overrides + OptiScaler PROTON_* env
    let mut dll_overrides: Vec<String> = Vec::new();
    if is_linux && is_per_game && extras.is_proton_build {
        for (k, v) in &extras.optiscaler_env {
            if !k.eq_ignore_ascii_case("WINEDLLOVERRIDES") {
                push_unique_env(&mut env_pairs, k.clone(), v.clone());
            }
        }
        let mut seen_dlls = BTreeSet::new();
        for dll in &extras.active_dll_overrides {
            if let Some(norm) = normalize_dll_name(dll)
                && seen_dlls.insert(norm.to_ascii_lowercase())
            {
                dll_overrides.push(norm);
            }
        }
        if extras.has_optiscaler {
            features.push(SteamLaunchFeature::OptiScaler);
        }
        if extras.has_reshade {
            features.push(SteamLaunchFeature::ReShade);
        }
        if extras.has_mod_dlls {
            features.push(SteamLaunchFeature::ModDlls);
        }
    }

    // 5. Linux Frame Interpolation (`MAKO`, `lsfg-vk`, `AFMF`, or `NVIDIA Smooth Motion`)
    let mut mako_wrapper: Option<String> = None;
    if is_linux {
        if game.smooth_motion {
            push_unique_env(
                &mut env_pairs,
                "NVPRESENT_ENABLE_SMOOTH_MOTION".into(),
                "1".into(),
            );
            if game.smooth_motion_graphics_queue {
                push_unique_env(&mut env_pairs, "NVPRESENT_QUEUE_FAMILY".into(), "1".into());
            }
            features.push(SteamLaunchFeature::FrameGen("Smooth Motion".into()));
        }
        if game.afmf.enabled {
            let mut afmf_vars = EnvMap::new();
            irori_runtime::afmf_env::apply_afmf_env(&game.afmf, &mut afmf_vars);
            for (k, v) in afmf_vars {
                push_unique_env(&mut env_pairs, k, v);
            }
            features.push(SteamLaunchFeature::FrameGen("AFMF".into()));
        }
        if let Some(layer) = game.lsfg.active_layer() {
            match layer {
                FrameGenLayer::Mako => {
                    let mut mako_vars = EnvMap::new();
                    irori_runtime::mako_env::apply_mako_env(&game.lsfg, &mut mako_vars);
                    for (k, v) in mako_vars {
                        push_unique_env(&mut env_pairs, k, v);
                    }
                    mako_wrapper = Some(mako_bin.unwrap_or("mako-launch").to_string());
                    features.push(SteamLaunchFeature::FrameGen("MAKO".into()));
                }
                FrameGenLayer::LsfgVk => {
                    let mut lsfg_vars = EnvMap::new();
                    irori_runtime::mako_env::apply_lsfg_vk_env(&game.lsfg, &mut lsfg_vars);
                    if let Some(dll) = extras.graphics.lsfg.as_ref().and_then(|l| l.dll.as_ref()) {
                        lsfg_vars
                            .insert("LSFGVK_DLL_PATH".into(), dll.to_string_lossy().into_owned());
                    }
                    for (k, v) in lsfg_vars {
                        push_unique_env(&mut env_pairs, k, v);
                    }
                    features.push(SteamLaunchFeature::FrameGen("lsfg-vk".into()));
                }
            }
        }
    }

    // 6. Linux vkBasalt Post-Processing (skipped when MAKO + MangoHud are both active)
    let mangohud_fps_cap = match frame_limit {
        Some(irori_runtime::frame_limit::FrameLimit {
            limiter: Limiter::MangoHud,
            fps,
        }) => Some(fps),
        _ => None,
    };
    let vsync_override = is_per_game && game.vsync != HudVsync::Default;
    let mangohud_will_load = steam_mangohud_will_load(
        is_linux,
        hud_backend,
        &resolved_hud,
        mangohud_fps_cap,
        vsync_override,
    );
    if is_linux && game.vkbasalt.is_active() && !(mako_wrapper.is_some() && mangohud_will_load) {
        vkbasalt_file = Some(push_steam_vkbasalt(
            scope,
            paths,
            &mut env_pairs,
            &mut features,
        ));
    }

    // 7. Performance HUD (`MangoHud` / `Metal HUD`) + MangoHud FPS cap / VSync
    if vsync_override && mangohud_available {
        features.push(SteamLaunchFeature::Vsync);
    }

    let mut mangohud_active_in_gamescope = false;
    let mut mangohud_wrapper: Vec<String> = Vec::new();
    match (hud_backend, &resolved_hud) {
        (HudBackend::MangoHud, ResolvedHud::MangoHudProfile(profile)) => {
            let mut eff_profile = (**profile).clone();
            if let Some(fps) = mangohud_fps_cap {
                eff_profile.fps_limit = Some(fps);
            } else if frame_limit.is_some() {
                eff_profile.fps_limit = None;
            }
            if game.fps_limit_method != irori_settings_schema::FpsLimitMethod::default() {
                eff_profile.fps_limit_method = game.fps_limit_method;
            }
            if vsync_override {
                eff_profile.vsync = game.vsync;
            }
            let conf_name = match scope {
                SteamLaunchScope::PerGame(id) => format!("{}_{}", id.runner.id(), id.app_name),
                SteamLaunchScope::Global => "global".to_string(),
            };
            let conf = paths.mangohud_config_file(&conf_name);
            let presets = paths.mangohud_presets_file(&conf_name);
            if gamescope_on {
                // Inside gamescope, `--mangoapp` drives MangoHud directly; force
                // `MANGOHUD=0` so a session-level `MANGOHUD=1` inherited by Steam
                // cannot load the Vulkan layer into gamescope or the game.
                push_unique_env(&mut env_pairs, "MANGOHUD".into(), "0".into());
                mangohud_active_in_gamescope = true;
            } else if has_mangohud_bin
                && mako_wrapper.is_none()
                && eff_profile.uses_opengl_wrapper()
            {
                if eff_profile.mangohud_dlsym {
                    mangohud_wrapper.push("mangohud".into());
                    mangohud_wrapper.push("--dlsym".into());
                } else {
                    push_unique_env(&mut env_pairs, "MANGOHUD_DLSYM".into(), "0".into());
                    mangohud_wrapper.push("mangohud".into());
                }
            } else {
                push_unique_env(&mut env_pairs, "MANGOHUD".into(), "1".into());
            }
            push_unique_env(
                &mut env_pairs,
                "MANGOHUD_CONFIGFILE".into(),
                conf.to_string_lossy().into_owned(),
            );
            push_unique_env(
                &mut env_pairs,
                "MANGOHUD_PRESETSFILE".into(),
                presets.to_string_lossy().into_owned(),
            );
            features.push(SteamLaunchFeature::Hud("MangoHud".into()));
            mangohud_sidecar = Some(SteamMangoHudSidecar {
                conf_name,
                profile: Box::new(eff_profile),
            });
        }
        (HudBackend::MangoHud, ResolvedHud::MangoHudUserConfig) => {
            if gamescope_on {
                push_unique_env(&mut env_pairs, "MANGOHUD".into(), "0".into());
                mangohud_active_in_gamescope = true;
            } else if has_mangohud_bin && mako_wrapper.is_none() {
                mangohud_wrapper.push("mangohud".into());
                mangohud_wrapper.push("--dlsym".into());
            } else {
                push_unique_env(&mut env_pairs, "MANGOHUD".into(), "1".into());
            }
            features.push(SteamLaunchFeature::Hud("MangoHud".into()));
        }
        (HudBackend::MangoHud, ResolvedHud::Off)
            if mangohud_available && (mangohud_fps_cap.is_some() || vsync_override) =>
        {
            // Load MangoHud hidden (`no_display=1`) purely to enforce FPS cap or VSync.
            let mut hidden_profile = MangoHudProfile {
                no_display: true,
                fps_limit: mangohud_fps_cap,
                fps_limit_method: game.fps_limit_method,
                vsync: game.vsync,
                ..Default::default()
            };
            if !vsync_override {
                hidden_profile.vsync = HudVsync::Default;
            }
            let conf_name = match scope {
                SteamLaunchScope::PerGame(id) => format!("{}_{}", id.runner.id(), id.app_name),
                SteamLaunchScope::Global => "global".to_string(),
            };
            let conf = paths.mangohud_config_file(&conf_name);
            let presets = paths.mangohud_presets_file(&conf_name);
            push_unique_env(
                &mut env_pairs,
                "MANGOHUD_CONFIGFILE".into(),
                conf.to_string_lossy().into_owned(),
            );
            push_unique_env(
                &mut env_pairs,
                "MANGOHUD_PRESETSFILE".into(),
                presets.to_string_lossy().into_owned(),
            );
            if gamescope_on {
                push_unique_env(&mut env_pairs, "MANGOHUD".into(), "0".into());
                mangohud_active_in_gamescope = true;
            } else if has_mangohud_bin && mako_wrapper.is_none() {
                mangohud_wrapper.push("mangohud".into());
                mangohud_wrapper.push("--dlsym".into());
            } else {
                push_unique_env(&mut env_pairs, "MANGOHUD".into(), "1".into());
            }
            mangohud_sidecar = Some(SteamMangoHudSidecar {
                conf_name,
                profile: Box::new(hidden_profile),
            });
        }
        (HudBackend::MangoHud, ResolvedHud::Disabled) => {
            push_unique_env(&mut env_pairs, "DISABLE_MANGOHUD".into(), "1".into());
            push_unique_env(&mut env_pairs, "MANGOHUD".into(), "0".into());
            features.push(SteamLaunchFeature::Hud("MangoHud".into()));
        }
        (HudBackend::MetalHud, ResolvedHud::MetalHud(metal)) => {
            push_unique_env(&mut env_pairs, "MTL_HUD_ENABLED".into(), "1".into());
            push_unique_env(
                &mut env_pairs,
                "MTL_HUD_ALIGNMENT".into(),
                metal.alignment.as_env_value().into(),
            );
            features.push(SteamLaunchFeature::Hud("Metal HUD".into()));
        }
        (HudBackend::MetalHud, ResolvedHud::Disabled) => {
            push_unique_env(&mut env_pairs, "MTL_HUD_ENABLED".into(), "0".into());
            features.push(SteamLaunchFeature::Hud("Metal HUD".into()));
        }
        _ => {}
    }

    if let Some(wrapper) = steam_next_wrapper(
        game.game_hud.use_next.unwrap_or(app.hud.use_next),
        gamescope_on,
        &resolved_hud,
    ) {
        mangohud_wrapper = vec![wrapper];
        push_unique_env(&mut env_pairs, "MANGOHUD".into(), "1".into());
    }

    // 8. Canonical wrapper chain:
    //    `gamescope <flags> [--mangoapp] --` -> user wrappers -> `gamemoderun` -> `mako-launch` -> `mangohud [--dlsym]`
    let user_wrapper_argvs = append_canonical_wrappers(
        WrapperChainInput {
            game,
            effective_game: &effective_game,
            is_linux,
            is_per_game,
            gamescope_on,
            mangohud_active_in_gamescope,
            has_gamemode_bin: extras.has_gamemode_bin,
            mako_wrapper,
            mangohud_wrapper,
        },
        &mut wrappers,
        &mut features,
    );

    // 9. Extra args after `%command%`
    let trailing_args = steam_trailing_args(is_per_game, game, extras);
    if !trailing_args.is_empty() {
        features.push(SteamLaunchFeature::ModArgs);
    }

    let command = if env_pairs.is_empty()
        && dll_overrides.is_empty()
        && wrappers.is_empty()
        && trailing_args.is_empty()
    {
        None
    } else {
        let mut tokens: Vec<String> = Vec::new();
        if !dll_overrides.is_empty() {
            let add: Vec<(&str, &str)> =
                dll_overrides.iter().map(|d| (d.as_str(), "n,b")).collect();
            let val = irori_runtime::env::add_dll_overrides(None, &add);
            tokens.push(format_env_token("WINEDLLOVERRIDES", &val));
        }
        for (k, v) in &env_pairs {
            tokens.push(format_env_token(k, v));
        }
        tokens.extend(wrappers.iter().cloned());
        tokens.push("%command%".into());
        for arg in &trailing_args {
            if !tokens.iter().any(|tok| tok == arg) {
                tokens.push(arg.clone());
            }
        }
        Some(tokens.join(" "))
    };

    SteamLaunchComposition {
        command,
        env_vars: env_pairs,
        dll_overrides,
        wrappers,
        trailing_args,
        features,
        controller_file,
        vkbasalt_file,
        mangohud_sidecar,
        user_wrapper_argvs,
    }
}

//! Canonical GOverlay-style Steam Launch Options composer combining every
//! active Irori feature (in-game Controller remap, MangoHud / Metal HUD,
//! Frame Interpolation via MAKO / lsfg-vk / AFMF / Smooth Motion, Linux vkBasalt,
//! and extra mod/game CLI flags) into one identical copy-ready command across
//! every screen in Irori.

use std::path::PathBuf;

use irori_core::{
    AppSettings, FrameGenLayer, GameId, GameSettings, HudBackend, Paths, ResolvedHud,
};
use irori_runtime::env::EnvMap;
use irori_runtime::hud::launch_env::steam_launch_snippet;

use crate::Backend;
use crate::vkbasalt::vkbasalt_scope_name;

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
    Hud(String),
    FrameGen(String),
    VkBasalt,
    ModArgs,
}

/// Complete composed Steam Launch Options result shared by every UI surface.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamLaunchComposition {
    /// Full `ENV=VAL ... [wrappers] %command% [args]` string, or `None` when no
    /// feature requires Steam Launch Options.
    pub command: Option<String>,
    /// Active feature badges included in `command`.
    pub features: Vec<SteamLaunchFeature>,
    /// When a controller profile is included, its `(profile_id, file_path)` so
    /// clicking Copy or Save ensures the `.txt` mapping file exists on disk.
    pub controller_file: Option<(String, PathBuf)>,
    /// When vkBasalt is included, its `(scope_name, conf_path)` so clicking
    /// Copy or Save ensures `vkBasalt.conf` exists on disk.
    pub vkbasalt_file: Option<(String, PathBuf)>,
}

/// Format a `KEY=VALUE` shell token, quoting values that contain whitespace.
fn format_env_token(key: &str, value: &str) -> String {
    if value.contains(char::is_whitespace) || value.contains('"') {
        let escaped = value.replace('"', "\\\"");
        format!("{key}=\"{escaped}\"")
    } else {
        format!("{key}={value}")
    }
}

/// Combine an optional HUD snippet (`... %command%`), extra `KEY=VALUE` env
/// entries placed before `%command%`, and extra CLI args placed after
/// `%command%` without duplicating existing arguments.
///
/// Returns `None` when none of the inputs require any Steam Launch Options.
pub fn compose_steam_launch_line(
    hud_snippet: Option<&str>,
    extra_env: &[(&str, &str)],
    extra_args: &[String],
) -> Option<String> {
    let cleaned_args: Vec<&str> = extra_args
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let cleaned_env: Vec<(&str, &str)> = extra_env
        .iter()
        .copied()
        .filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
        .collect();
    let hud = hud_snippet.map(str::trim).filter(|s| !s.is_empty());

    if hud.is_none() && cleaned_env.is_empty() && cleaned_args.is_empty() {
        return None;
    }

    let mut parts: Vec<String> = Vec::new();
    for (k, v) in cleaned_env {
        parts.push(format_env_token(k, v));
    }

    if let Some(snippet) = hud {
        parts.push(snippet.to_string());
    } else {
        parts.push("%command%".to_string());
    }

    let mut line = parts.join(" ");
    for arg in cleaned_args {
        if !line.split_whitespace().any(|tok| tok == arg) {
            line.push(' ');
            line.push_str(arg);
        }
    }
    Some(line)
}

/// Pure, synchronous canonical composer used by both UI rendering and async
/// backend callers.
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

/// Same as [`compose_steam_launch_for_settings`], with an explicit [`HudBackend`]
/// (used by the HUD panel and cross-platform UI tests).
pub fn compose_steam_launch_for_settings_with_backend(
    app: &AppSettings,
    game: &GameSettings,
    scope: &SteamLaunchScope,
    hud_backend: HudBackend,
    has_mangohud_bin: bool,
    mako_bin: Option<&str>,
    extra_mod_args: &[String],
) -> SteamLaunchComposition {
    let paths = Paths::get();
    let mut env_pairs: Vec<(String, String)> = Vec::new();
    let mut wrappers: Vec<String> = Vec::new();
    let mut features: Vec<SteamLaunchFeature> = Vec::new();
    let mut controller_file: Option<(String, PathBuf)> = None;
    let mut vkbasalt_file: Option<(String, PathBuf)> = None;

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
        env_pairs.push((
            "SDL_GAMECONTROLLERCONFIG_FILE".into(),
            path.to_string_lossy().into_owned(),
        ));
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

    // 2. Linux Frame Interpolation (`MAKO`, `lsfg-vk`, `AFMF`, or `NVIDIA Smooth Motion`)
    let mut mako_active = false;
    if cfg!(target_os = "linux") {
        if game.smooth_motion {
            env_pairs.push(("NVPRESENT_ENABLE_SMOOTH_MOTION".into(), "1".into()));
            features.push(SteamLaunchFeature::FrameGen("Smooth Motion".into()));
        }
        if game.afmf.enabled {
            let mut afmf_vars = EnvMap::new();
            irori_runtime::afmf_env::apply_afmf_env(&game.afmf, &mut afmf_vars);
            for (k, v) in afmf_vars {
                env_pairs.push((k, v));
            }
            features.push(SteamLaunchFeature::FrameGen("AFMF".into()));
        }
        if let Some(layer) = game.lsfg.active_layer() {
            match layer {
                FrameGenLayer::Mako => {
                    let mut mako_vars = EnvMap::new();
                    irori_runtime::mako_env::apply_mako_env(&game.lsfg, &mut mako_vars);
                    for (k, v) in mako_vars {
                        env_pairs.push((k, v));
                    }
                    wrappers.push(mako_bin.unwrap_or("mako-launch").to_string());
                    mako_active = true;
                    features.push(SteamLaunchFeature::FrameGen("MAKO".into()));
                }
                FrameGenLayer::LsfgVk => {
                    let flow = (f64::from(game.lsfg.flow_scale.clamp(25, 100)) / 100.0).to_string();
                    env_pairs.push(("LSFGVK_ENV".into(), "1".into()));
                    env_pairs.push((
                        "LSFGVK_MULTIPLIER".into(),
                        game.lsfg.multiplier.clamp(2, 20).to_string(),
                    ));
                    env_pairs.push(("LSFGVK_FLOW_SCALE".into(), flow));
                    if game.lsfg.performance_mode {
                        env_pairs.push(("LSFGVK_PERFORMANCE_MODE".into(), "1".into()));
                    }
                    features.push(SteamLaunchFeature::FrameGen("lsfg-vk".into()));
                }
            }
        }
    }

    // 3. Linux vkBasalt Post-Processing
    if cfg!(target_os = "linux") && game.vkbasalt.is_active() {
        let scope_id = match scope {
            SteamLaunchScope::PerGame(id) => Some(id),
            SteamLaunchScope::Global => None,
        };
        let scope_name = vkbasalt_scope_name(scope_id);
        let conf_path = paths.vkbasalt_config_file(&scope_name);
        env_pairs.push(("ENABLE_VKBASALT".into(), "1".into()));
        env_pairs.push((
            "VKBASALT_CONFIG_FILE".into(),
            conf_path.to_string_lossy().into_owned(),
        ));
        features.push(SteamLaunchFeature::VkBasalt);
        vkbasalt_file = Some((scope_name, conf_path));
    }

    // 4. Performance HUD (`MangoHud` / `Metal HUD`)
    let resolved_hud = irori_core::hud::resolve_effective_hud(
        &app.hud,
        &game.game_hud,
        game.show_mangohud,
        game.show_fps,
        hud_backend,
    );
    let mut hud_tail_snippet: Option<String> = None;
    if !matches!(resolved_hud, ResolvedHud::Off) {
        let conf_name = match scope {
            SteamLaunchScope::PerGame(id)
                if game.game_hud.mode == irori_core::GameHudMode::Custom =>
            {
                format!("{}_{}", id.runner.id(), id.app_name)
            }
            _ => "global".to_string(),
        };
        let conf = paths.mangohud_config_file(&conf_name);
        let presets = paths.mangohud_presets_file(&conf_name);
        // When MAKO's `mako-launch` wraps `%command%`, MAKO handles MangoHud
        // directly via `MANGOHUD=1` without needing `mangohud --dlsym` wrapper.
        let use_wrapper_bin = has_mangohud_bin && !mako_active;
        if let Some(snippet) =
            steam_launch_snippet(hud_backend, &resolved_hud, &conf, &presets, use_wrapper_bin)
        {
            let hud_name = match hud_backend {
                HudBackend::MetalHud => "Metal HUD",
                _ => "MangoHud",
            };
            features.push(SteamLaunchFeature::Hud(hud_name.into()));
            if mako_active {
                // Strip trailing `%command%` so `mako-launch` sits right before `%command%`.
                let prefix = snippet.trim_end_matches("%command%").trim();
                if !prefix.is_empty() {
                    hud_tail_snippet = Some(prefix.to_string());
                }
            } else {
                hud_tail_snippet = Some(snippet);
            }
        }
    }

    // 5. Extra args after `%command%`
    let mut trailing_args: Vec<String> = Vec::new();
    if matches!(scope, SteamLaunchScope::PerGame(_)) {
        for tok in irori_core::process::split_args(&game.launcher_args) {
            if !tok.is_empty() && !trailing_args.contains(&tok) {
                trailing_args.push(tok);
            }
        }
    }
    for arg in extra_mod_args {
        let t = arg.trim();
        if !t.is_empty() && !trailing_args.iter().any(|x| x == t) {
            trailing_args.push(t.to_string());
        }
    }
    if !trailing_args.is_empty() {
        features.push(SteamLaunchFeature::ModArgs);
    }

    if env_pairs.is_empty()
        && wrappers.is_empty()
        && hud_tail_snippet.is_none()
        && trailing_args.is_empty()
    {
        return SteamLaunchComposition::default();
    }

    let mut tokens: Vec<String> = Vec::new();
    for (k, v) in env_pairs {
        tokens.push(format_env_token(&k, &v));
    }

    if mako_active {
        if let Some(hud_env) = hud_tail_snippet {
            tokens.push(hud_env);
        }
        for w in wrappers {
            tokens.push(w);
        }
        tokens.push("%command%".into());
    } else if let Some(hud_snippet) = hud_tail_snippet {
        tokens.push(hud_snippet);
    } else {
        for w in wrappers {
            tokens.push(w);
        }
        tokens.push("%command%".into());
    }

    let mut command = tokens.join(" ");
    for arg in trailing_args {
        if !command.split_whitespace().any(|tok| tok == arg) {
            command.push(' ');
            command.push_str(&arg);
        }
    }

    SteamLaunchComposition {
        command: Some(command),
        features,
        controller_file,
        vkbasalt_file,
    }
}

impl Backend {
    /// Synchronous unified Steam Launch Options snapshot for UI rendering (zero
    /// blocking filesystem or subprocess calls).
    pub fn compose_steam_launch_sync(
        &self,
        scope: &SteamLaunchScope,
        has_mangohud_bin: bool,
        mako_bin: Option<&str>,
        extra_mod_args: &[String],
    ) -> SteamLaunchComposition {
        let app = self.settings.app();
        let game = match scope {
            SteamLaunchScope::PerGame(id) => self.settings.game(id),
            SteamLaunchScope::Global => app.game.clone(),
        };
        compose_steam_launch_for_settings(
            &app,
            &game,
            scope,
            has_mangohud_bin,
            mako_bin,
            extra_mod_args,
        )
    }

    /// Async wrapper composing unified Steam Launch Options for `id`.
    pub async fn compose_steam_launch_options(
        &self,
        id: &GameId,
        extra_mod_args: &[String],
    ) -> Option<String> {
        let has_bin = irori_core::host::find_program("mangohud").await.is_some();
        self.compose_steam_launch_sync(
            &SteamLaunchScope::PerGame(id.clone()),
            has_bin,
            cached_mako_bin(),
            extra_mod_args,
        )
        .command
    }
}

/// Process-cached lookup for `mako-launch` / `mako-run` on Linux.
pub fn cached_mako_bin() -> Option<&'static str> {
    static MAKO_BIN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    MAKO_BIN
        .get_or_init(|| {
            if !cfg!(target_os = "linux") {
                return None;
            }
            let home = dirs::home_dir().unwrap_or_default();
            irori_runtime::graphics::find_mako(&irori_runtime::env::HostEnv::current(), &home)
                .map(|p| p.to_string_lossy().into_owned())
        })
        .as_deref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;

    #[test]
    fn composes_hud_env_and_args_without_duplicates() {
        assert_eq!(compose_steam_launch_line(None, &[], &[]), None);

        let hud = "MANGOHUD_CONFIGFILE=\"/tmp/g.conf\" mangohud --dlsym %command%";
        let composed = compose_steam_launch_line(
            Some(hud),
            &[("PROTON_ENABLE_NVAPI", "1")],
            &["-aspect".into(), "21:9".into(), "-aspect".into()],
        )
        .unwrap();
        assert_eq!(
            composed,
            "PROTON_ENABLE_NVAPI=1 MANGOHUD_CONFIGFILE=\"/tmp/g.conf\" mangohud --dlsym %command% -aspect 21:9"
        );

        let only_args =
            compose_steam_launch_line(None, &[], &["--doorstop-enable".into(), "true".into()])
                .unwrap();
        assert_eq!(only_args, "%command% --doorstop-enable true");
    }

    #[test]
    fn unified_composer_combines_mako_vkbasalt_hud_and_args() {
        let mut app = AppSettings::default();
        app.hud.mode = irori_core::GlobalHudMode::IroriProfile;
        let game = GameSettings {
            launcher_args: "-nolauncher".into(),
            lsfg: irori_core::LsfgSettings {
                enabled: true,
                layer: irori_core::LAYER_MAKO.into(),
                multiplier: 3,
                ..Default::default()
            },
            vkbasalt: irori_core::VkBasaltSettings {
                enabled: true,
                cas: 40,
                ..Default::default()
            },
            ..Default::default()
        };

        let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "1091500"));
        let res =
            compose_steam_launch_for_settings(&app, &game, &scope, true, Some("mako-launch"), &[]);
        let cmd = res.command.expect("command");
        assert!(cmd.ends_with("%command% -nolauncher"), "{cmd}");
        if cfg!(target_os = "linux") {
            assert!(cmd.contains("MAKO_ENV=1"), "{cmd}");
            assert!(cmd.contains("MAKO_MULTIPLIER=3"), "{cmd}");
            assert!(cmd.contains("ENABLE_VKBASALT=1"), "{cmd}");
            assert!(cmd.contains("VKBASALT_CONFIG_FILE="), "{cmd}");
            assert!(cmd.contains("MANGOHUD=1"), "{cmd}");
            assert!(cmd.contains("mako-launch %command%"), "{cmd}");
            assert!(!cmd.contains("mangohud --dlsym"), "{cmd}");
        }
    }

    #[test]
    fn unified_composer_includes_afmf_vars_with_hud() {
        let mut app = AppSettings::default();
        app.hud.mode = irori_core::GlobalHudMode::IroriProfile;
        let game = GameSettings {
            afmf: irori_core::AfmfSettings {
                enabled: true,
                performance_mode: "quality".into(),
                gamescope_compat: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "1091500"));
        let res = compose_steam_launch_for_settings(&app, &game, &scope, true, None, &[]);
        if cfg!(target_os = "linux") {
            let cmd = res.command.expect("command");
            assert!(cmd.contains("AFMF_ENABLE=1"), "{cmd}");
            assert!(cmd.contains("AFMF_PERFORMANCE_MODE=quality"), "{cmd}");
            assert!(cmd.contains("AFMF_GAMESCOPE=1"), "{cmd}");
            assert!(
                res.features
                    .contains(&SteamLaunchFeature::FrameGen("AFMF".into()))
            );
        }
    }
}

//! Unified GOverlay-style Steam Launch Options composer combining active
//! MangoHud/MetalHUD settings, Ultrawide CLI flags, and optional Mod CLI flags
//! into one copy-ready `... %command% ...` line so pasting one never clobbers
//! the others.

use irori_core::{GameId, HudBackend, Paths, ResolvedHud};
use irori_runtime::hud::launch_env::steam_launch_snippet;

use crate::Backend;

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
        if v.contains(char::is_whitespace) {
            parts.push(format!("{k}=\"{v}\""));
        } else {
            parts.push(format!("{k}={v}"));
        }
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

impl Backend {
    /// Compose one unified Steam Launch Options line for `id` combining:
    /// 1. Effective MangoHud / MetalHUD snippet (if enabled/custom)
    /// 2. Active Ultrawide fix `launch_args` (if enabled and non-empty)
    /// 3. Optional extra mod CLI arguments
    ///
    /// Returns `None` when no Launch Options are needed (for example when
    /// `user.reg` already handles all DLL overrides and HUD is off).
    pub async fn compose_steam_launch_options(
        &self,
        id: &GameId,
        extra_mod_args: &[String],
    ) -> Option<String> {
        let app = self.settings.app();
        let game = self.settings.game(id);
        let hud_backend = HudBackend::current();
        let resolved = irori_core::hud::resolve_effective_hud(
            &app.hud,
            &game.game_hud,
            game.show_mangohud,
            game.show_fps,
            hud_backend,
        );
        let hud_snippet = if matches!(resolved, ResolvedHud::Off) {
            None
        } else {
            let conf_name = if game.game_hud.mode == irori_core::GameHudMode::Custom {
                format!("{}_{}", id.runner.id(), id.app_name)
            } else {
                "global".to_string()
            };
            let paths = Paths::get();
            let conf = paths.mangohud_config_file(&conf_name);
            let presets = paths.mangohud_presets_file(&conf_name);
            let has_bin = irori_core::host::find_program("mangohud").await.is_some();
            steam_launch_snippet(hud_backend, &resolved, &conf, &presets, has_bin)
        };

        let mut args: Vec<String> = Vec::new();
        let id_owned = id.clone();
        if let Ok(Ok(Some(rec))) =
            tokio::task::spawn_blocking(move || irori_reshade::ultrawide::read_record(&id_owned))
                .await
            && rec.enabled
        {
            args.extend(rec.launch_args);
        }
        args.extend(extra_mod_args.iter().cloned());

        compose_steam_launch_line(hud_snippet.as_deref(), &[], &args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

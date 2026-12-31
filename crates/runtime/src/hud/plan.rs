//! Effective HUD launch plan resolution and managed MangoHud config writing.

use std::path::PathBuf;

use anyhow::Result;
use irori_core::{GameId, InstallPlatform, cmd_spec::CommandSpec};
use irori_settings_schema::{AppSettings, GameSettings};

/// Resolve the effective HUD configuration for an optional `game_id`, write any
/// Irori-managed `MangoHud.conf` under `paths` (unless `write` is off, for a
/// preview: the file is only named then), and return the launch mutations.
pub async fn prepare_hud_plan_for_paths(
    paths: &irori_core::Paths,
    app: &AppSettings,
    settings: &GameSettings,
    game_id: Option<&GameId>,
    _platform: InstallPlatform,
    gamescope_enabled: bool,
    write: bool,
) -> Result<super::launch_env::HudLaunchPlan> {
    let backend = irori_settings_schema::HudBackend::current();
    let resolved = irori_settings_schema::hud::resolve_effective_hud(
        &app.hud,
        &settings.game_hud,
        settings.show_mangohud,
        settings.show_fps,
        backend,
    );
    let deck_game_mode = cfg!(target_os = "linux") && crate::locations::is_steam_deck_game_mode();
    let gamescope_session = cfg!(target_os = "linux") && crate::locations::is_gamescope_session();
    let gamescope_enabled = gamescope_enabled && !gamescope_session;

    let mut config_file: Option<PathBuf> = None;
    let mut presets_file: Option<PathBuf> = None;
    let mut mangohud_dir: Option<PathBuf> = None;
    let mut mangohud_bin_path: Option<PathBuf> = None;
    let standby_overlay_hud = backend == irori_settings_schema::HudBackend::MangoHud
        && !deck_game_mode
        && matches!(resolved, irori_settings_schema::ResolvedHud::Off)
        && app.overlay.enabled;

    if backend == irori_settings_schema::HudBackend::MangoHud
        && !deck_game_mode
        && matches!(
            resolved,
            irori_settings_schema::ResolvedHud::MangoHudUserConfig
        )
    {
        let linux_env =
            irori_core::task::spawn_blocking(super::hardware_linux::detect_linux_hud_env_effective)
                .await
                .unwrap_or_else(|_| super::hardware_linux::detect_linux_hud_env_effective());
        mangohud_bin_path = linux_env.mangohud_bin_path;
        let host = crate::env::HostEnv::current();
        mangohud_dir = super::launch_env::user_mangohud_config_dir(&host);
    } else if backend == irori_settings_schema::HudBackend::MangoHud
        && !deck_game_mode
        && (matches!(
            resolved,
            irori_settings_schema::ResolvedHud::MangoHudProfile(_)
        ) || standby_overlay_hud)
    {
        let standby_profile = standby_overlay_hud.then(|| {
            let mut p = app.hud.mangohud.clone();
            app.hud.hydrate_profile(&mut p);
            p
        });
        let active_profile = match (&resolved, &standby_profile) {
            (irori_settings_schema::ResolvedHud::MangoHudProfile(profile), _) => {
                Some(profile.as_ref())
            }
            (_, Some(profile)) => Some(profile),
            _ => None,
        };

        if let Some(profile) = active_profile {
            let (bin, file, presets_path, dir) =
                super::prepare_mangohud_files(paths, app, settings, game_id, profile, write)
                    .await?;
            mangohud_bin_path = bin;
            config_file = Some(file);
            presets_file = Some(presets_path);
            mangohud_dir = Some(dir);
        }
    }

    let mut plan = super::launch_env::build_hud_launch_plan(&super::launch_env::HudLaunchInput {
        backend,
        resolved: &resolved,
        config_file: config_file.as_deref(),
        presets_file: presets_file.as_deref(),
        mangohud_dir: mangohud_dir.as_deref(),
        mangohud_bin_path: mangohud_bin_path.as_deref(),
        gamescope_enabled,
        deck_game_mode,
    });
    if standby_overlay_hud {
        if let Some(cfg) = config_file {
            plan.env_set.insert(
                "MANGOHUD_CONFIGFILE".into(),
                cfg.to_string_lossy().into_owned(),
            );
            plan.sandbox_ro_binds.push(cfg);
        }
        if let Some(presets) = presets_file {
            plan.env_set.insert(
                "MANGOHUD_PRESETSFILE".into(),
                presets.to_string_lossy().into_owned(),
            );
            if !plan.sandbox_ro_binds.iter().any(|p| p == &presets) {
                plan.sandbox_ro_binds.push(presets);
            }
        }
        if let Some(dir) = mangohud_dir
            && !plan.sandbox_ro_binds.iter().any(|p| p == &dir)
        {
            plan.sandbox_ro_binds.push(dir);
        }
    }
    Ok(plan)
}

/// Write any managed HUD configuration under `paths` and apply the resulting
/// environment variables to `spec`.
pub async fn apply_hud_to_command_with_paths(
    spec: &mut CommandSpec,
    paths: &irori_core::Paths,
    app: &AppSettings,
    settings: &GameSettings,
    game_id: Option<&GameId>,
    platform: InstallPlatform,
) -> Result<()> {
    let plan =
        prepare_hud_plan_for_paths(paths, app, settings, game_id, platform, false, true).await?;
    super::launch_env::apply_hud_plan_to_spec(spec, &plan);
    Ok(())
}

/// Write any managed HUD configuration under the active [`irori_core::Paths`] and apply
/// the resulting environment variables to `spec`.
pub async fn apply_hud_to_command(
    spec: &mut CommandSpec,
    app: &AppSettings,
    settings: &GameSettings,
    game_id: Option<&GameId>,
    platform: InstallPlatform,
) -> Result<()> {
    apply_hud_to_command_with_paths(
        spec,
        irori_core::Paths::get(),
        app,
        settings,
        game_id,
        platform,
    )
    .await
}

//! Performance HUD runtime support: Linux hardware detection, MangoHud.conf
//! serialization, X11 case-sensitive keysym mapping, and cross-platform launch
//! environment/wrapper/Flatpak/Steam helpers.

pub mod hardware_linux;
pub mod keysym;
pub mod launch_env;
pub mod mangohud_conf;
pub mod plan;
pub mod rtss_csv;
pub mod rtss_osd;

use std::path::PathBuf;

use anyhow::Result;
pub use irori_core_io::live_file::{
    write_config_atomic, write_config_live, write_config_live_if_changed,
};

/// Merge unified `GameSettings` timing fields (`fps_limit_method`, `vsync`)
/// onto `profile` (preserving legacy profile overrides when the unified fields
/// are still at their defaults), render both config files, and optionally write
/// them live to disk.
pub(crate) async fn prepare_mangohud_files(
    paths: &irori_core::Paths,
    app: &irori_settings_schema::AppSettings,
    settings: &irori_settings_schema::GameSettings,
    game_id: Option<&irori_core::GameId>,
    profile: &irori_settings_schema::MangoHudProfile,
    write: bool,
) -> Result<(Option<PathBuf>, PathBuf, PathBuf, PathBuf)> {
    let linux_env =
        irori_core::task::spawn_blocking(hardware_linux::detect_linux_hud_env_effective)
            .await
            .unwrap_or_else(|_| hardware_linux::detect_linux_hud_env_effective());
    let mut effective = profile.clone();
    if settings.fps_limit_method != irori_settings_schema::FpsLimitMethod::default() {
        effective.fps_limit_method = settings.fps_limit_method;
    }
    if settings.vsync != irori_settings_schema::HudVsync::Default {
        effective.vsync = settings.vsync;
    }
    let dir = paths.mangohud_dir();
    let conf_name = if settings.game_hud.mode == irori_settings_schema::GameHudMode::Custom
        && let Some(id) = game_id
    {
        format!("{}_{}", id.runner.id(), id.app_name)
    } else {
        "global".to_string()
    };
    let file = paths.mangohud_config_file(&conf_name);
    let presets_path = paths.mangohud_presets_file(&conf_name);
    let ctx = mangohud_conf::ConfRenderContext {
        detected_gpu_label: hardware_linux::default_gpu_short_label(
            &effective.gpu_selection,
            &linux_env.gpus,
        ),
        detected_cpu_label: linux_env.cpu_label.clone(),
        gpu_vendor: hardware_linux::default_gpu_vendor(&effective.gpu_selection, &linux_env.gpus),
        cpu_vendor: linux_env.cpu_vendor,
        pci_dev: hardware_linux::resolve_pci_dev(&effective.gpu_selection, &linux_env.gpus),
        theme_colors: app.hud.cached_theme_colors.clone(),
    };
    let rendered_presets = mangohud_conf::render_mangohud_presets(&effective);
    let rendered = mangohud_conf::render_mangohud_conf(&effective, &ctx);
    if write {
        // Write presets before config so MangoHud's IN_MODIFY reload
        // on the config file sees the fresh preset definitions at once.
        let presets_changed =
            write_config_live_if_changed(&presets_path, &rendered_presets, false).await?;
        write_config_live_if_changed(&file, &rendered, presets_changed).await?;
    }
    Ok((linux_env.mangohud_bin_path, file, presets_path, dir))
}

/// Write a Steam sidecar `MangoHud.conf` and `presets.conf` under `conf_name`
/// for `profile` (already resolved with `fps_limit`, `fps_limit_method`,
/// `vsync`, and `no_display`).
pub async fn write_steam_mangohud_sidecar(
    paths: &irori_core::Paths,
    app: &irori_settings_schema::AppSettings,
    conf_name: &str,
    profile: &irori_settings_schema::MangoHudProfile,
) -> Result<(PathBuf, PathBuf)> {
    let linux_env =
        irori_core::task::spawn_blocking(hardware_linux::detect_linux_hud_env_effective)
            .await
            .unwrap_or_else(|_| hardware_linux::detect_linux_hud_env_effective());
    let file = paths.mangohud_config_file(conf_name);
    let presets_path = paths.mangohud_presets_file(conf_name);
    let ctx = mangohud_conf::ConfRenderContext {
        detected_gpu_label: hardware_linux::default_gpu_short_label(
            &profile.gpu_selection,
            &linux_env.gpus,
        ),
        detected_cpu_label: linux_env.cpu_label.clone(),
        gpu_vendor: hardware_linux::default_gpu_vendor(&profile.gpu_selection, &linux_env.gpus),
        cpu_vendor: linux_env.cpu_vendor,
        pci_dev: hardware_linux::resolve_pci_dev(&profile.gpu_selection, &linux_env.gpus),
        theme_colors: app.hud.cached_theme_colors.clone(),
    };
    let rendered_presets = mangohud_conf::render_mangohud_presets(profile);
    let rendered = mangohud_conf::render_mangohud_conf(profile, &ctx);
    let presets_changed =
        write_config_live_if_changed(&presets_path, &rendered_presets, false).await?;
    write_config_live_if_changed(&file, &rendered, presets_changed).await?;
    Ok((file, presets_path))
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

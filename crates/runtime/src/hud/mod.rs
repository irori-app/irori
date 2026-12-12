//! Performance HUD runtime support: Linux hardware detection, MangoHud.conf
//! serialization, X11 case-sensitive keysym mapping, and cross-platform launch
//! environment/wrapper/Flatpak/Steam helpers.

pub mod hardware_linux;
pub mod keysym;
pub mod launch_env;
pub mod mangohud_conf;
pub mod plan;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

/// Atomically write `content` to `path` by writing a unique sibling temp file
/// and renaming it asynchronously. Never touches `~/.config/MangoHud/MangoHud.conf`.
pub async fn write_config_atomic(path: &Path, content: &str) -> Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| format!("creating HUD config directory {}", parent.display()))?;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_os = OsString::from(path.as_os_str());
    tmp_os.push(format!(".{}-{seq}.tmp", std::process::id()));
    let tmp_path = PathBuf::from(tmp_os);

    tokio::fs::write(&tmp_path, content.as_bytes())
        .await
        .with_context(|| format!("writing temporary HUD config {}", tmp_path.display()))?;
    tokio::fs::rename(&tmp_path, path).await.with_context(|| {
        format!(
            "renaming temporary HUD config {} to {}",
            tmp_path.display(),
            path.display()
        )
    })?;
    Ok(())
}

/// Update `path` for live MangoHud hot-reload: when `path` already exists,
/// truncates and writes in-place so the file's inode is preserved and
/// MangoHud's `inotify` (`IN_MODIFY`) watcher reloads immediately in running
/// games and `vkcube`. When `path` does not exist yet, creates it atomically
/// via [`write_config_atomic`].
pub async fn write_config_live(path: &Path, content: &str) -> Result<()> {
    if tokio::fs::try_exists(path).await.unwrap_or(false) {
        tokio::fs::write(path, content.as_bytes())
            .await
            .with_context(|| format!("updating live HUD config {}", path.display()))?;
        return Ok(());
    }
    write_config_atomic(path, content).await
}

/// Merge unified `GameSettings` timing fields (`fps_limit_method`, `vsync`)
/// onto `profile` (preserving legacy profile overrides when the unified fields
/// are still at their defaults), render both config files, and optionally write
/// them live to disk.
pub(crate) async fn prepare_mangohud_files(
    paths: &irori_core::Paths,
    app: &irori_core::AppSettings,
    settings: &irori_core::GameSettings,
    game_id: Option<&irori_core::GameId>,
    profile: &irori_core::MangoHudProfile,
    write: bool,
) -> Result<(Option<PathBuf>, PathBuf, PathBuf, PathBuf)> {
    let linux_env =
        irori_core::task::spawn_blocking(hardware_linux::detect_linux_hud_env_effective)
            .await
            .unwrap_or_else(|_| hardware_linux::detect_linux_hud_env_effective());
    let mut effective = profile.clone();
    if settings.fps_limit_method != irori_core::FpsLimitMethod::default() {
        effective.fps_limit_method = settings.fps_limit_method;
    }
    if settings.vsync != irori_core::HudVsync::Default {
        effective.vsync = settings.vsync;
    }
    let dir = paths.mangohud_dir();
    let conf_name = if settings.game_hud.mode == irori_core::GameHudMode::Custom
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
        write_config_live(&presets_path, &rendered_presets).await?;
        write_config_live(&file, &rendered).await?;
    }
    Ok((linux_env.mangohud_bin_path, file, presets_path, dir))
}

/// Write a Steam sidecar `MangoHud.conf` and `presets.conf` under `conf_name`
/// for `profile` (already resolved with `fps_limit`, `fps_limit_method`,
/// `vsync`, and `no_display`).
pub async fn write_steam_mangohud_sidecar(
    paths: &irori_core::Paths,
    app: &irori_core::AppSettings,
    conf_name: &str,
    profile: &irori_core::MangoHudProfile,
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
    write_config_live(&presets_path, &rendered_presets).await?;
    write_config_live(&file, &rendered).await?;
    Ok((file, presets_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn write_config_atomic_creates_dirs_and_replaces_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("nested/mangohud/global.conf");
        write_config_atomic(&target, "legacy_layout=false\nfps\n")
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "legacy_layout=false\nfps\n"
        );
        let tmp_file = dir.path().join("nested/mangohud/global.conf.tmp");
        assert!(!tmp_file.exists());

        write_config_atomic(&target, "legacy_layout=false\nfps_only=1\n")
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "legacy_layout=false\nfps_only=1\n"
        );
        assert!(!tmp_file.exists());
    }

    #[tokio::test]
    async fn write_config_live_creates_and_preserves_inode_on_update() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("mangohud/global.conf");
        write_config_live(&target, "legacy_layout=false\nfps_limit=90\n")
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "legacy_layout=false\nfps_limit=90\n"
        );
        #[cfg(unix)]
        let inode_before = {
            use std::os::unix::fs::MetadataExt as _;
            std::fs::metadata(&target).unwrap().ino()
        };

        write_config_live(&target, "legacy_layout=false\nfps_limit=30\n")
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "legacy_layout=false\nfps_limit=30\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            assert_eq!(std::fs::metadata(&target).unwrap().ino(), inode_before);
        }
    }
}

//! Game launch log file writing and pre/post-launch script helpers.

use irori_settings_schema::{GameSettings, SandboxSettings, WineInstallation};
use std::path::Path;

use anyhow::Result;
use irori_core::{CancellationToken, GameInfo, util};
use irori_core_io::process::{self, RunOptions};

pub(crate) fn write_log_header(
    path: &Path,
    game: &GameInfo,
    settings: &GameSettings,
    sandbox: Option<SandboxSettings>,
) -> Result<()> {
    write_log_header_with_wine(path, game, settings, sandbox, None)
}

pub(crate) fn write_log_header_with_wine(
    path: &Path,
    game: &GameInfo,
    settings: &irori_core::GameSettings,
    sandbox: Option<irori_core::SandboxSettings>,
    uses_wine: Option<bool>,
) -> Result<()> {
    if path == Path::new(irori_core::platform::null_device()) {
        return Ok(());
    }
    let launcher_override = launcher_header_settings(game, settings);
    let settings = launcher_override.as_ref().unwrap_or(settings);
    let include_wine = should_log_wine(game, settings, uses_wine);
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut header = crate::DiagnosticEnv::current().format_game_log_preamble(
        &game.title,
        &game.id().to_string(),
        &util::now_rfc3339(),
    );
    if let Some(p) = game.install_path() {
        header.push_str(&format!("Install path: {}\n", p.display()));
    }
    if let Some(install) = game.install.as_ref()
        && !install.executable.trim().is_empty()
    {
        if install.executable_source.is_unknown() {
            header.push_str(&format!("Executable: {}\n", install.executable));
        } else {
            header.push_str(&format!(
                "Executable: {} (source: {})\n",
                install.executable,
                install.executable_source.log_label()
            ));
        }
    }
    if !settings.target_exe.trim().is_empty() {
        header.push_str(&format!(
            "Target executable override: {}\n",
            settings.target_exe.trim()
        ));
    }
    if include_wine && settings.wine_version.is_set() {
        header.push_str(&format!(
            "Wine: {} ({})\nPrefix: {}\n",
            settings.wine_version.name, settings.wine_version.bin, settings.wine_prefix
        ));
    }
    if let Some(sandbox) = sandbox {
        let mut blocked = Vec::new();
        if sandbox.no_network {
            blocked.push("the network");
        }
        if sandbox.no_home {
            blocked.push("the home folder and other drives");
        }
        let backend_name = if cfg!(windows) {
            if sandbox.no_home {
                "Windows restricted account (irori-sandbox)"
            } else {
                "Windows per-app firewall (normal user)"
            }
        } else {
            "bubblewrap"
        };
        header.push_str(&format!(
            "Sandbox: {backend_name}, without {}\n",
            blocked.join(" or ")
        ));
    }
    header.push_str(&format!(
        "Settings: {}\n\n",
        loggable_settings(settings, include_wine)
    ));
    std::fs::write(path, header)?;
    Ok(())
}

/// Whether this launch actually runs through Wine/Proton and should record
/// `Wine:` / `Prefix:` / `wineVersion` in the game log header.
fn should_log_wine(
    game: &GameInfo,
    settings: &irori_core::GameSettings,
    uses_wine: Option<bool>,
) -> bool {
    if !settings.wine_version.is_set() {
        return false;
    }
    if let Some(explicit) = uses_wine {
        return explicit;
    }
    if settings.no_wine
        || game.browser_url.is_some()
        || game.flatpak_app_id.is_some()
        || game.runner() == irori_core::Runner::Emulation
    {
        return false;
    }
    if let Some(platform) = game.installed_platform() {
        if !platform.needs_wine() {
            return false;
        }
    } else if game.is_linux_native
        || !irori_core::HostPlatform::current().needs_wine(irori_core::InstallPlatform::Windows)
    {
        return false;
    }
    let candidate_exe = if !settings.target_exe.trim().is_empty() {
        Some(settings.target_exe.trim())
    } else {
        game.install
            .as_ref()
            .map(|i| i.executable.trim())
            .filter(|e| !e.is_empty())
    };
    if let Some(exe) = candidate_exe {
        let exe_path = Path::new(exe);
        if exe_path
            .file_name()
            .is_some_and(|n| irori_core::program_kind::is_appimage(&n.to_string_lossy()))
        {
            return false;
        }
        let full = if exe_path.is_absolute() {
            Some(exe_path.to_path_buf())
        } else {
            game.install_path().map(|dir| dir.join(exe_path))
        };
        if let Some(full) = full
            && irori_core::program_kind::of_file(&full)
                == irori_core::program_kind::ProgramKind::Native
        {
            return false;
        }
    }
    true
}

/// Resolves a third-party launcher's configured Wine build and prefix from
/// `launchers.json` so game logs report the actual launcher prefix instead of
/// the global default prefix.
fn launcher_header_settings(game: &GameInfo, settings: &GameSettings) -> Option<GameSettings> {
    if game.runner() != irori_core::Runner::Launchers {
        return None;
    }
    let (launcher_id, _) = game.app_name.split_once(':')?;
    let state_path = irori_core::Paths::get()
        .store_config_dir(&irori_core::Runner::Launchers)
        .join("launchers.json");
    let state: serde_json::Value = irori_core_io::json_store::read(&state_path).ok()??;
    let setup = state.get("setups")?.get(launcher_id)?;
    let mut effective = settings.clone();
    if let Some(prefix) = setup
        .get("prefix")
        .and_then(serde_json::Value::as_str)
        .filter(|p| !p.trim().is_empty())
    {
        effective.wine_prefix = prefix.to_string();
    }
    if let Some(wine_val) = setup.get("wine")
        && let Ok(wine) = serde_json::from_value::<WineInstallation>(wine_val.clone())
        && wine.is_set()
    {
        effective.wine_version = wine;
    }
    Some(effective)
}

/// The settings for a game log, which the user may share: variables that
/// look like secrets lose their value, and Wine fields are omitted for native
/// launches so log viewers never display a spurious Proton/Wine pill.
fn loggable_settings<T: serde::Serialize>(settings: &T, include_wine: bool) -> String {
    let mut value = serde_json::to_value(settings).unwrap_or_default();
    if !include_wine && let Some(map) = value.as_object_mut() {
        map.remove("wineVersion");
        map.remove("winePrefix");
    }
    if let Some(vars) = value
        .get_mut("enviromentOptions")
        .and_then(|v| v.as_array_mut())
    {
        for var in vars {
            let secret = var
                .get("key")
                .and_then(|k| k.as_str())
                .is_some_and(process::is_secret_var);
            if secret {
                var["value"] = "***".into();
            }
        }
    }
    value.to_string()
}

pub fn append_log(path: &Path, text: &str) {
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = f.write_all(text.as_bytes());
    }
}
/// Run a before- or after-launch script and wait for it; `cancel` ends it
/// (with everything in its process group).
pub(super) async fn run_script(
    script: &str,
    game: &GameInfo,
    log_file: &Path,
    cancel: Option<&CancellationToken>,
) -> Result<()> {
    let spec =
        process::program_command(Path::new(script)).envs(crate::programs::identity_env(game));
    let mut options = RunOptions::default().log_file(log_file);
    if let Some(cancel) = cancel {
        options = options.cancel(cancel.clone());
    }
    let res = process::run(&spec, options).await?;
    if !res.success() {
        tracing::warn!("script {script} exited with {:?}", res.code);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{
        GameSettings, InstallPlatform, InstalledInfo, Runner, WineInstallation, WineKind,
    };

    fn proton_settings() -> GameSettings {
        GameSettings {
            wine_version: WineInstallation {
                name: "Proton-CachyOS-latest".into(),
                bin: "/usr/share/steam/compatibilitytools.d/proton-cachyos/proton".into(),
                kind: WineKind::Proton,
                ..Default::default()
            },
            wine_prefix: "/home/user/Games/Heroic/Prefixes/default/Shipwright".into(),
            ..Default::default()
        }
    }

    #[test]
    fn native_linux_appimage_log_omits_wine_and_proton_fields() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("recomp-shipwright.log");
        let game = GameInfo {
            app_name: "shipwright".into(),
            title: "Ship of Harkinian".into(),
            runner: Some(Runner::Recomp),
            is_linux_native: true,
            install: Some(InstalledInfo {
                install_path: "/home/user/Games/Irori/Recomp/shipwright".into(),
                executable: "SoH-Dewey-Delta.appimage".into(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        };
        let settings = proton_settings();

        write_log_header(&log_path, &game, &settings, None).unwrap();
        let text = std::fs::read_to_string(&log_path).unwrap();
        assert!(
            !text.contains("\nWine: "),
            "native Linux log must not emit Wine line:\n{text}"
        );
        assert!(
            !text.contains("\nPrefix: "),
            "native Linux log must not emit Prefix line:\n{text}"
        );
        assert!(
            !text.contains("\"wineVersion\""),
            "native Linux log must not emit wineVersion in Settings JSON:\n{text}"
        );
        assert!(
            !text.contains("Proton-CachyOS-latest"),
            "native Linux log must not mention global Proton build:\n{text}"
        );
    }

    #[test]
    fn appimage_with_windows_platform_or_explicit_no_wine_omits_wine_header() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("appimage.log");
        let game = GameInfo {
            app_name: "shipwright".into(),
            title: "Ship of Harkinian".into(),
            runner: Some(Runner::Sideload),
            install: Some(InstalledInfo {
                install_path: "/opt/soh".into(),
                executable: "SoH-Dewey-Delta.appimage".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        };
        let settings = proton_settings();

        write_log_header(&log_path, &game, &settings, None).unwrap();
        let text = std::fs::read_to_string(&log_path).unwrap();
        assert!(!text.contains("\nWine: "), "{text}");
        assert!(!text.contains("\"wineVersion\""), "{text}");

        // Explicit `uses_wine = Some(false)` (e.g. `environment.wine.is_none()`) also omits Wine.
        let win_game = GameInfo {
            app_name: "native_replacement".into(),
            title: "Jedi Academy".into(),
            runner: Some(Runner::Gog),
            install: Some(InstalledInfo {
                install_path: "/opt/jka".into(),
                executable: "jasp.exe".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        };
        write_log_header_with_wine(&log_path, &win_game, &settings, None, Some(false)).unwrap();
        let text = std::fs::read_to_string(&log_path).unwrap();
        assert!(!text.contains("\nWine: "), "{text}");
        assert!(!text.contains("\"wineVersion\""), "{text}");
    }

    #[test]
    fn wine_launch_emits_wine_prefix_and_settings_fields() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("wine-game.log");
        let game = GameInfo {
            app_name: "cyberpunk".into(),
            title: "Cyberpunk 2077".into(),
            runner: Some(Runner::Gog),
            install: Some(InstalledInfo {
                install_path: "/games/cp77".into(),
                executable: "bin/x64/Cyberpunk2077.exe".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        };
        let settings = proton_settings();

        write_log_header_with_wine(&log_path, &game, &settings, None, Some(true)).unwrap();
        let text = std::fs::read_to_string(&log_path).unwrap();
        assert!(text.contains("Wine: Proton-CachyOS-latest"), "{text}");
        assert!(
            text.contains("Prefix: /home/user/Games/Heroic/Prefixes/default/Shipwright"),
            "{text}"
        );
        assert!(text.contains("\"wineVersion\""), "{text}");
    }
}

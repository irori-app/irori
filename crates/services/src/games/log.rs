//! Game launch log file writing and pre/post-launch script helpers.

use std::path::Path;

use anyhow::Result;
use irori_core::process::{self, CancellationToken, RunOptions};
use irori_core::{GameInfo, util};

pub(crate) fn write_log_header(
    path: &Path,
    game: &GameInfo,
    settings: &irori_core::GameSettings,
    sandbox: Option<irori_core::SandboxSettings>,
) -> Result<()> {
    if path == Path::new(irori_core::platform::null_device()) {
        return Ok(());
    }
    let launcher_override = launcher_header_settings(game, settings);
    let settings = launcher_override.as_ref().unwrap_or(settings);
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
    if settings.wine_version.is_set() {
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
    header.push_str(&format!("Settings: {}\n\n", loggable_settings(settings)));
    std::fs::write(path, header)?;
    Ok(())
}

/// Resolves a third-party launcher's configured Wine build and prefix from
/// `launchers.json` so game logs report the actual launcher prefix instead of
/// the global default prefix.
fn launcher_header_settings(
    game: &GameInfo,
    settings: &irori_core::GameSettings,
) -> Option<irori_core::GameSettings> {
    if game.runner() != irori_core::Runner::Launchers {
        return None;
    }
    let (launcher_id, _) = game.app_name.split_once(':')?;
    let state_path = irori_core::Paths::get()
        .store_config_dir(&irori_core::Runner::Launchers)
        .join("launchers.json");
    let state: serde_json::Value = irori_core::json_store::read(&state_path).ok()??;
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
        && let Ok(wine) = serde_json::from_value::<irori_core::WineInstallation>(wine_val.clone())
        && wine.is_set()
    {
        effective.wine_version = wine;
    }
    Some(effective)
}

/// The settings for a game log, which the user may share: variables that
/// look like secrets lose their value.
fn loggable_settings<T: serde::Serialize>(settings: &T) -> String {
    let mut value = serde_json::to_value(settings).unwrap_or_default();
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

//! Flatpak MangoHud environment and filesystem pass-through helpers for
//! sandboxed emulator launches (`flatpak run ... <AppId>`).

use std::path::{Path, PathBuf};

pub(crate) fn is_flatpak_hud_var(key: &str) -> bool {
    key.starts_with("MANGOHUD") || key == "DISABLE_MANGOHUD"
}

pub(crate) fn is_mangohud_wrapper(wrapper: &[String]) -> bool {
    wrapper
        .first()
        .and_then(|bin| Path::new(bin).file_name())
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "mangohud")
}

/// Format a multi-line `MangoHud.conf` body for inline `MANGOHUD_CONFIG`
/// (`fps_value=30,60` -> `fps_value=30+60`).
pub(crate) fn format_inline_mangohud_config(conf: &str) -> String {
    conf.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.replace(',', "+"))
        .collect::<Vec<_>>()
        .join(",")
}

/// For `Origin::Flatpak` launches (`flatpak run ... <AppId>`), strip any outer
/// `mangohud` wrapper and inject `--filesystem=<mangohud_dir>:ro`,
/// `--unset-env=<K>`, and `--env=<K>=<V>` immediately after `"run"` and
/// strictly before the Flatpak App ID.
pub(crate) fn apply_hud_to_flatpak_launch(
    command: &mut irori_core::process::CommandSpec,
    env: &irori_core::LaunchEnvironment,
) -> Vec<Vec<String>> {
    let wrappers: Vec<Vec<String>> = env
        .wrappers
        .iter()
        .filter(|w| !is_mangohud_wrapper(w))
        .cloned()
        .collect();

    let is_flatpak = command
        .program
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "flatpak");
    let is_run = command
        .args
        .first()
        .and_then(|a| a.to_str())
        .is_some_and(|a| a == "run");
    if !is_flatpak || !is_run {
        return wrappers;
    }

    let mut injected: Vec<std::ffi::OsString> = Vec::new();
    let mut ro_dirs: Vec<PathBuf> = Vec::new();
    for key in ["MANGOHUD_CONFIGFILE", "MANGOHUD_PRESETSFILE"] {
        if let Some(file) = env.env.get(key)
            && let Some(dir) = Path::new(file)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            && !ro_dirs.iter().any(|existing| existing == dir)
        {
            ro_dirs.push(dir.to_path_buf());
            injected.push(format!("--filesystem={}:ro", dir.display()).into());
        }
    }
    if ro_dirs.is_empty() && env.env.get("MANGOHUD").is_some_and(|v| v == "1") {
        injected.push("--filesystem=xdg-config/MangoHud:ro".into());
    }
    for key in &env.env_remove {
        if is_flatpak_hud_var(key) {
            injected.push(format!("--unset-env={key}").into());
        }
    }
    for (key, val) in &env.env {
        if is_flatpak_hud_var(key) {
            let effective = if key == "MANGOHUD_CONFIG" && val.contains('\n') {
                format_inline_mangohud_config(val)
            } else {
                val.clone()
            };
            injected.push(format!("--env={key}={effective}").into());
        }
    }
    if !injected.is_empty() {
        command.args.splice(1..1, injected);
    }
    wrappers
}

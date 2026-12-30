//! Cross-platform HUD launch environment builder, Flatpak `run` injector,
//! gamescope `--mangoapp` coordination, and Steam launch-option snippets.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use irori_core::cmd_spec::CommandSpec;
use irori_settings_schema::{HudBackend, ResolvedHud};

use crate::env::HostEnv;

/// Resolve the user's MangoHud config file following MangoHud's precedence:
/// `MANGOHUD_CONFIGFILE` if set and non-empty, else
/// `$XDG_CONFIG_HOME/MangoHud/MangoHud.conf`, else
/// `$HOME/.config/MangoHud/MangoHud.conf`.
pub fn user_mangohud_config_path(host: &HostEnv) -> Option<PathBuf> {
    if let Some(file) = host
        .get("MANGOHUD_CONFIGFILE")
        .map(str::trim)
        .filter(|f| !f.is_empty())
    {
        return Some(PathBuf::from(file));
    }
    let config = host
        .get("XDG_CONFIG_HOME")
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            host.get("HOME")
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .map(|h| Path::new(h).join(".config"))
        })?;
    Some(config.join("MangoHud").join("MangoHud.conf"))
}

/// Parent directory of the user's MangoHud config file (used for read-only
/// sandbox and Flatpak mounts).
pub fn user_mangohud_config_dir(host: &HostEnv) -> Option<PathBuf> {
    user_mangohud_config_path(host)
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|p| !p.as_os_str().is_empty())
}

/// Inputs needed to compute HUD environment variables and wrapper integration.
#[derive(Debug, Clone)]
pub struct HudLaunchInput<'a> {
    pub backend: HudBackend,
    pub resolved: &'a ResolvedHud,
    pub config_file: Option<&'a Path>,
    pub presets_file: Option<&'a Path>,
    pub mangohud_dir: Option<&'a Path>,
    pub mangohud_bin_path: Option<&'a Path>,
    pub gamescope_enabled: bool,
    pub deck_game_mode: bool,
}

/// Resulting HUD mutations to apply to a launch environment and command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HudLaunchPlan {
    pub env_set: BTreeMap<String, String>,
    pub env_remove: Vec<String>,
    pub use_mangoapp: bool,
    pub opengl_wrapper: Option<Vec<String>>,
    pub sandbox_ro_binds: Vec<PathBuf>,
    /// True when MangoHud runs using the user's own config files rather than
    /// an Irori-managed profile.
    pub external_config: bool,
}

/// Apply HUD environment removals and overrides on top of assembled launch vars.
pub(crate) fn apply_hud_env(vars: &mut crate::env::EnvMap, hud_plan: &HudLaunchPlan) {
    for key in &hud_plan.env_remove {
        vars.remove(key);
    }
    crate::env::layer(vars, hud_plan.env_set.clone());
}

/// Build the pure HUD launch plan for Linux, macOS or Windows.
pub fn build_hud_launch_plan(input: &HudLaunchInput<'_>) -> HudLaunchPlan {
    let mut plan = HudLaunchPlan::default();

    if input.deck_game_mode
        || input.backend == HudBackend::Unsupported
        || matches!(input.resolved, ResolvedHud::Off)
    {
        return plan;
    }

    match (input.backend, input.resolved) {
        (HudBackend::MangoHud, ResolvedHud::Disabled) => {
            plan.env_set.insert("DISABLE_MANGOHUD".into(), "1".into());
            plan.env_set.insert("MANGOHUD".into(), "0".into());
            plan.env_remove.extend([
                "MANGOHUD_CONFIGFILE".into(),
                "MANGOHUD_PRESETSFILE".into(),
                "MANGOHUD_CONFIG".into(),
                "MANGOHUD_DLSYM".into(),
            ]);
        }
        (HudBackend::MetalHud, ResolvedHud::Disabled) => {
            plan.env_set.insert("MTL_HUD_ENABLED".into(), "0".into());
            plan.env_remove.push("MTL_HUD_ALIGNMENT".into());
        }
        (HudBackend::MangoHud, ResolvedHud::MangoHudProfile(profile)) => {
            configure_mangohud_active(
                &mut plan,
                input,
                profile.uses_opengl_wrapper(),
                profile.mangohud_dlsym,
                true,
            );
        }
        (HudBackend::MangoHud, ResolvedHud::MangoHudUserConfig) => {
            plan.external_config = true;
            configure_mangohud_active(&mut plan, input, true, true, false);
        }
        (HudBackend::MetalHud, ResolvedHud::MetalHud(metal)) => {
            plan.env_set.insert("MTL_HUD_ENABLED".into(), "1".into());
            plan.env_set.insert(
                "MTL_HUD_ALIGNMENT".into(),
                metal.alignment.as_env_value().into(),
            );
        }
        _ => {}
    }

    plan
}

fn configure_mangohud_active(
    plan: &mut HudLaunchPlan,
    input: &HudLaunchInput<'_>,
    use_opengl_wrapper: bool,
    mangohud_dlsym: bool,
    strip_mangohud_config: bool,
) {
    if input.gamescope_enabled {
        // Gamescope embeds MangoHud via `--mangoapp`; unset `MANGOHUD` so the
        // outer gamescope process does not render a second HUD.
        plan.use_mangoapp = true;
        plan.env_remove.extend([
            "MANGOHUD".into(),
            "MANGOHUD_DLSYM".into(),
            "DISABLE_MANGOHUD".into(),
        ]);
        if strip_mangohud_config {
            plan.env_remove.push("MANGOHUD_CONFIG".into());
        }
    } else {
        plan.env_set.insert("MANGOHUD".into(), "1".into());
        plan.env_remove.push("DISABLE_MANGOHUD".into());
        if strip_mangohud_config {
            plan.env_remove.push("MANGOHUD_CONFIG".into());
        }

        if use_opengl_wrapper && let Some(bin) = input.mangohud_bin_path {
            let bin_str = bin.to_string_lossy().into_owned();
            if mangohud_dlsym {
                plan.opengl_wrapper = Some(vec![bin_str, "--dlsym".into()]);
                plan.env_set.insert("MANGOHUD_DLSYM".into(), "1".into());
            } else {
                plan.opengl_wrapper = Some(vec![bin_str]);
                plan.env_set.insert("MANGOHUD_DLSYM".into(), "0".into());
            }
            if !bin.starts_with("/usr")
                && !bin.starts_with("/opt")
                && !plan.sandbox_ro_binds.iter().any(|p| p == bin)
            {
                plan.sandbox_ro_binds.push(bin.to_path_buf());
            }
        } else {
            plan.env_remove.push("MANGOHUD_DLSYM".into());
        }
    }

    if let Some(cfg) = input.config_file {
        plan.env_set.insert(
            "MANGOHUD_CONFIGFILE".into(),
            cfg.to_string_lossy().into_owned(),
        );
        plan.sandbox_ro_binds.push(cfg.to_path_buf());
    }
    if let Some(presets) = input.presets_file {
        plan.env_set.insert(
            "MANGOHUD_PRESETSFILE".into(),
            presets.to_string_lossy().into_owned(),
        );
        if !plan.sandbox_ro_binds.iter().any(|p| p == presets) {
            plan.sandbox_ro_binds.push(presets.to_path_buf());
        }
    }
    if let Some(dir) = input.mangohud_dir
        && !plan.sandbox_ro_binds.iter().any(|p| p == dir)
    {
        plan.sandbox_ro_binds.push(dir.to_path_buf());
    }
}

/// Inject `--filesystem`, `--env` and `--unset-env` flags immediately after
/// `flatpak run` and strictly before the Flatpak App ID. Returns `true` when
/// `spec` was a `flatpak run` command and was updated.
pub fn apply_hud_to_flatpak_command(
    spec: &mut CommandSpec,
    plan: &HudLaunchPlan,
    mangohud_dir: Option<&Path>,
) -> bool {
    let is_flatpak = spec
        .program
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "flatpak");
    let is_run = spec
        .args
        .first()
        .and_then(|a| a.to_str())
        .is_some_and(|a| a == "run");
    if !is_flatpak || !is_run {
        return false;
    }

    let mut injected: Vec<OsString> = Vec::new();
    let needs_dir = plan.env_set.contains_key("MANGOHUD_CONFIGFILE")
        || plan.env_set.contains_key("MANGOHUD_PRESETSFILE")
        || !plan.sandbox_ro_binds.is_empty();
    if needs_dir && let Some(dir) = mangohud_dir {
        injected.push(format!("--filesystem={}:ro", dir.display()).into());
    } else if plan.external_config {
        injected.push("--filesystem=xdg-config/MangoHud:ro".into());
    }
    for key in &plan.env_remove {
        injected.push(format!("--unset-env={key}").into());
    }
    for (key, value) in &plan.env_set {
        let effective_val = if key == "MANGOHUD_CONFIG" && value.contains('\n') {
            format_mangohud_inline_config(value)
        } else {
            value.clone()
        };
        injected.push(format!("--env={key}={effective_val}").into());
    }

    if injected.is_empty() {
        return false;
    }

    spec.args.splice(1..1, injected);
    true
}

/// Convert a multi-line `MangoHud.conf` body into an inline `MANGOHUD_CONFIG`
/// string, replacing commas inside multi-value options (e.g. `fps_value=30,60`)
/// with `+` (`fps_value=30+60`).
pub fn format_mangohud_inline_config(conf: &str) -> String {
    conf.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.replace(',', "+"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Build a copy-ready Steam Launch Options snippet (`... %command%`) for games
/// started via `steam://rungameid/<id>`.
///
/// On Linux, wraps `%command%` with `mangohud --dlsym` (or `MANGOHUD_DLSYM=0
/// ... mangohud` when dlsym is disabled) whenever the `mangohud` wrapper binary
/// is available and the OpenGL wrapper is enabled so OpenGL, Vulkan, DXVK and
/// VKD3D games all display the HUD. Falls back to `MANGOHUD=1` when only the
/// Vulkan implicit layer is installed or the OpenGL wrapper is opted out.
pub fn steam_launch_snippet(
    backend: HudBackend,
    resolved: &ResolvedHud,
    conf_path: &Path,
    presets_path: &Path,
    has_mangohud_bin: bool,
) -> Option<String> {
    match (backend, resolved) {
        (HudBackend::MangoHud, ResolvedHud::MangoHudProfile(profile)) => {
            if has_mangohud_bin && profile.uses_opengl_wrapper() {
                if profile.mangohud_dlsym {
                    Some(format!(
                        "MANGOHUD_CONFIGFILE=\"{}\" MANGOHUD_PRESETSFILE=\"{}\" mangohud --dlsym %command%",
                        conf_path.display(),
                        presets_path.display()
                    ))
                } else {
                    Some(format!(
                        "MANGOHUD_DLSYM=0 MANGOHUD_CONFIGFILE=\"{}\" MANGOHUD_PRESETSFILE=\"{}\" mangohud %command%",
                        conf_path.display(),
                        presets_path.display()
                    ))
                }
            } else {
                Some(format!(
                    "MANGOHUD=1 MANGOHUD_CONFIGFILE=\"{}\" MANGOHUD_PRESETSFILE=\"{}\" %command%",
                    conf_path.display(),
                    presets_path.display()
                ))
            }
        }
        (HudBackend::MangoHud, ResolvedHud::MangoHudUserConfig) => {
            if has_mangohud_bin {
                Some("mangohud --dlsym %command%".into())
            } else {
                Some("MANGOHUD=1 %command%".into())
            }
        }
        (HudBackend::MangoHud, ResolvedHud::Disabled) => {
            Some("DISABLE_MANGOHUD=1 MANGOHUD=0 %command%".into())
        }
        (HudBackend::MetalHud, ResolvedHud::MetalHud(metal)) => Some(format!(
            "MTL_HUD_ENABLED=1 MTL_HUD_ALIGNMENT={} %command%",
            metal.alignment.as_env_value()
        )),
        (HudBackend::MetalHud, ResolvedHud::Disabled) => Some("MTL_HUD_ENABLED=0 %command%".into()),
        _ => None,
    }
}

/// Strip HUD environment variables (`MANGOHUD*`, `DISABLE_MANGOHUD`, `MTL_HUD_*`)
/// from companion `in_prefix` tool environments.
pub fn strip_hud_env_vars(env: &mut BTreeMap<String, String>) {
    env.retain(|k, _| {
        !k.starts_with("MANGOHUD") && !k.starts_with("MTL_HUD_") && k != "DISABLE_MANGOHUD"
    });
}

/// Apply HUD environment removals and overrides on top of an arbitrary
/// [`CommandSpec`], reconciling any pre-existing variables and removals.
pub fn apply_hud_plan_to_spec(spec: &mut CommandSpec, plan: &HudLaunchPlan) {
    for key in &plan.env_remove {
        spec.env.remove(key);
        if !spec.env_remove.iter().any(|existing| existing == key) {
            spec.env_remove.push(key.clone());
        }
    }
    for (key, value) in &plan.env_set {
        spec.env.insert(key.clone(), value.clone());
        spec.env_remove.retain(|existing| existing != key);
    }
}

#[cfg(test)]
mod tests;

//! MAKO Renderer + MangoHud + vkBasalt conflict detection and resolution.

use irori_settings_schema::GameSettings;

use crate::MangoUse;
use crate::env::HostEnv;
use crate::hud;

/// Whether MAKO Renderer, MangoHud, and vkBasalt Shaders are all active for
/// this launch. MAKO Renderer exits with code 2 when both MangoHud and
/// vkBasalt are enabled simultaneously.
pub(crate) fn has_mako_mangohud_vkbasalt_conflict(
    settings: &GameSettings,
    mango: MangoUse,
    hud_plan: &hud::launch_env::HudLaunchPlan,
    host: &HostEnv,
) -> bool {
    if settings.lsfg.active_layer() != Some(irori_settings_schema::FrameGenLayer::Mako) {
        return false;
    }

    let hud_disabled = hud_plan.env_set.contains_key("DISABLE_MANGOHUD")
        || hud_plan
            .env_set
            .get("MANGOHUD")
            .is_some_and(|v| v.trim() == "0");
    let user_mangohud = settings
        .environment_options
        .iter()
        .rev()
        .find(|v| v.key.trim() == "MANGOHUD")
        .map(|v| v.value.trim());
    let mangohud_active = mango.loads
        || hud_plan.use_mangoapp
        || hud_plan.opengl_wrapper.is_some()
        || hud_plan
            .env_set
            .get("MANGOHUD")
            .is_some_and(|v| v.trim() == "1")
        || (!hud_disabled
            && match user_mangohud {
                Some(v) => v == "1",
                None => host.get("MANGOHUD").is_some_and(|v| v.trim() == "1"),
            });
    if !mangohud_active {
        return false;
    }

    let is_enabled = |val: &str| {
        let v = val.trim();
        !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")
    };
    let user_vkbasalt = settings
        .environment_options
        .iter()
        .rev()
        .find(|v| v.key.trim() == "ENABLE_VKBASALT")
        .map(|v| v.value.as_str());
    match user_vkbasalt {
        Some(v) => is_enabled(v),
        None => {
            settings.vkbasalt.is_active() || host.get("ENABLE_VKBASALT").is_some_and(is_enabled)
        }
    }
}

/// Detect and resolve the MAKO + MangoHud + vkBasalt conflict by disabling
/// vkBasalt for this launch: strips `ENABLE_VKBASALT` / `VKBASALT_CONFIG_FILE`
/// from `settings.environment_options` and adds them to `hud_plan.env_remove`.
pub(crate) fn resolve_mako_vkbasalt_conflict(
    settings: &mut GameSettings,
    mango: MangoUse,
    hud_plan: &mut hud::launch_env::HudLaunchPlan,
    host: &HostEnv,
) -> bool {
    if !has_mako_mangohud_vkbasalt_conflict(settings, mango, hud_plan, host) {
        return false;
    }
    settings.environment_options.retain(|v| {
        let key = v.key.trim();
        key != "ENABLE_VKBASALT" && key != "VKBASALT_CONFIG_FILE"
    });
    for key in ["ENABLE_VKBASALT", "VKBASALT_CONFIG_FILE"] {
        if !hud_plan.env_remove.iter().any(|k| k == key) {
            hud_plan.env_remove.push(key.into());
        }
    }
    true
}

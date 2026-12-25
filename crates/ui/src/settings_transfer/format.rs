//! Human-readable formatting for per-game setting keys and JSON values in
//! import and copy preview dialogs.

use serde_json::Value;

use crate::i18n::t;

/// Maximum characters shown for a single formatted value in the preview table.
const MAX_VALUE_CHARS: usize = 48;

/// Human-readable localized label for a `GameSettings` JSON key.
pub fn setting_key_label(key: &str) -> String {
    match key {
        "wineVersion" => t("ui.settings_transfer.key.wine_version").into(),
        "winePrefix" => t("ui.settings_transfer.key.wine_prefix").into(),
        "wineCrossoverBottle" => t("ui.settings_transfer.key.crossover_bottle").into(),
        "iroriPrefixProfile" => t("ui.settings_transfer.key.prefix_profile").into(),
        "targetExe" => t("ui.settings_transfer.key.target_exe").into(),
        "launcherArgs" => t("ui.settings_transfer.key.launch_args").into(),
        "enviromentOptions" => t("ui.settings_transfer.key.env_vars").into(),
        "wrapperOptions" => t("ui.settings_transfer.key.wrappers").into(),
        "iroriDllOverrides" => t("ui.settings_transfer.key.dll_overrides").into(),
        "iroriAutoProxyDlls" => t("ui.settings_transfer.key.auto_proxy_dlls").into(),
        "enableEsync" => "Esync".into(),
        "enableFsync" => "Fsync".into(),
        "enableMsync" => "Msync".into(),
        "iroriNtsync" => "NTSync".into(),
        "enableWineWayland" => "Wine Wayland".into(),
        "enableHDR" => "HDR".into(),
        "iroriWineDpi" => t("ui.settings_transfer.key.wine_dpi").into(),
        "enableFSR" => "Wine FSR".into(),
        "maxSharpness" => t("ui.settings_transfer.key.fsr_sharpness").into(),
        "enableWoW64" => "WoW64".into(),
        "disableUMU" => t("ui.settings_transfer.key.disable_umu").into(),
        "iroriProtonPreferSdl" => t("ui.settings_transfer.key.proton_prefer_sdl").into(),
        "autoInstallDxvk" => t("ui.settings_transfer.key.auto_install_dxvk").into(),
        "autoInstallVkd3d" => t("ui.settings_transfer.key.auto_install_vkd3d").into(),
        "autoInstallDxvkNvapi" => t("ui.settings_transfer.key.auto_install_nvapi").into(),
        "iroriDxvkVersion" => t("ui.settings_transfer.key.dxvk_version").into(),
        "iroriVkd3dVersion" => t("ui.settings_transfer.key.vkd3d_version").into(),
        "iroriDescriptorHeap" => t("ui.settings_transfer.key.descriptor_heap").into(),
        "battlEyeRuntime" => t("ui.settings_transfer.key.battleye_runtime").into(),
        "eacRuntime" => t("ui.settings_transfer.key.eac_runtime").into(),
        "gamescope" => "Gamescope".into(),
        "useGameMode" => "GameMode".into(),
        "showMangohud" => "MangoHud".into(),
        "iroriMangohudHidden" => t("ui.settings_transfer.key.mangohud_hidden").into(),
        "showFps" => t("ui.settings_transfer.key.show_fps").into(),
        "enableDXVKFpsLimit" => t("ui.settings_transfer.key.fps_limit").into(),
        "DXVKFpsCap" => t("ui.settings_transfer.key.fps_cap").into(),
        "iroriFpsLimiter" => t("ui.settings_transfer.key.fps_limiter").into(),
        "iroriFpsLimitMethod" => t("ui.settings_transfer.key.fps_limit_method").into(),
        "iroriVsync" => "VSync".into(),
        "iroriGameHud" => t("ui.settings_transfer.key.game_hud").into(),
        "iroriShaderCacheSize" => t("ui.settings_transfer.key.shader_cache_size").into(),
        "nvidiaPrime" => "NVIDIA Prime".into(),
        "iroriGpu" => "GPU".into(),
        "iroriWindowsGpu" => t("ui.settings_transfer.key.windows_gpu").into(),
        "iroriHideGpu" => t("ui.settings_transfer.key.hide_gpu").into(),
        "iroriAmdAntiLag" => "AMD Anti-Lag".into(),
        "iroriMesaGlthread" => t("ui.settings_transfer.key.mesa_glthread").into(),
        "iroriDlssUpgrade" => t("ui.settings_transfer.key.dlss_upgrade").into(),
        "iroriDlssIndicator" => t("ui.settings_transfer.key.dlss_indicator").into(),
        "iroriFsr4Upgrade" => t("ui.settings_transfer.key.fsr4_upgrade").into(),
        "iroriFsr4Rdna3Upgrade" => t("ui.settings_transfer.key.fsr4_rdna3_upgrade").into(),
        "iroriXessUpgrade" => t("ui.settings_transfer.key.xess_upgrade").into(),
        "iroriNvidiaReflex" => "NVIDIA Reflex".into(),
        "iroriSmoothMotion" => "Smooth Motion".into(),
        "iroriSmoothMotionGraphicsQueue" => {
            t("ui.settings_transfer.key.smooth_motion_queue").into()
        }
        "iroriLsfg" => "Lossless Scaling".into(),
        "iroriAfmf" => "AMD Fluid Motion Frames".into(),
        "iroriVkBasalt" => "vkBasalt".into(),
        "iroriOptiscaler" => "OptiScaler".into(),
        "iroriSandbox" => t("ui.settings_transfer.key.sandbox").into(),
        "iroriLaunchPrograms" => t("ui.settings_transfer.key.launch_programs").into(),
        "beforeLaunchScriptPath" => t("ui.settings_transfer.key.before_launch_script").into(),
        "iroriBeforeLaunchScriptAlongside" => t("ui.settings_transfer.key.script_alongside").into(),
        "afterLaunchScriptPath" => t("ui.settings_transfer.key.after_launch_script").into(),
        "iroriControllerProfile" => t("ui.settings_transfer.key.controller_profile").into(),
        "iroriRetinaMode" => t("ui.settings_transfer.key.retina_mode").into(),
        "iroriRosetta" => "Rosetta".into(),
        "iroriMetalFxDlss" => "MetalFX DLSS".into(),
        "iroriUseDxmt" => t("ui.settings_transfer.key.use_dxmt").into(),
        "iroriDxmtVersion" => t("ui.settings_transfer.key.dxmt_version").into(),
        "iroriEngine" => t("ui.settings_transfer.key.emulator").into(),
        "iroriEngineVersion" => t("ui.settings_transfer.key.emulator_version").into(),
        "iroriEngineOptions" => t("ui.settings_transfer.key.emulator_options").into(),
        "iroriEngineOwnSettings" => t("ui.settings_transfer.key.emulator_own_settings").into(),
        "iroriExoUseNativeScript" => t("ui.settings_transfer.key.exo_native_script").into(),
        "savesPath" => t("ui.settings_transfer.key.saves_path").into(),
        "autoSyncSaves" => t("ui.settings_transfer.key.auto_sync_saves").into(),
        "iroriLudusaviAutoBackup" => t("ui.settings_transfer.key.auto_backup_saves").into(),
        "iroriLudusaviInterval" => t("ui.settings_transfer.key.save_backup_interval").into(),
        "offlineMode" => t("ui.settings_transfer.key.offline_mode").into(),
        "verboseLogs" => t("ui.settings_transfer.key.verbose_logs").into(),
        "preferSystemLibs" => t("ui.settings_transfer.key.prefer_system_libs").into(),
        "steamRuntime" => "Steam Runtime".into(),
        "language" => t("ui.settings_transfer.key.language").into(),
        "ignoreGameUpdates" => t("ui.settings_transfer.key.ignore_updates").into(),
        "iroriDiscordPresence" => t("ui.settings_transfer.key.discord_presence").into(),
        "iroriInSunshine" => t("ui.settings_transfer.key.in_sunshine").into(),
        "iroriSteamOverlay" => t("ui.settings_transfer.key.steam_overlay").into(),
        "iroriReplay" => t("ui.settings_transfer.key.instant_replay").into(),
        other => camel_to_words(other),
    }
}

/// Format a JSON setting value for compact display in a diff row.
pub fn format_setting_value(
    value: &Value,
    on_label: &str,
    off_label: &str,
    empty_label: &str,
) -> String {
    match value {
        Value::Null => empty_label.to_string(),
        Value::Bool(true) => on_label.to_string(),
        Value::Bool(false) => off_label.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                empty_label.to_string()
            } else {
                truncate_chars(trimmed, MAX_VALUE_CHARS)
            }
        }
        Value::Array(items) => format_array(items, empty_label),
        Value::Object(map) => format_object(map, on_label, off_label, empty_label),
    }
}

fn format_array(items: &[Value], empty_label: &str) -> String {
    if items.is_empty() {
        return empty_label.to_string();
    }
    let parts: Vec<String> = items
        .iter()
        .take(3)
        .map(|item| match item {
            Value::String(s) => s.clone(),
            Value::Object(m) => {
                if let (Some(k), Some(v)) = (
                    m.get("key").and_then(Value::as_str),
                    m.get("value").and_then(Value::as_str),
                ) {
                    format!("{k}={v}")
                } else if let (Some(dll), Some(mode)) = (
                    m.get("dll").and_then(Value::as_str),
                    m.get("mode").and_then(Value::as_str),
                ) {
                    format!("{dll}={mode}")
                } else if let Some(exe) = m.get("exe").and_then(Value::as_str) {
                    exe.to_string()
                } else if let Some(name) = m.get("name").and_then(Value::as_str) {
                    name.to_string()
                } else {
                    compact_json(item)
                }
            }
            _ => compact_json(item),
        })
        .collect();
    let mut joined = parts.join(", ");
    if items.len() > 3 {
        joined.push_str(&format!(" (+{})", items.len() - 3));
    }
    truncate_chars(&joined, MAX_VALUE_CHARS)
}

fn format_object(
    map: &serde_json::Map<String, Value>,
    on_label: &str,
    off_label: &str,
    empty_label: &str,
) -> String {
    if map.is_empty() {
        return empty_label.to_string();
    }
    // WineInstallation: prefer human-readable `name`, fall back to `bin`.
    if let Some(name) = map
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return truncate_chars(name, MAX_VALUE_CHARS);
    }
    if let Some(bin) = map
        .get("bin")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return truncate_chars(bin, MAX_VALUE_CHARS);
    }
    // GamescopeSettings / toggleable sub-objects with `iroriEnabled` or `enabled`.
    if let Some(enabled) = map
        .get("iroriEnabled")
        .or_else(|| map.get("enabled"))
        .and_then(Value::as_bool)
    {
        if !enabled {
            return off_label.to_string();
        }
        let mut details = Vec::new();
        if let (Some(w), Some(h)) = (
            map.get("gameWidth")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty()),
            map.get("gameHeight")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty()),
        ) {
            details.push(format!("{w}x{h}"));
        }
        if let Some(fps) = map
            .get("fpsLimiter")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            details.push(format!("{fps} FPS"));
        }
        if details.is_empty() {
            return on_label.to_string();
        }
        return truncate_chars(
            &format!("{on_label} ({})", details.join(", ")),
            MAX_VALUE_CHARS,
        );
    }
    // SandboxSettings: `noNetwork` / `noHome`.
    if map.contains_key("noNetwork") && map.contains_key("noHome") {
        let mut flags = Vec::new();
        if map.get("noNetwork").and_then(Value::as_bool) == Some(true) {
            flags.push(t("ui.settings_transfer.sandbox_no_network").to_string());
        }
        if map.get("noHome").and_then(Value::as_bool) == Some(true) {
            flags.push(t("ui.settings_transfer.sandbox_no_home").to_string());
        }
        return if flags.is_empty() {
            off_label.to_string()
        } else {
            flags.join(", ")
        };
    }
    truncate_chars(&compact_json(&Value::Object(map.clone())), MAX_VALUE_CHARS)
}

fn compact_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn camel_to_words(key: &str) -> String {
    let stripped = key
        .strip_prefix("irori")
        .filter(|rest| rest.starts_with(char::is_uppercase))
        .unwrap_or(key);
    let mut out = String::with_capacity(stripped.len() + 6);
    for (ix, ch) in stripped.chars().enumerate() {
        if ix == 0 {
            for upper in ch.to_uppercase() {
                out.push(upper);
            }
        } else if ch.is_uppercase() {
            out.push(' ');
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formats_known_and_unknown_keys() {
        crate::i18n::register(crate::i18n::CATALOGS);
        assert_eq!(setting_key_label("launcherArgs"), "Launch arguments");
        assert_eq!(setting_key_label("iroriDllOverrides"), "DLL overrides");
        assert_eq!(setting_key_label("iroriFutureFlag"), "Future flag");
    }

    #[test]
    fn formats_values_compactly() {
        crate::i18n::register(crate::i18n::CATALOGS);
        assert_eq!(
            format_setting_value(&json!(true), "On", "Off", "Empty"),
            "On"
        );
        assert_eq!(
            format_setting_value(&json!(false), "On", "Off", "Empty"),
            "Off"
        );
        assert_eq!(
            format_setting_value(&json!(""), "On", "Off", "Empty"),
            "Empty"
        );
        assert_eq!(
            format_setting_value(
                &json!({"name": "GE-Proton9-20", "bin": "/opt/proton"}),
                "On",
                "Off",
                "Empty"
            ),
            "GE-Proton9-20"
        );
        assert_eq!(
            format_setting_value(
                &json!([{"key": "MANGOHUD", "value": "1"}]),
                "On",
                "Off",
                "Empty"
            ),
            "MANGOHUD=1"
        );
        assert_eq!(
            format_setting_value(
                &json!({"iroriEnabled": true, "gameWidth": "1920", "gameHeight": "1080"}),
                "On",
                "Off",
                "Empty"
            ),
            "On (1920x1080)"
        );
        assert_eq!(
            format_setting_value(
                &json!({"noNetwork": true, "noHome": true}),
                "On",
                "Off",
                "Empty"
            ),
            "no network, no home"
        );
    }
}

//! Human-readable formatting for per-game setting keys and JSON values in
//! import and copy preview dialogs.

use serde_json::Value;

use irori_ui::i18n::t;

/// Maximum characters shown for a single formatted value in the preview table.
const MAX_VALUE_CHARS: usize = 48;

pub fn setting_key_label(key: &str) -> String {
    macro_rules! kmap {
        ($($k:literal => $kind:ident($v:literal)),+ $(,)?) => {
            match key { $($k => kmap!(@v $kind $v),)+ other => camel_to_words(other) }
        };
        (@v t $k:literal) => { t($k).into() };
        (@v s $v:literal) => { $v.into() };
    }
    kmap!(
        "wineVersion" => t("ui.settings_transfer.key.wine_version"), "winePrefix" => t("ui.settings_transfer.key.wine_prefix"),
        "wineCrossoverBottle" => t("ui.settings_transfer.key.crossover_bottle"), "iroriPrefixProfile" => t("ui.settings_transfer.key.prefix_profile"),
        "targetExe" => t("ui.settings_transfer.key.target_exe"), "launcherArgs" => t("ui.settings_transfer.key.launch_args"),
        "enviromentOptions" => t("ui.settings_transfer.key.env_vars"), "wrapperOptions" => t("ui.settings_transfer.key.wrappers"),
        "iroriDllOverrides" => t("ui.settings_transfer.key.dll_overrides"), "iroriAutoProxyDlls" => t("ui.settings_transfer.key.auto_proxy_dlls"),
        "enableEsync" => s("Esync"), "enableFsync" => s("Fsync"), "enableMsync" => s("Msync"),
        "iroriNtsync" => s("NTSync"), "enableWineWayland" => s("Wine Wayland"), "enableHDR" => s("HDR"),
        "iroriWineDpi" => t("ui.settings_transfer.key.wine_dpi"), "enableFSR" => s("Wine FSR"),
        "maxSharpness" => t("ui.settings_transfer.key.fsr_sharpness"), "enableWoW64" => s("WoW64"),
        "disableUMU" => t("ui.settings_transfer.key.disable_umu"), "iroriProtonPreferSdl" => t("ui.settings_transfer.key.proton_prefer_sdl"),
        "autoInstallDxvk" => t("ui.settings_transfer.key.auto_install_dxvk"), "autoInstallVkd3d" => t("ui.settings_transfer.key.auto_install_vkd3d"),
        "autoInstallDxvkNvapi" => t("ui.settings_transfer.key.auto_install_nvapi"), "iroriDxvkVersion" => t("ui.settings_transfer.key.dxvk_version"),
        "iroriVkd3dVersion" => t("ui.settings_transfer.key.vkd3d_version"), "iroriDescriptorHeap" => t("ui.settings_transfer.key.descriptor_heap"),
        "battlEyeRuntime" => t("ui.settings_transfer.key.battleye_runtime"), "eacRuntime" => t("ui.settings_transfer.key.eac_runtime"),
        "gamescope" => s("Gamescope"), "useGameMode" => s("GameMode"), "showMangohud" => s("MangoHud"),
        "iroriMangohudHidden" => t("ui.settings_transfer.key.mangohud_hidden"), "showFps" => t("ui.settings_transfer.key.show_fps"),
        "enableDXVKFpsLimit" => t("ui.settings_transfer.key.fps_limit"), "DXVKFpsCap" => t("ui.settings_transfer.key.fps_cap"),
        "iroriFpsLimiter" => t("ui.settings_transfer.key.fps_limiter"), "iroriFpsLimitMethod" => t("ui.settings_transfer.key.fps_limit_method"),
        "iroriVsync" => s("VSync"), "iroriGameHud" => t("ui.settings_transfer.key.game_hud"),
        "iroriShaderCacheSize" => t("ui.settings_transfer.key.shader_cache_size"), "nvidiaPrime" => s("NVIDIA Prime"), "iroriGpu" => s("GPU"),
        "iroriWindowsGpu" => t("ui.settings_transfer.key.windows_gpu"), "iroriHideGpu" => t("ui.settings_transfer.key.hide_gpu"),
        "iroriAmdAntiLag" => s("AMD Anti-Lag"), "iroriMesaGlthread" => t("ui.settings_transfer.key.mesa_glthread"),
        "iroriDlssUpgrade" => t("ui.settings_transfer.key.dlss_upgrade"), "iroriDlssIndicator" => t("ui.settings_transfer.key.dlss_indicator"),
        "iroriFsr4Upgrade" => t("ui.settings_transfer.key.fsr4_upgrade"), "iroriFsr4Rdna3Upgrade" => t("ui.settings_transfer.key.fsr4_rdna3_upgrade"),
        "iroriXessUpgrade" => t("ui.settings_transfer.key.xess_upgrade"), "iroriNvidiaReflex" => s("NVIDIA Reflex"), "iroriSmoothMotion" => s("Smooth Motion"),
        "iroriSmoothMotionGraphicsQueue" => t("ui.settings_transfer.key.smooth_motion_queue"),
        "iroriLsfg" => s("Lossless Scaling"), "iroriAfmf" => s("AMD Fluid Motion Frames"),
        "iroriVkBasalt" => s("vkBasalt"), "iroriOptiscaler" => s("OptiScaler"),
        "iroriSandbox" => t("ui.settings_transfer.key.sandbox"), "iroriLaunchPrograms" => t("ui.settings_transfer.key.launch_programs"),
        "beforeLaunchScriptPath" => t("ui.settings_transfer.key.before_launch_script"), "iroriBeforeLaunchScriptAlongside" => t("ui.settings_transfer.key.script_alongside"),
        "afterLaunchScriptPath" => t("ui.settings_transfer.key.after_launch_script"), "iroriControllerProfile" => t("ui.settings_transfer.key.controller_profile"),
        "iroriRetinaMode" => t("ui.settings_transfer.key.retina_mode"), "iroriRosetta" => s("Rosetta"), "iroriMetalFxDlss" => s("MetalFX DLSS"),
        "iroriUseDxmt" => t("ui.settings_transfer.key.use_dxmt"), "iroriDxmtVersion" => t("ui.settings_transfer.key.dxmt_version"),
        "iroriEngine" => t("ui.settings_transfer.key.emulator"), "iroriEngineVersion" => t("ui.settings_transfer.key.emulator_version"),
        "iroriEngineOptions" => t("ui.settings_transfer.key.emulator_options"), "iroriEngineOwnSettings" => t("ui.settings_transfer.key.emulator_own_settings"),
        "iroriExoUseNativeScript" => t("ui.settings_transfer.key.exo_native_script"), "savesPath" => t("ui.settings_transfer.key.saves_path"),
        "autoSyncSaves" => t("ui.settings_transfer.key.auto_sync_saves"), "iroriLudusaviAutoBackup" => t("ui.settings_transfer.key.auto_backup_saves"),
        "iroriLudusaviInterval" => t("ui.settings_transfer.key.save_backup_interval"), "offlineMode" => t("ui.settings_transfer.key.offline_mode"),
        "verboseLogs" => t("ui.settings_transfer.key.verbose_logs"), "preferSystemLibs" => t("ui.settings_transfer.key.prefer_system_libs"),
        "steamRuntime" => s("Steam Runtime"), "language" => t("ui.settings_transfer.key.language"),
        "ignoreGameUpdates" => t("ui.settings_transfer.key.ignore_updates"), "iroriDiscordPresence" => t("ui.settings_transfer.key.discord_presence"),
        "iroriInSunshine" => t("ui.settings_transfer.key.in_sunshine"), "iroriSteamOverlay" => t("ui.settings_transfer.key.steam_overlay"),
        "iroriReplay" => t("ui.settings_transfer.key.instant_replay"),
    )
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

fn nonempty_str<'a>(map: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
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
                let s = |k| m.get(k).and_then(Value::as_str);
                if let (Some(k), Some(v)) = (s("key"), s("value")) {
                    format!("{k}={v}")
                } else if let (Some(dll), Some(mode)) = (s("dll"), s("mode")) {
                    format!("{dll}={mode}")
                } else if let Some(v) = s("exe").or_else(|| s("name")) {
                    v.to_string()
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
    if let Some(v) = nonempty_str(map, "name").or_else(|| nonempty_str(map, "bin")) {
        return truncate_chars(v, MAX_VALUE_CHARS);
    }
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
            nonempty_str(map, "gameWidth"),
            nonempty_str(map, "gameHeight"),
        ) {
            details.push(format!("{w}x{h}"));
        }
        if let Some(fps) = nonempty_str(map, "fpsLimiter") {
            details.push(format!("{fps} FPS"));
        }
        return if details.is_empty() {
            on_label.to_string()
        } else {
            truncate_chars(
                &format!("{on_label} ({})", details.join(", ")),
                MAX_VALUE_CHARS,
            )
        };
    }
    if map.contains_key("noNetwork") && map.contains_key("noHome") {
        let flags: Vec<_> = [
            ("noNetwork", "ui.settings_transfer.sandbox_no_network"),
            ("noHome", "ui.settings_transfer.sandbox_no_home"),
        ]
        .into_iter()
        .filter(|(k, _)| map.get(*k).and_then(Value::as_bool) == Some(true))
        .map(|(_, key)| t(key).to_string())
        .collect();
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
#[path = "format_tests.rs"]
mod tests;

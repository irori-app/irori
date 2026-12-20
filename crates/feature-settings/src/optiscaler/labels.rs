//! Localized option lists and status copy helpers for [`OptiscalerPanel`].

use super::*;

pub(super) fn proxy_items() -> Vec<ChoiceItem> {
    ProxyDll::ALL
        .iter()
        .map(|dll| {
            let name = SharedString::new_static(dll.file_name());
            ChoiceItem::new(name.clone(), name)
        })
        .collect()
}

pub(super) fn channel_label(ch: OptiscalerChannel) -> SharedString {
    match ch {
        OptiscalerChannel::Stable => t("settings.optiscaler.channel.stable"),
        OptiscalerChannel::Nightly => t("settings.optiscaler.channel.nightly"),
    }
}

pub(super) fn upscaler_label(choice: UpscalerChoice) -> SharedString {
    match choice {
        UpscalerChoice::Auto => t("settings.optiscaler.upscaler.auto"),
        UpscalerChoice::Xess => t("settings.optiscaler.upscaler.xess"),
        UpscalerChoice::Fsr21 => t("settings.optiscaler.upscaler.fsr21"),
        UpscalerChoice::Fsr22 => t("settings.optiscaler.upscaler.fsr22"),
        UpscalerChoice::Fsr31 => t("settings.optiscaler.upscaler.fsr31"),
        UpscalerChoice::Dlss => t("settings.optiscaler.upscaler.dlss"),
    }
}

pub(super) fn fg_input_label(choice: FgInput) -> SharedString {
    match choice {
        FgInput::Auto => t("settings.optiscaler.fg.auto"),
        FgInput::NoFg => t("settings.optiscaler.fg.nofg"),
        FgInput::Dlssg => t("settings.optiscaler.fg.dlssg"),
        FgInput::NvngxFg => SharedString::new_static("NvngxFG"),
        FgInput::FsrFg => t("settings.optiscaler.fg.fsrfg"),
        FgInput::XeFg => t("settings.optiscaler.fg.xefg"),
        FgInput::Nukems => t("settings.optiscaler.fg.nukems"),
    }
}

pub(super) fn anr_max_gen_multiplier(max_generated: u8) -> u8 {
    let generated = if max_generated == 0 {
        5
    } else {
        max_generated.clamp(1, 5)
    };
    generated + 1
}

pub(crate) fn fg_output_display(choice: FgOutput) -> SharedString {
    match choice {
        FgOutput::Auto => t("settings.optiscaler.fg.auto"),
        FgOutput::NoFg => t("settings.optiscaler.fg.nofg"),
        FgOutput::OptiFg => t("settings.optiscaler.fg.optifg"),
        FgOutput::FsrFg => t("settings.optiscaler.fg.fsrfg"),
        FgOutput::Nukems => t("settings.optiscaler.fg.nukems"),
    }
}

pub(super) fn fsr4_mode_label(mode: Fsr4GpuMode) -> SharedString {
    match mode {
        Fsr4GpuMode::Auto => t("settings.optiscaler.tri.auto"),
        Fsr4GpuMode::Fp8 => SharedString::new_static("FP8"),
        Fsr4GpuMode::Int8 => SharedString::new_static("INT8"),
        Fsr4GpuMode::Int8Lite => t("settings.optiscaler.fsr4_mode.lite"),
    }
}

pub(super) fn low_latency_label(output: LowLatencyOutput) -> SharedString {
    match output {
        LowLatencyOutput::Auto => t("settings.optiscaler.tri.auto"),
        LowLatencyOutput::AntiLagVk => SharedString::new_static("Anti-Lag Vk"),
        LowLatencyOutput::AntiLag2 => SharedString::new_static("Anti-Lag 2"),
        LowLatencyOutput::LatencyFlex => SharedString::new_static("LatencyFlex"),
        LowLatencyOutput::XeLL => SharedString::new_static("XeLL"),
    }
}

pub(super) fn reflex_label(force_reflex: u8) -> SharedString {
    match force_reflex {
        1 => t("settings.optiscaler.reflex.disable"),
        2 => t("settings.optiscaler.reflex.enable"),
        _ => t("settings.optiscaler.reflex.follow"),
    }
}

/// Heuristic check for auto-detected executables that are typically launcher
/// overlays or crash helpers rather than the actual game binary.
pub(crate) fn looks_like_helper_exe(exe: &Path) -> bool {
    let Some(name) = exe.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    [
        "overlay",
        "launcher",
        "crash",
        "runtime",
        "updater",
        "setup",
        "unins",
        "redist",
        "bootstrap",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

/// Whether the Linux host reports an AMD GPU (`0x1002`) in cached sysfs data.
pub(super) fn host_has_amd_gpu() -> bool {
    cfg!(target_os = "linux")
        && irori_runtime::hud::hardware_linux::cached_linux_hud_env().is_some_and(|env| {
            env.gpus
                .iter()
                .any(|g| g.vendor_id.eq_ignore_ascii_case("1002"))
        })
}

/// Shorten a leading `$HOME` directory prefix to `~` for display without FS I/O.
pub(super) fn shorten_home(path: &str) -> String {
    static HOME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let home = HOME
        .get_or_init(|| {
            std::env::var("HOME")
                .ok()
                .map(|s| s.trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
        })
        .as_deref();
    if let Some(h) = home
        && let Some(rest) = path.strip_prefix(h)
        && (rest.is_empty() || rest.starts_with('/'))
    {
        return format!("~{rest}");
    }
    path.to_string()
}

/// Compact 1-line summary shown next to the `Setup & integration` disclosure.
pub(crate) fn setup_summary(
    config: &OptiscalerConfig,
    global_shortcut: Option<&str>,
) -> SharedString {
    let drv = match config.gpu_driver {
        GpuDriverMode::MesaAuto => t("settings.optiscaler.gpu_driver.mesa_auto"),
        GpuDriverMode::Nvidia => t("settings.optiscaler.gpu_driver.nvidia"),
    };
    let key = match config.shortcut_key.as_deref().or(global_shortcut) {
        Some(k) if !k.is_empty() => vk_display_name(k).into_owned(),
        _ => t("settings.optiscaler.shortcut.default_insert").to_string(),
    };
    let mut parts = vec![
        channel_label(config.channel).to_string(),
        drv.to_string(),
        config.proxy_dll.file_name().to_string(),
        key,
    ];
    if config.enable_optipatcher {
        parts.push(t("settings.optiscaler.optipatcher.label").to_string());
    }
    if config.enable_anr_fg {
        parts.push("ANR FG".to_string());
    }
    parts.join(" · ").into()
}

/// Summary text under the not-installed OptiScaler row, interpolating the
/// active menu shortcut key so it never contradicts `Menu shortcut key`.
pub(crate) fn not_installed_help(
    status: &OptiscalerStatus,
    config: &OptiscalerConfig,
    global_shortcut: Option<&str>,
) -> String {
    let shortcut = config
        .shortcut_key
        .as_deref()
        .or(global_shortcut)
        .unwrap_or("");
    let key_name = vk_display_name(shortcut);
    let mut help = t_args("settings.optiscaler.help", &[("key", key_name.as_ref())]).to_string();
    if let Some(error) = &status.catalog_error {
        help.push('\n');
        help.push_str(&t_args(
            "settings.optiscaler.catalog_failed",
            &[("error", error)],
        ));
    }
    help
}

/// Concise 1-line summary under the installed OptiScaler title (does not repeat
/// the executable shown in the `Target` footer directly below).
pub(crate) fn installed_help(
    status: &OptiscalerStatus,
    manifest: &Manifest,
    global_shortcut: Option<&str>,
) -> String {
    let shortcut = manifest
        .optiscaler
        .as_ref()
        .and_then(|c| c.shortcut_key.as_deref())
        .or(global_shortcut)
        .unwrap_or("");
    let key_name = vk_display_name(shortcut);
    let mut lines = vec![
        t_args(
            "settings.optiscaler.installed_help",
            &[("dll", &manifest.dll), ("key", key_name.as_ref())],
        )
        .to_string(),
    ];
    if let Some(error) = &status.catalog_error {
        lines.push(t_args("settings.optiscaler.catalog_failed", &[("error", error)]).to_string());
    }
    lines.join("\n")
}

/// Optional Wine / Proton / NVIDIA runtime details exposed via an `(i)` tooltip
/// on the installed Hero Card instead of stacking 2-3 permanent lines.
pub(crate) fn installed_runtime_note(manifest: &Manifest, runner: Runner) -> Option<String> {
    let mut lines = Vec::new();
    if !cfg!(target_os = "windows") && !manifest.overrides.is_empty() {
        if runner == Runner::Steam {
            lines.push(t("settings.optiscaler.steam_note").to_string());
        } else {
            let dlls = manifest
                .overrides
                .iter()
                .map(|d| format!("{d}.dll"))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(t_args("settings.optiscaler.wine_note", &[("dlls", &dlls)]).to_string());
        }
    }
    if cfg!(target_os = "linux")
        && runner != Runner::Steam
        && manifest
            .optiscaler
            .as_ref()
            .is_some_and(|c| c.gpu_driver == GpuDriverMode::Nvidia)
    {
        lines.push(t("settings.optiscaler.nvidia_note").to_string());
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Summary of the executable and folder OptiScaler targets.
pub(crate) fn target_parts(
    status: &OptiscalerStatus,
    chosen_exe: Option<&Path>,
) -> Option<(String, String, bool)> {
    let exe = chosen_exe.or_else(|| status.target_exe())?;
    let program = exe
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| exe.display().to_string());
    let folder = chosen_exe
        .and_then(Path::parent)
        .or_else(|| status.target_dir())
        .or_else(|| exe.parent())
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    Some((program, folder, looks_like_helper_exe(exe)))
}

/// Count how many settings (or target executable) differ from the currently
/// installed manifest.
pub(crate) fn pending_change_count(
    status: &OptiscalerStatus,
    config: &OptiscalerConfig,
    chosen_exe: Option<&Path>,
) -> usize {
    let Some(manifest) = &status.manifest else {
        return 0;
    };
    let mut count = usize::from(chosen_exe.is_some_and(|exe| exe != manifest.exe.as_path()));
    if let Some(inst) = status.installed_config() {
        let diffs = [
            inst.channel != config.channel,
            inst.gpu_driver != config.gpu_driver,
            inst.proxy_dll != config.proxy_dll,
            inst.enable_optipatcher != config.enable_optipatcher,
            inst.shortcut_key != config.shortcut_key,
            inst.dx12_upscaler != config.dx12_upscaler,
            inst.dx11_upscaler != config.dx11_upscaler,
            inst.effective_fsr4_mode() != config.effective_fsr4_mode(),
            inst.fsr4_upgrade != config.fsr4_upgrade,
            inst.spoof_dxgi != config.spoof_dxgi,
            inst.fg_input != config.fg_input,
            inst.fg_output != config.fg_output,
            inst.enable_anr_fg != config.enable_anr_fg,
            inst.anr_fg_max_generated != config.anr_fg_max_generated,
            inst.anr_fg_scene_cut != config.anr_fg_scene_cut,
            inst.streamline_spoofing != config.streamline_spoofing,
            inst.force_mlfg_rdna3 != config.force_mlfg_rdna3,
            inst.effective_low_latency() != config.effective_low_latency(),
            inst.latency_flex_mode != config.latency_flex_mode,
            inst.force_reflex != config.force_reflex,
        ];
        count += diffs.into_iter().filter(|&b| b).count();
        if count == 0 && !inst.user_options_eq(config) {
            count = 1;
        }
    }
    count
}

/// Whether the user changed options or chose another executable compared to
/// the currently installed manifest.
#[cfg(test)]
pub(crate) fn has_pending_changes(
    status: &OptiscalerStatus,
    config: &OptiscalerConfig,
    chosen_exe: Option<&Path>,
) -> bool {
    pending_change_count(status, config, chosen_exe) > 0
}

//! Localized labels, option lists, and status copy helpers for [`OptiscalerPanel`].

use super::*;

pub(super) struct Labels {
    pub(super) label: SharedString,
    pub(super) unsupported: SharedString,
    pub(super) checking: SharedString,
    pub(super) install: SharedString,
    pub(super) apply: SharedString,
    pub(super) enabled: SharedString,
    pub(super) incomplete: SharedString,
    pub(super) remove: SharedString,
    pub(super) cancel: SharedString,
    pub(super) try_again: SharedString,
    pub(super) step_checking: SharedString,
    pub(super) channel_label: SharedString,
    pub(super) channel_help: SharedString,
    pub(super) channel_stable: SharedString,
    pub(super) channel_nightly: SharedString,
    pub(super) driver_label: SharedString,
    pub(super) driver_help: SharedString,
    pub(super) driver_mesa_auto: SharedString,
    pub(super) driver_nvidia: SharedString,
    pub(super) proxy_label: SharedString,
    pub(super) proxy_help: SharedString,
    pub(super) optipatcher_label: SharedString,
    pub(super) optipatcher_help: SharedString,
    pub(super) optipatcher_supported_games: SharedString,
    pub(super) target_short: SharedString,
    pub(super) target_auto: SharedString,
    pub(super) target_helper_badge: SharedString,
    pub(super) target_helper_tip: SharedString,
    pub(super) choose_program: SharedString,
    pub(super) choose_prompt: SharedString,
    pub(super) open_folder: SharedString,
    pub(super) open_ini: SharedString,
    pub(super) open_fakenvapi_ini: SharedString,
    pub(super) shortcut_label: SharedString,
    pub(super) shortcut_help: SharedString,
    pub(super) shortcut_apply_all: SharedString,
    pub(super) shortcut_apply_all_tip: SharedString,
    pub(super) status_active: SharedString,
    pub(super) status_disabled: SharedString,
    pub(super) status_not_installed: SharedString,
    pub(super) status_incomplete: SharedString,
    pub(super) status_unsaved: SharedString,
    pub(super) card_setup: SharedString,
    pub(super) card_upscaling: SharedString,
    pub(super) card_framegen: SharedString,
    pub(super) card_latency: SharedString,
    pub(super) dx12_upscaler_label: SharedString,
    pub(super) dx12_upscaler_help: SharedString,
    pub(super) dx11_upscaler_label: SharedString,
    pub(super) dx11_upscaler_help: SharedString,
    pub(super) upscaler_auto: SharedString,
    pub(super) upscaler_xess: SharedString,
    pub(super) upscaler_fsr21: SharedString,
    pub(super) upscaler_fsr22: SharedString,
    pub(super) upscaler_fsr31: SharedString,
    pub(super) upscaler_dlss: SharedString,
    pub(super) spoof_dxgi_label: SharedString,
    pub(super) spoof_dxgi_help: SharedString,
    pub(super) fsr4_mode_label: SharedString,
    pub(super) fsr4_mode_help: SharedString,
    pub(super) fsr4_mode_fp8: SharedString,
    pub(super) fsr4_mode_int8: SharedString,
    pub(super) fsr4_mode_lite: SharedString,
    pub(super) fg_input_label: SharedString,
    pub(super) fg_input_help: SharedString,
    pub(super) fg_output_label: SharedString,
    pub(super) fg_output_help: SharedString,
    pub(super) fg_auto: SharedString,
    pub(super) fg_nofg: SharedString,
    pub(super) fg_dlssg: SharedString,
    pub(super) fg_fsrfg: SharedString,
    pub(super) fg_xefg: SharedString,
    pub(super) fg_optifg: SharedString,
    pub(super) fg_nukems: SharedString,
    pub(super) streamline_label: SharedString,
    pub(super) streamline_help: SharedString,
    pub(super) mlfg_label: SharedString,
    pub(super) mlfg_help: SharedString,
    pub(super) fg_al2_conflict: SharedString,
    pub(super) tri_auto: SharedString,
    pub(super) tri_on: SharedString,
    pub(super) tri_off: SharedString,
    pub(super) ll_via_fakenvapi: SharedString,
    pub(super) ll_native_nvapi: SharedString,
    pub(super) ll_output_label: SharedString,
    pub(super) ll_output_help: SharedString,
    pub(super) ll_antilag_vk: SharedString,
    pub(super) ll_antilag2: SharedString,
    pub(super) ll_lfx: SharedString,
    pub(super) ll_xell: SharedString,
    pub(super) ll_hint_auto_vk: SharedString,
    pub(super) ll_hint_auto_al2: SharedString,
    pub(super) reflex_label: SharedString,
    pub(super) reflex_help: SharedString,
    pub(super) reflex_follow: SharedString,
    pub(super) reflex_disable: SharedString,
    pub(super) reflex_enable: SharedString,
    pub(super) lfx_pacing_label: SharedString,
    pub(super) lfx_help: SharedString,
    pub(super) lfx_conservative: SharedString,
    pub(super) lfx_aggressive: SharedString,
    pub(super) lfx_reflex_ids: SharedString,
    pub(super) pipeline_heading: SharedString,
    pub(super) applied_on_install: SharedString,
    pub(super) changed_tip: SharedString,
    pub(super) discard: SharedString,
    pub(super) open_frame_gen: SharedString,
    pub(super) reset: SharedString,
}

impl Labels {
    pub(super) fn load() -> Self {
        Self {
            label: t("settings.optiscaler.label"),
            unsupported: t("settings.optiscaler.unsupported"),
            checking: t("settings.optiscaler.checking"),
            install: t("settings.optiscaler.install"),
            apply: t("settings.optiscaler.apply"),
            enabled: t("settings.optiscaler.enabled"),
            incomplete: t("settings.optiscaler.incomplete"),
            remove: t("settings.common.remove"),
            cancel: t("settings.common.cancel"),
            try_again: t("settings.common.try_again"),
            step_checking: t("settings.reshade.step.checking"),
            channel_label: t("settings.optiscaler.channel.label"),
            channel_help: t("settings.optiscaler.channel.help"),
            channel_stable: t("settings.optiscaler.channel.stable"),
            channel_nightly: t("settings.optiscaler.channel.nightly"),
            driver_label: t("settings.optiscaler.gpu_driver.label"),
            driver_help: t("settings.optiscaler.gpu_driver.help"),
            driver_mesa_auto: t("settings.optiscaler.gpu_driver.mesa_auto"),
            driver_nvidia: t("settings.optiscaler.gpu_driver.nvidia"),
            proxy_label: t("settings.optiscaler.proxy_dll.label"),
            proxy_help: t("settings.optiscaler.proxy_dll.help"),
            optipatcher_label: t("settings.optiscaler.optipatcher.label"),
            optipatcher_help: t("settings.optiscaler.optipatcher.help"),
            optipatcher_supported_games: t("settings.optiscaler.optipatcher.supported_games"),
            target_short: t("settings.optiscaler.target.short"),
            target_auto: t("settings.optiscaler.target.auto"),
            target_helper_badge: t("settings.optiscaler.target.helper_badge"),
            target_helper_tip: t("settings.optiscaler.target.helper_tip"),
            choose_program: t("settings.optiscaler.choose_program"),
            choose_prompt: t("settings.optiscaler.choose_prompt"),
            open_folder: t("settings.optiscaler.open_folder"),
            open_ini: t("settings.optiscaler.open_ini"),
            open_fakenvapi_ini: t("settings.optiscaler.open_fakenvapi_ini"),
            shortcut_label: t("settings.optiscaler.shortcut.label"),
            shortcut_help: t("settings.optiscaler.shortcut.help"),
            shortcut_apply_all: t("settings.optiscaler.shortcut.apply_all"),
            shortcut_apply_all_tip: t("settings.optiscaler.defaults.shortcut_help"),
            status_active: t("settings.optiscaler.status.active"),
            status_disabled: t("settings.optiscaler.status.disabled"),
            status_not_installed: t("settings.optiscaler.status.not_installed"),
            status_incomplete: t("settings.optiscaler.status.incomplete"),
            status_unsaved: t("settings.optiscaler.status.unsaved"),
            card_setup: t("settings.optiscaler.card.setup"),
            card_upscaling: t("settings.optiscaler.card.upscaling"),
            card_framegen: t("settings.optiscaler.card.framegen"),
            card_latency: t("settings.optiscaler.card.low_latency"),
            dx12_upscaler_label: t("settings.optiscaler.dx12_upscaler.label"),
            dx12_upscaler_help: t("settings.optiscaler.dx12_upscaler.help"),
            dx11_upscaler_label: t("settings.optiscaler.dx11_upscaler.label"),
            dx11_upscaler_help: t("settings.optiscaler.dx11_upscaler.help"),
            upscaler_auto: t("settings.optiscaler.upscaler.auto"),
            upscaler_xess: t("settings.optiscaler.upscaler.xess"),
            upscaler_fsr21: t("settings.optiscaler.upscaler.fsr21"),
            upscaler_fsr22: t("settings.optiscaler.upscaler.fsr22"),
            upscaler_fsr31: t("settings.optiscaler.upscaler.fsr31"),
            upscaler_dlss: t("settings.optiscaler.upscaler.dlss"),
            spoof_dxgi_label: t("settings.optiscaler.spoof_dxgi.label"),
            spoof_dxgi_help: t("settings.optiscaler.spoof_dxgi.help"),
            fsr4_mode_label: t("settings.optiscaler.fsr4_mode.label"),
            fsr4_mode_help: t("settings.optiscaler.fsr4_mode.help"),
            fsr4_mode_fp8: SharedString::new_static("FP8"),
            fsr4_mode_int8: SharedString::new_static("INT8"),
            fsr4_mode_lite: t("settings.optiscaler.fsr4_mode.lite"),
            fg_input_label: t("settings.optiscaler.fg_input.label"),
            fg_input_help: t("settings.optiscaler.fg_input.help"),
            fg_output_label: t("settings.optiscaler.fg_output.label"),
            fg_output_help: t("settings.optiscaler.fg_output.help"),
            fg_auto: t("settings.optiscaler.fg.auto"),
            fg_nofg: t("settings.optiscaler.fg.nofg"),
            fg_dlssg: t("settings.optiscaler.fg.dlssg"),
            fg_fsrfg: t("settings.optiscaler.fg.fsrfg"),
            fg_xefg: t("settings.optiscaler.fg.xefg"),
            fg_optifg: t("settings.optiscaler.fg.optifg"),
            fg_nukems: t("settings.optiscaler.fg.nukems"),
            streamline_label: t("settings.optiscaler.streamline.label"),
            streamline_help: t("settings.optiscaler.streamline.help"),
            mlfg_label: t("settings.optiscaler.mlfg_rdna3.label"),
            mlfg_help: t("settings.optiscaler.mlfg_rdna3.help"),
            fg_al2_conflict: t("settings.optiscaler.fg_al2_conflict"),
            tri_auto: t("settings.optiscaler.tri.auto"),
            tri_on: t("settings.optiscaler.tri.on"),
            tri_off: t("settings.optiscaler.tri.off"),
            ll_via_fakenvapi: t("settings.optiscaler.ll.via_fakenvapi"),
            ll_native_nvapi: t("settings.optiscaler.ll.native_nvapi"),
            ll_output_label: t("settings.optiscaler.ll.output.label"),
            ll_output_help: t("settings.optiscaler.ll.output.help"),
            ll_antilag_vk: SharedString::new_static("Anti-Lag Vk"),
            ll_antilag2: SharedString::new_static("Anti-Lag 2"),
            ll_lfx: SharedString::new_static("LatencyFlex"),
            ll_xell: SharedString::new_static("XeLL"),
            ll_hint_auto_vk: t("settings.optiscaler.ll.hint_auto_vk"),
            ll_hint_auto_al2: t("settings.optiscaler.ll.hint_auto_al2"),
            reflex_label: t("settings.optiscaler.reflex.label"),
            reflex_help: t("settings.optiscaler.reflex.help"),
            reflex_follow: t("settings.optiscaler.reflex.follow"),
            reflex_disable: t("settings.optiscaler.reflex.disable"),
            reflex_enable: t("settings.optiscaler.reflex.enable"),
            lfx_pacing_label: t("settings.optiscaler.lfx.pacing_label"),
            lfx_help: t("settings.optiscaler.lfx.help"),
            lfx_conservative: t("settings.optiscaler.lfx.conservative"),
            lfx_aggressive: t("settings.optiscaler.lfx.aggressive"),
            lfx_reflex_ids: t("settings.optiscaler.lfx.reflex_ids"),
            pipeline_heading: t("settings.optiscaler.pipeline.heading"),
            applied_on_install: t("settings.optiscaler.pipeline.applied_on_install"),
            changed_tip: t("settings.optiscaler.pipeline.changed_tip"),
            discard: t("settings.optiscaler.discard"),
            open_frame_gen: t("settings.optiscaler.open_frame_gen"),
            reset: t("settings.framegen.reset"),
        }
    }
}

pub(super) fn proxy_items() -> Vec<ChoiceItem> {
    ProxyDll::ALL
        .iter()
        .map(|dll| {
            let name = SharedString::new_static(dll.file_name());
            ChoiceItem::new(name.clone(), name)
        })
        .collect()
}

pub(super) fn upscaler_label(choice: UpscalerChoice, labels: &Labels) -> SharedString {
    match choice {
        UpscalerChoice::Auto => labels.upscaler_auto.clone(),
        UpscalerChoice::Xess => labels.upscaler_xess.clone(),
        UpscalerChoice::Fsr21 => labels.upscaler_fsr21.clone(),
        UpscalerChoice::Fsr22 => labels.upscaler_fsr22.clone(),
        UpscalerChoice::Fsr31 => labels.upscaler_fsr31.clone(),
        UpscalerChoice::Dlss => labels.upscaler_dlss.clone(),
    }
}

pub(super) fn fg_input_label(choice: FgInput, labels: &Labels) -> SharedString {
    match choice {
        FgInput::Auto => labels.fg_auto.clone(),
        FgInput::NoFg => labels.fg_nofg.clone(),
        FgInput::Dlssg => labels.fg_dlssg.clone(),
        FgInput::FsrFg => labels.fg_fsrfg.clone(),
        FgInput::XeFg => labels.fg_xefg.clone(),
        FgInput::Nukems => labels.fg_nukems.clone(),
    }
}

pub(super) fn fg_output_label(choice: FgOutput, labels: &Labels) -> SharedString {
    match choice {
        FgOutput::Auto => labels.fg_auto.clone(),
        FgOutput::NoFg => labels.fg_nofg.clone(),
        FgOutput::OptiFg => labels.fg_optifg.clone(),
        FgOutput::FsrFg => labels.fg_fsrfg.clone(),
        FgOutput::Nukems => labels.fg_nukems.clone(),
    }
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

pub(super) fn fsr4_mode_label(mode: Fsr4GpuMode, labels: &Labels) -> SharedString {
    match mode {
        Fsr4GpuMode::Auto => labels.tri_auto.clone(),
        Fsr4GpuMode::Fp8 => labels.fsr4_mode_fp8.clone(),
        Fsr4GpuMode::Int8 => labels.fsr4_mode_int8.clone(),
        Fsr4GpuMode::Int8Lite => labels.fsr4_mode_lite.clone(),
    }
}

pub(super) fn low_latency_label(output: LowLatencyOutput, labels: &Labels) -> SharedString {
    match output {
        LowLatencyOutput::Auto => labels.tri_auto.clone(),
        LowLatencyOutput::AntiLagVk => labels.ll_antilag_vk.clone(),
        LowLatencyOutput::AntiLag2 => labels.ll_antilag2.clone(),
        LowLatencyOutput::LatencyFlex => labels.ll_lfx.clone(),
        LowLatencyOutput::XeLL => labels.ll_xell.clone(),
    }
}

pub(super) fn reflex_label(force_reflex: u8, labels: &Labels) -> SharedString {
    match force_reflex {
        1 => labels.reflex_disable.clone(),
        2 => labels.reflex_enable.clone(),
        _ => labels.reflex_follow.clone(),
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
    labels: &Labels,
) -> SharedString {
    let ch = match config.channel {
        OptiscalerChannel::Stable => labels.channel_stable.as_ref(),
        OptiscalerChannel::Nightly => labels.channel_nightly.as_ref(),
    };
    let drv = match config.gpu_driver {
        GpuDriverMode::MesaAuto => labels.driver_mesa_auto.as_ref(),
        GpuDriverMode::Nvidia => labels.driver_nvidia.as_ref(),
    };
    let proxy = config.proxy_dll.file_name();
    let key = match config.shortcut_key.as_deref().or(global_shortcut) {
        Some(k) if !k.is_empty() => vk_display_name(k).into_owned(),
        _ => t("settings.optiscaler.shortcut.default_insert").to_string(),
    };
    let mut parts = vec![
        ch.to_string(),
        drv.to_string(),
        proxy.to_string(),
        key.to_string(),
    ];
    if config.enable_optipatcher {
        parts.push(labels.optipatcher_label.to_string());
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
        count += usize::from(inst.channel != config.channel);
        count += usize::from(inst.gpu_driver != config.gpu_driver);
        count += usize::from(inst.proxy_dll != config.proxy_dll);
        count += usize::from(inst.enable_optipatcher != config.enable_optipatcher);
        count += usize::from(inst.shortcut_key != config.shortcut_key);
        count += usize::from(inst.dx12_upscaler != config.dx12_upscaler);
        count += usize::from(inst.dx11_upscaler != config.dx11_upscaler);
        count += usize::from(inst.effective_fsr4_mode() != config.effective_fsr4_mode());
        count += usize::from(inst.fsr4_upgrade != config.fsr4_upgrade);
        count += usize::from(inst.spoof_dxgi != config.spoof_dxgi);
        count += usize::from(inst.fg_input != config.fg_input);
        count += usize::from(inst.fg_output != config.fg_output);
        count += usize::from(inst.streamline_spoofing != config.streamline_spoofing);
        count += usize::from(inst.force_mlfg_rdna3 != config.force_mlfg_rdna3);
        count += usize::from(inst.effective_low_latency() != config.effective_low_latency());
        count += usize::from(inst.latency_flex_mode != config.latency_flex_mode);
        count += usize::from(inst.force_reflex != config.force_reflex);
        if count == 0 && inst != config {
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

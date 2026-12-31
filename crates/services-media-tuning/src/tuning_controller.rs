//! Shared headless graphics-tuning controller (GPUI-free) used by both Desktop
//! (`irori-graphics-tuning`) and Big Picture (`irori-bp-tuning`).
//!
//! Centralizes mutually exclusive frame-generator conflict resolution,
//! OptiScaler config staging, validation, pending-change diffs, target
//! resolution, per-game generation override inheritance, and async OptiScaler
//! install + conflict dispatch.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, cmd_spec::CancellationToken, install::ProgressSink};
use irori_reshade::optiscaler::{
    FgInput, FgOutput, GpuDriverMode, LowLatencyOutput, OptiscalerConfig,
};
use irori_reshade::{ExistingDllKind, Step};
use irori_runtime::perf_domain::{FrameGenMethod, active_frame_gen_method, apply_frame_gen_method};
use irori_services::Backend;
use irori_settings_schema::{GameSettings, GameSettingsOverrides, OptiscalerDefaults};

use crate::ext::MediaTuningServiceExt as _;
use crate::optiscaler::{OptiscalerInstallParams, OptiscalerStatus, optiscaler_dll_taken_name};

/// Override keys belonging to the per-game Frame Generation section.
pub const GENERATION_OVERRIDE_KEYS: [&str; 4] = [
    "iroriLsfg",
    "iroriAfmf",
    "iroriSmoothMotion",
    "iroriSmoothMotionGraphicsQueue",
];

/// Reset only the per-game Frame Generation overrides so the game inherits
/// global defaults without touching other graphics settings.
pub fn inherit_generation_overrides(overrides: &mut GameSettingsOverrides) {
    for key in GENERATION_OVERRIDE_KEYS {
        overrides.reset(key);
    }
}

/// Whether the Linux host reports a GPU with PCI vendor ID `vendor_id`
/// (e.g. `"1002"` for AMD, `"10de"` for NVIDIA) in cached sysfs data.
fn host_has_linux_gpu_vendor(vendor_id: &str) -> bool {
    cfg!(target_os = "linux")
        && irori_runtime::hud::hardware_linux::cached_linux_hud_env().is_some_and(|env| {
            env.gpus
                .iter()
                .any(|g| g.vendor_id.eq_ignore_ascii_case(vendor_id))
        })
}

/// Whether the Linux host reports an AMD GPU (`0x1002`) in cached sysfs data.
pub fn host_has_amd_gpu() -> bool {
    host_has_linux_gpu_vendor("1002")
}

/// Resolve the default [`OptiscalerConfig`] from persisted [`OptiscalerDefaults`],
/// auto-selecting NVIDIA driver mode on Linux hosts with an NVIDIA adapter when
/// the driver field is left unset.
pub fn resolve_default_optiscaler_config(defaults: &OptiscalerDefaults) -> OptiscalerConfig {
    let mut cfg = OptiscalerConfig::from_defaults(defaults);
    if defaults.gpu_driver.trim().is_empty() && host_has_linux_gpu_vendor("10de") {
        cfg.gpu_driver = GpuDriverMode::Nvidia;
    }
    cfg
}

/// Name of the active Linux external frame generation engine in `settings`, if any.
pub fn active_frame_gen_engine_name(settings: &GameSettings) -> Option<&'static str> {
    cfg!(target_os = "linux")
        .then(|| {
            active_frame_gen_method(&settings.lsfg, &settings.afmf, settings.smooth_motion)
                .brand_name()
        })
        .flatten()
}

/// Whether `out` actively generates frames inside OptiScaler.
pub fn is_generating_fg_output(out: FgOutput) -> bool {
    matches!(out, FgOutput::OptiFg | FgOutput::FsrFg | FgOutput::Nukems)
}

/// Whether an [`OptiscalerConfig`] actively generates frames (via ANR FG or a
/// generating `fg_output`).
pub fn optiscaler_config_generates(config: &OptiscalerConfig) -> bool {
    config.enable_anr_fg || is_generating_fg_output(config.fg_output)
}

/// Whether persisted [`OptiscalerDefaults`] (plus manifest-level `anr_fg`)
/// actively generate frames.
pub(crate) fn optiscaler_defaults_generating(defaults: &OptiscalerDefaults, anr_fg: bool) -> bool {
    let output = defaults.fg_output.trim();
    anr_fg
        || defaults.force_mlfg_rdna3
        || !(output.is_empty()
            || output.eq_ignore_ascii_case("auto")
            || output.eq_ignore_ascii_case("nofg"))
}

/// Turn off all frame-generation paths in `config` while preserving ANR
/// tuning preferences (`anr_fg_max_generated`, `anr_fg_scene_cut`).
pub fn disable_optiscaler_fg(config: &mut OptiscalerConfig) {
    config.enable_anr_fg = false;
    config.fg_input = FgInput::Auto;
    config.fg_output = FgOutput::NoFg;
}

/// Whether `config` combines Anti-Lag 2 with FSR Frame Generation on a non-NVIDIA
/// GPU driver (an unsupported combination that causes stutters/crashes).
pub fn optiscaler_latency_conflict(config: &OptiscalerConfig) -> bool {
    config.gpu_driver != GpuDriverMode::Nvidia
        && !config.enable_anr_fg
        && config.effective_low_latency() == LowLatencyOutput::AntiLag2
        && (config.fg_input == FgInput::FsrFg || config.fg_output == FgOutput::FsrFg)
}

/// Stage enabling or disabling ANR Frame Generation on `config`, stashing and
/// restoring the user's previous manual `(fg_input, fg_output)` pair.
pub fn stage_optiscaler_anr(
    config: &mut OptiscalerConfig,
    manual: &mut Option<(FgInput, FgOutput)>,
    on: bool,
) {
    if config.enable_anr_fg == on {
        return;
    }
    config.enable_anr_fg = on;
    if on {
        *manual = Some((config.fg_input, config.fg_output));
        config.fg_input = FgInput::NvngxFg;
        config.fg_output = FgOutput::Auto;
    } else if let Some((input, output)) = manual.take() {
        (config.fg_input, config.fg_output) = (input, output);
    } else if config.fg_input == FgInput::NvngxFg {
        config.fg_input = FgInput::Auto;
    }
}

/// Effective frame multiplier displayed for ANR `max_generated` (`0` defaults to
/// 5 generated frames = 6x total).
pub fn anr_max_gen_multiplier(max_generated: u8) -> u8 {
    let generated = if max_generated == 0 {
        5
    } else {
        max_generated.clamp(1, 5)
    };
    generated + 1
}

/// Resolve mutually exclusive frame generation between OptiScaler and external
/// layers (LSFG-VK / MAKO / AFMF) on a [`GameSettings`] draft.
///
/// Returns `true` when both generators were simultaneously active and the
/// non-selected side was switched off to avoid double-generation conflicts.
pub fn resolve_game_generator_conflict(
    game: &mut GameSettings,
    selecting_opti: bool,
    anr_fg: bool,
) -> bool {
    let opti = optiscaler_defaults_generating(&game.optiscaler, anr_fg);
    if !opti || active_frame_gen_method(&game.lsfg, &game.afmf, false) == FrameGenMethod::Off {
        return false;
    }
    if selecting_opti {
        apply_frame_gen_method(&mut game.lsfg, &mut game.afmf, None, FrameGenMethod::Off);
    } else {
        game.optiscaler.fg_output = "nofg".into();
        game.optiscaler.force_mlfg_rdna3 = false;
    }
    true
}

/// Heuristic check for auto-detected executables that are typically launcher
/// overlays or crash helpers rather than the actual game binary.
pub fn looks_like_helper_exe(exe: &Path) -> bool {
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

/// Summary `(exe_filename, folder_display, is_helper_exe)` of the executable
/// and directory OptiScaler targets.
pub fn optiscaler_target_parts(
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

/// Count how many settings (or target executable) in `config` differ from the
/// currently installed OptiScaler manifest in `status`.
pub fn optiscaler_pending_change_count(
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

/// Resolve which running game a performance restart action should target,
/// refusing ambiguous global-scope restarts when multiple games are running.
pub fn restart_target_game(scope: Option<&GameId>, running: &[GameId]) -> Option<GameId> {
    match (scope, running) {
        (Some(id), _) if running.contains(id) => Some(id.clone()),
        (None, [only]) => Some(only.clone()),
        _ => None,
    }
}

/// Discard staged OptiScaler edits back to `installed` (clearing any chosen
/// executable) and return whether the catalog channel changed.
pub fn discard_optiscaler_edits(
    config: &mut OptiscalerConfig,
    chosen_exe: &mut Option<PathBuf>,
    installed: Option<OptiscalerConfig>,
) -> bool {
    *chosen_exe = None;
    let Some(installed) = installed else {
        return false;
    };
    let changed = config.channel != installed.channel;
    *config = installed;
    changed
}

/// Outcome of a headless OptiScaler install/configure dispatched with
/// proxy-conflict inspection.
pub enum OptiscalerInstallOutcome {
    Installed(Box<irori_reshade::Manifest>),
    ProxyConflict { file: String, kind: ExistingDllKind },
    Failed(anyhow::Error),
}

/// Request payload for [`apply_optiscaler_change`], shared by Desktop
/// (`irori-graphics-tuning`) and Big Picture (`irori-bp-tuning`).
pub struct OptiscalerChangeRequest {
    pub params: OptiscalerInstallParams,
    pub update_version: bool,
    pub detect_conflict: bool,
    pub on_step: Arc<dyn Fn(Step) + Send + Sync>,
    pub on_progress: ProgressSink,
    pub cancel: CancellationToken,
}

/// Install or reconfigure OptiScaler for `id`, inspecting any unmanaged proxy
/// DLL conflict when `req.detect_conflict` is `true` and
/// `req.params.overwrite_proxy` is `false`. Shared by Desktop
/// (`irori-graphics-tuning`) and Big Picture (`irori-bp-tuning`).
pub async fn apply_optiscaler_change(
    backend: &Backend,
    id: &GameId,
    req: OptiscalerChangeRequest,
) -> OptiscalerInstallOutcome {
    let overwrite_proxy = req.params.overwrite_proxy;
    let chosen_for_inspect = req.params.chosen_exe.clone();
    let res: Result<irori_reshade::Manifest> = if req.update_version {
        backend
            .install_optiscaler(id, req.params, req.on_step, req.on_progress, req.cancel)
            .await
    } else {
        backend
            .configure_optiscaler(id, req.params, req.on_step, req.on_progress, req.cancel)
            .await
    };
    match res {
        Ok(manifest) => OptiscalerInstallOutcome::Installed(Box::new(manifest)),
        Err(err) if req.detect_conflict && !overwrite_proxy => {
            if let Some(file) = optiscaler_dll_taken_name(&err) {
                let kind = backend
                    .inspect_optiscaler_conflict(id, &file, chosen_for_inspect)
                    .await;
                return OptiscalerInstallOutcome::ProxyConflict { file, kind };
            }
            OptiscalerInstallOutcome::Failed(err)
        }
        Err(err) => OptiscalerInstallOutcome::Failed(err),
    }
}

/// Install OptiScaler from [`OptiscalerDefaults`], synchronize INI defaults on
/// success, and classify proxy DLL conflicts when `overwrite_proxy` is `false`.
pub async fn install_optiscaler_from_defaults(
    backend: &Backend,
    id: &GameId,
    defaults: &OptiscalerDefaults,
    fsr4_upgrade: bool,
    overwrite_proxy: bool,
) -> OptiscalerInstallOutcome {
    let req = OptiscalerChangeRequest {
        params: OptiscalerInstallParams::from_defaults(defaults, overwrite_proxy),
        update_version: true,
        detect_conflict: true,
        on_step: Arc::new(|_| {}),
        on_progress: Arc::new(|_| {}),
        cancel: CancellationToken::new(),
    };
    let outcome = apply_optiscaler_change(backend, id, req).await;
    if matches!(outcome, OptiscalerInstallOutcome::Installed(_))
        && let Err(err) = backend
            .sync_installed_optiscaler_defaults(id, defaults, fsr4_upgrade)
            .await
    {
        tracing::debug!(?err, "syncing OptiScaler defaults after install failed");
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;

    #[test]
    fn resolve_game_generator_conflict_handles_both_directions() {
        for selecting_opti in [true, false] {
            let mut g = GameSettings::default();
            apply_frame_gen_method(&mut g.lsfg, &mut g.afmf, None, FrameGenMethod::Mako);
            g.lsfg.target_fps = 96;
            g.optiscaler.fg_output = "optifg".into();
            assert!(resolve_game_generator_conflict(
                &mut g,
                selecting_opti,
                false
            ));
            assert_eq!(g.lsfg.enabled, !selecting_opti);
            assert_eq!(g.lsfg.target_fps, 96);
            assert_eq!(
                g.optiscaler.fg_output,
                if selecting_opti { "optifg" } else { "nofg" }
            );
        }
    }

    #[test]
    fn anr_staging_round_trip_and_disable_fg_preserve_preferences() {
        let mut cfg = OptiscalerConfig {
            fg_input: FgInput::XeFg,
            fg_output: FgOutput::OptiFg,
            anr_fg_max_generated: 4,
            anr_fg_scene_cut: Some(false),
            ..Default::default()
        };
        let original = cfg.clone();
        let mut manual = None;
        stage_optiscaler_anr(&mut cfg, &mut manual, true);
        assert!(optiscaler_config_generates(&cfg));
        assert_eq!(cfg.fg_input, FgInput::NvngxFg);
        assert_eq!(cfg.fg_output, FgOutput::Auto);
        stage_optiscaler_anr(&mut cfg, &mut manual, false);
        assert_eq!(cfg, original);

        cfg.enable_anr_fg = true;
        disable_optiscaler_fg(&mut cfg);
        assert!(!optiscaler_config_generates(&cfg));
        assert_eq!(cfg.anr_fg_max_generated, 4);
        assert_eq!(cfg.anr_fg_scene_cut, Some(false));
    }

    #[test]
    fn latency_conflict_and_helper_exe_and_restart_target() {
        let mut c = OptiscalerConfig {
            low_latency_output: LowLatencyOutput::AntiLag2,
            fg_input: FgInput::FsrFg,
            ..Default::default()
        };
        assert!(optiscaler_latency_conflict(&c));
        c.low_latency_output = LowLatencyOutput::LatencyFlex;
        assert!(!optiscaler_latency_conflict(&c));

        assert!(looks_like_helper_exe(Path::new("/game/CrashReporter.exe")));
        assert!(!looks_like_helper_exe(Path::new("/game/Cyberpunk2077.exe")));

        let a = GameId::new(Runner::Steam, "1");
        let b = GameId::new(Runner::Steam, "2");
        assert_eq!(
            restart_target_game(Some(&b), &[a.clone(), b.clone()]),
            Some(b.clone())
        );
        assert_eq!(restart_target_game(None, &[a.clone(), b]), None);
        assert_eq!(restart_target_game(None, std::slice::from_ref(&a)), Some(a));
    }

    #[test]
    fn inherit_generation_overrides_only_resets_generation_keys() {
        let mut overrides = GameSettingsOverrides::default();
        for key in GENERATION_OVERRIDE_KEYS {
            overrides.set(key, true.into());
        }
        overrides.set("gamescope", true.into());
        inherit_generation_overrides(&mut overrides);
        assert!(
            GENERATION_OVERRIDE_KEYS
                .iter()
                .all(|k| !overrides.is_overridden(k))
        );
        assert!(overrides.is_overridden("gamescope"));
    }

    #[test]
    fn discard_optiscaler_edits_clears_exe_and_detects_channel_change() {
        use irori_reshade::optiscaler::OptiscalerChannel;
        let mut cfg = OptiscalerConfig {
            channel: OptiscalerChannel::Nightly,
            ..Default::default()
        };
        let mut chosen = Some(PathBuf::from("/game/bin.exe"));
        assert!(!discard_optiscaler_edits(&mut cfg, &mut chosen, None));
        assert!(chosen.is_none());

        chosen = Some(PathBuf::from("/game/other.exe"));
        let installed = OptiscalerConfig {
            channel: OptiscalerChannel::Stable,
            ..Default::default()
        };
        assert!(discard_optiscaler_edits(
            &mut cfg,
            &mut chosen,
            Some(installed.clone())
        ));
        assert!(chosen.is_none());
        assert_eq!(cfg.channel, installed.channel);
    }
}

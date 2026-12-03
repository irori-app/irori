//! OptiScaler for one game, in the game's Performance section below In-game
//! stats: auto-detects the host GPU driver mode (NVIDIA or Mesa Auto with
//! FakeNVAPI) when no default is saved, lets the user configure release channel
//! (Stable or Nightly), GPU driver mode, proxy file name, OptiPatcher, and
//! menu shortcut key (with a one-click option to apply that shortcut across
//! installed games), inspect or choose the game executable and folder, install
//! (asking first when the game has anticheat or when a proxy file already
//! exists), toggle on or off, update, and remove.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window,
    div, px, rems,
};
use irori_core::process::CancellationToken;
use irori_core::{GameId, Runner};
use irori_reshade::optiscaler::{
    FgInput, FgOutput, GpuDriverMode, OptiscalerChannel, OptiscalerConfig, ProxyDll,
    UpscalerChoice, default_shortcut_from,
};
use irori_reshade::optiscaler_keys::vk_display_name;
use irori_reshade::{ExistingDllKind, GraphicsMod, Manifest, ReshadeError, Step};
use irori_services::{OptiscalerInstallParams, OptiscalerStatus, supports_reshade};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::form::ChoiceItem;
use crate::graphics_mods::{
    self, GraphicsModsChanged, Report, progress_channel, removed_notification, step_text,
};
use crate::i18n::LanguageStamp;
use crate::optiscaler_key::{KeyCaptured, OptiscalerKeyCapture};
use crate::widgets::{RowState, field_row, group_panel, muted};

const CHANNEL_STABLE: &str = "stable";
const CHANNEL_NIGHTLY: &str = "nightly";
const DRIVER_MESA_AUTO: &str = "mesa_auto";
const DRIVER_NVIDIA: &str = "nvidia";
const OPTIPATCHER_SUPPORTED_GAMES_URL: &str =
    "https://github.com/optiscaler/OptiPatcher/blob/main/GameSupport.md";

enum Load {
    Idle,
    Loading,
    Ready(Box<OptiscalerStatus>),
    Failed(SharedString),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Installing,
    Toggling,
    Removing,
}

/// Cached UI labels in the current interface language, refreshed only when
/// [`LanguageStamp`] reports a language change.
struct Labels {
    label: SharedString,
    unsupported: SharedString,
    checking: SharedString,
    install: SharedString,
    apply: SharedString,
    enabled: SharedString,
    incomplete: SharedString,
    remove: SharedString,
    cancel: SharedString,
    try_again: SharedString,
    step_checking: SharedString,
    channel_label: SharedString,
    channel_help: SharedString,
    channel_stable: SharedString,
    channel_nightly: SharedString,
    driver_label: SharedString,
    driver_help: SharedString,
    driver_mesa_auto: SharedString,
    driver_nvidia: SharedString,
    proxy_label: SharedString,
    proxy_help: SharedString,
    optipatcher_label: SharedString,
    optipatcher_help: SharedString,
    optipatcher_supported_games: SharedString,
    target_label: SharedString,
    target_auto: SharedString,
    choose_program: SharedString,
    choose_prompt: SharedString,
    open_folder: SharedString,
    shortcut_label: SharedString,
    shortcut_help: SharedString,
    shortcut_apply_all: SharedString,
    shortcut_apply_all_tip: SharedString,
    status_installed: SharedString,
    status_not_installed: SharedString,
    status_incomplete: SharedString,
    card_main: SharedString,
    card_upscaler: SharedString,
    card_framegen: SharedString,
    dx12_upscaler_label: SharedString,
    dx12_upscaler_help: SharedString,
    dx11_upscaler_label: SharedString,
    dx11_upscaler_help: SharedString,
    upscaler_auto: SharedString,
    upscaler_xess: SharedString,
    upscaler_fsr21: SharedString,
    upscaler_fsr22: SharedString,
    upscaler_fsr31: SharedString,
    upscaler_dlss: SharedString,
    spoof_dxgi_label: SharedString,
    spoof_dxgi_help: SharedString,
    fsr4_upgrade_label: SharedString,
    fsr4_upgrade_help: SharedString,
    fg_input_label: SharedString,
    fg_input_help: SharedString,
    fg_output_label: SharedString,
    fg_output_help: SharedString,
    fg_auto: SharedString,
    fg_nofg: SharedString,
    fg_dlssg: SharedString,
    fg_fsrfg: SharedString,
    fg_xefg: SharedString,
    fg_optifg: SharedString,
    fg_nukems: SharedString,
    streamline_label: SharedString,
    streamline_help: SharedString,
    tri_auto: SharedString,
    tri_on: SharedString,
    tri_off: SharedString,
}

impl Labels {
    fn load() -> Self {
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
            target_label: t("settings.optiscaler.target.label"),
            target_auto: t("settings.optiscaler.target.auto"),
            choose_program: t("settings.optiscaler.choose_program"),
            choose_prompt: t("settings.optiscaler.choose_prompt"),
            open_folder: t("settings.optiscaler.open_folder"),
            shortcut_label: t("settings.optiscaler.shortcut.label"),
            shortcut_help: t("settings.optiscaler.shortcut.help"),
            shortcut_apply_all: t("settings.optiscaler.shortcut.apply_all"),
            shortcut_apply_all_tip: t("settings.optiscaler.defaults.shortcut_help"),
            status_installed: t("settings.optiscaler.status.installed"),
            status_not_installed: t("settings.optiscaler.status.not_installed"),
            status_incomplete: t("settings.optiscaler.status.incomplete"),
            card_main: t("settings.optiscaler.card.main"),
            card_upscaler: t("settings.optiscaler.card.upscaler"),
            card_framegen: t("settings.optiscaler.card.framegen"),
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
            fsr4_upgrade_label: t("settings.optiscaler.fsr4_upgrade.label"),
            fsr4_upgrade_help: t("settings.optiscaler.fsr4_upgrade.help"),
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
            tri_auto: t("settings.optiscaler.tri.auto"),
            tri_on: t("settings.optiscaler.tri.on"),
            tri_off: t("settings.optiscaler.tri.off"),
        }
    }
}

fn error_text(e: &anyhow::Error) -> SharedString {
    graphics_mods::error_text(e, GraphicsMod::Optiscaler)
}

fn channel_key(channel: OptiscalerChannel) -> &'static str {
    match channel {
        OptiscalerChannel::Stable => CHANNEL_STABLE,
        OptiscalerChannel::Nightly => CHANNEL_NIGHTLY,
    }
}

fn channel_from_key(key: &str) -> OptiscalerChannel {
    match key {
        CHANNEL_NIGHTLY => OptiscalerChannel::Nightly,
        _ => OptiscalerChannel::Stable,
    }
}

fn driver_key(driver: GpuDriverMode) -> &'static str {
    match driver {
        GpuDriverMode::MesaAuto => DRIVER_MESA_AUTO,
        GpuDriverMode::Nvidia => DRIVER_NVIDIA,
    }
}

fn driver_from_key(key: &str) -> GpuDriverMode {
    match key {
        DRIVER_NVIDIA => GpuDriverMode::Nvidia,
        _ => GpuDriverMode::MesaAuto,
    }
}

fn channel_items(labels: &Labels) -> Vec<ChoiceItem> {
    vec![
        ChoiceItem::new(
            SharedString::new_static(CHANNEL_STABLE),
            labels.channel_stable.clone(),
        ),
        ChoiceItem::new(
            SharedString::new_static(CHANNEL_NIGHTLY),
            labels.channel_nightly.clone(),
        ),
    ]
}

fn driver_items(labels: &Labels) -> Vec<ChoiceItem> {
    vec![
        ChoiceItem::new(
            SharedString::new_static(DRIVER_MESA_AUTO),
            labels.driver_mesa_auto.clone(),
        ),
        ChoiceItem::new(
            SharedString::new_static(DRIVER_NVIDIA),
            labels.driver_nvidia.clone(),
        ),
    ]
}

fn proxy_items() -> Vec<ChoiceItem> {
    ProxyDll::ALL
        .iter()
        .map(|dll| {
            let name = SharedString::new_static(dll.file_name());
            ChoiceItem::new(name.clone(), name)
        })
        .collect()
}

fn upscaler_label(choice: UpscalerChoice, labels: &Labels) -> SharedString {
    match choice {
        UpscalerChoice::Auto => labels.upscaler_auto.clone(),
        UpscalerChoice::Xess => labels.upscaler_xess.clone(),
        UpscalerChoice::Fsr21 => labels.upscaler_fsr21.clone(),
        UpscalerChoice::Fsr22 => labels.upscaler_fsr22.clone(),
        UpscalerChoice::Fsr31 => labels.upscaler_fsr31.clone(),
        UpscalerChoice::Dlss => labels.upscaler_dlss.clone(),
    }
}

fn dx12_upscaler_items(labels: &Labels) -> Vec<ChoiceItem> {
    UpscalerChoice::ALL_DX12
        .iter()
        .map(|&c| {
            ChoiceItem::new(
                SharedString::new_static(c.as_ini_value()),
                upscaler_label(c, labels),
            )
        })
        .collect()
}

fn dx11_upscaler_items(labels: &Labels) -> Vec<ChoiceItem> {
    UpscalerChoice::ALL_DX11_VK
        .iter()
        .map(|&c| {
            ChoiceItem::new(
                SharedString::new_static(c.as_ini_value()),
                upscaler_label(c, labels),
            )
        })
        .collect()
}

fn fg_input_items(labels: &Labels) -> Vec<ChoiceItem> {
    FgInput::ALL
        .iter()
        .map(|&c| {
            let label = match c {
                FgInput::Auto => labels.fg_auto.clone(),
                FgInput::NoFg => labels.fg_nofg.clone(),
                FgInput::Dlssg => labels.fg_dlssg.clone(),
                FgInput::FsrFg => labels.fg_fsrfg.clone(),
                FgInput::XeFg => labels.fg_xefg.clone(),
                FgInput::Nukems => labels.fg_nukems.clone(),
            };
            ChoiceItem::new(SharedString::new_static(c.as_ini_value()), label)
        })
        .collect()
}

fn fg_output_items(labels: &Labels) -> Vec<ChoiceItem> {
    FgOutput::ALL
        .iter()
        .map(|&c| {
            let label = match c {
                FgOutput::Auto => labels.fg_auto.clone(),
                FgOutput::NoFg => labels.fg_nofg.clone(),
                FgOutput::OptiFg => labels.fg_optifg.clone(),
                FgOutput::FsrFg => labels.fg_fsrfg.clone(),
                FgOutput::Nukems => labels.fg_nukems.clone(),
            };
            ChoiceItem::new(SharedString::new_static(c.as_ini_value()), label)
        })
        .collect()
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

/// Summary text under the installed OptiScaler row.
pub(crate) fn installed_help(
    status: &OptiscalerStatus,
    manifest: &Manifest,
    runner: Runner,
    global_shortcut: Option<&str>,
) -> String {
    let program = manifest
        .exe
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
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
            &[
                ("dll", &manifest.dll),
                ("program", &program),
                ("key", key_name.as_ref()),
            ],
        )
        .to_string(),
    ];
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
    if let Some(error) = &status.catalog_error {
        lines.push(t_args("settings.optiscaler.catalog_failed", &[("error", error)]).to_string());
    }
    lines.join("\n")
}

/// Summary of the executable and folder OptiScaler targets.
pub(crate) fn target_summary(
    status: &OptiscalerStatus,
    chosen_exe: Option<&Path>,
    auto_label: &SharedString,
) -> SharedString {
    let exe = chosen_exe.or_else(|| status.target_exe());
    let Some(exe) = exe else {
        return auto_label.clone();
    };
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
    t_args(
        "settings.optiscaler.target.detected",
        &[("program", &program), ("folder", &folder)],
    )
}

/// Whether the user changed options or chose another executable compared to
/// the currently installed manifest.
pub(crate) fn has_pending_changes(
    status: &OptiscalerStatus,
    config: &OptiscalerConfig,
    chosen_exe: Option<&Path>,
) -> bool {
    let Some(manifest) = &status.manifest else {
        return false;
    };
    let config_changed = status
        .installed_config()
        .is_some_and(|installed| installed != config);
    let exe_changed = chosen_exe.is_some_and(|exe| exe != manifest.exe.as_path());
    config_changed || exe_changed
}

/// The OptiScaler rows of one game.
pub(crate) struct OptiscalerPanel {
    id: GameId,
    load: Load,
    load_gen: u64,
    busy: Option<Busy>,
    step: Option<Step>,
    percent: Option<f32>,
    cancel: Option<CancellationToken>,
    config: OptiscalerConfig,
    /// Global defaults from `Settings -> Game defaults -> Performance`.
    global_config: OptiscalerConfig,
    /// Normalized global default shortcut key (`None` = Auto/Insert).
    global_shortcut: Option<String>,
    /// True once loaded from an installed manifest or modified by the user.
    config_initialized: bool,
    chosen_exe: Option<PathBuf>,
    channel_select: Entity<SelectState<Vec<ChoiceItem>>>,
    driver_select: Entity<SelectState<Vec<ChoiceItem>>>,
    proxy_select: Entity<SelectState<Vec<ChoiceItem>>>,
    dx12_upscaler_select: Entity<SelectState<Vec<ChoiceItem>>>,
    dx11_upscaler_select: Entity<SelectState<Vec<ChoiceItem>>>,
    fg_input_select: Entity<SelectState<Vec<ChoiceItem>>>,
    fg_output_select: Entity<SelectState<Vec<ChoiceItem>>>,
    key_capture: Entity<OptiscalerKeyCapture>,
    labels: Labels,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<GraphicsModsChanged> for OptiscalerPanel {}

fn resolve_default_config(defaults: &irori_core::OptiscalerDefaults) -> OptiscalerConfig {
    let mut cfg = OptiscalerConfig::from_defaults(defaults);
    if defaults.gpu_driver.trim().is_empty()
        && cfg!(target_os = "linux")
        && irori_runtime::hud::hardware_linux::cached_linux_hud_env().is_some_and(|env| {
            env.gpus
                .iter()
                .any(|g| g.vendor_id.eq_ignore_ascii_case("10de"))
        })
    {
        cfg.gpu_driver = GpuDriverMode::Nvidia;
    }
    cfg
}

impl OptiscalerPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let labels = Labels::load();
        let defaults = backend(cx).settings.app().game.optiscaler.clone();
        let global_config = resolve_default_config(&defaults);
        let global_shortcut = default_shortcut_from(&defaults);
        let config = global_config.clone();

        let channel_select = cx.new(|cx| {
            let mut s = SelectState::new(channel_items(&labels), None, window, cx);
            s.set_selected_value(
                &SharedString::new_static(channel_key(config.channel)),
                window,
                cx,
            );
            s
        });
        let driver_select = cx.new(|cx| {
            let mut s = SelectState::new(driver_items(&labels), None, window, cx);
            s.set_selected_value(
                &SharedString::new_static(driver_key(config.gpu_driver)),
                window,
                cx,
            );
            s
        });
        let proxy_select = cx.new(|cx| {
            let mut s = SelectState::new(proxy_items(), None, window, cx);
            s.set_selected_value(
                &SharedString::new_static(config.proxy_dll.file_name()),
                window,
                cx,
            );
            s
        });
        let dx12_upscaler_select = cx.new(|cx| {
            let mut s = SelectState::new(dx12_upscaler_items(&labels), None, window, cx);
            s.set_selected_value(
                &SharedString::new_static(config.dx12_upscaler.as_ini_value()),
                window,
                cx,
            );
            s
        });
        let dx11_upscaler_select = cx.new(|cx| {
            let mut s = SelectState::new(dx11_upscaler_items(&labels), None, window, cx);
            s.set_selected_value(
                &SharedString::new_static(config.dx11_upscaler.as_dx11_vk_ini_value()),
                window,
                cx,
            );
            s
        });
        let fg_input_select = cx.new(|cx| {
            let mut s = SelectState::new(fg_input_items(&labels), None, window, cx);
            s.set_selected_value(
                &SharedString::new_static(config.fg_input.as_ini_value()),
                window,
                cx,
            );
            s
        });
        let fg_output_select = cx.new(|cx| {
            let mut s = SelectState::new(fg_output_items(&labels), None, window, cx);
            s.set_selected_value(
                &SharedString::new_static(config.fg_output.as_ini_value()),
                window,
                cx,
            );
            s
        });
        let key_capture = cx.new(|cx| {
            OptiscalerKeyCapture::new(
                "optiscaler-game-shortcut",
                config.shortcut_key.clone(),
                global_shortcut.clone(),
                cx,
            )
        });

        let sub_channel = cx.subscribe_in(
            &channel_select,
            window,
            |this, _, event: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                let SelectEvent::Confirm(key) = event;
                if let Some(key) = key {
                    let next = channel_from_key(key.as_ref());
                    if this.config.channel != next {
                        this.config.channel = next;
                        this.config_initialized = true;
                        if !matches!(this.load, Load::Idle) && this.busy.is_none() {
                            this.reload(window, cx);
                        } else {
                            cx.notify();
                        }
                    }
                }
            },
        );
        let sub_driver = cx.subscribe_in(
            &driver_select,
            window,
            |this, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                let SelectEvent::Confirm(key) = event;
                if let Some(key) = key {
                    this.config.gpu_driver = driver_from_key(key.as_ref());
                    this.config_initialized = true;
                    cx.notify();
                }
            },
        );
        let sub_proxy = cx.subscribe_in(
            &proxy_select,
            window,
            |this, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                let SelectEvent::Confirm(key) = event;
                if let Some(key) = key
                    && let Some(dll) = ProxyDll::from_file_name(key.as_ref())
                {
                    this.config.proxy_dll = dll;
                    this.config_initialized = true;
                    cx.notify();
                }
            },
        );
        let sub_dx12_upscaler = cx.subscribe_in(
            &dx12_upscaler_select,
            window,
            |this, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                let SelectEvent::Confirm(key) = event;
                if let Some(key) = key
                    && let Some(choice) = UpscalerChoice::from_ini_value(key.as_ref())
                {
                    this.config.dx12_upscaler = choice;
                    this.config_initialized = true;
                    cx.notify();
                }
            },
        );
        let sub_dx11_upscaler = cx.subscribe_in(
            &dx11_upscaler_select,
            window,
            |this, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                let SelectEvent::Confirm(key) = event;
                if let Some(key) = key
                    && let Some(choice) = UpscalerChoice::from_ini_value(key.as_ref())
                {
                    this.config.dx11_upscaler = choice;
                    this.config_initialized = true;
                    cx.notify();
                }
            },
        );
        let sub_fg_input = cx.subscribe_in(
            &fg_input_select,
            window,
            |this, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                let SelectEvent::Confirm(key) = event;
                if let Some(key) = key
                    && let Some(choice) = FgInput::from_ini_value(key.as_ref())
                {
                    this.config.fg_input = choice;
                    this.config_initialized = true;
                    cx.notify();
                }
            },
        );
        let sub_fg_output = cx.subscribe_in(
            &fg_output_select,
            window,
            |this, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                let SelectEvent::Confirm(key) = event;
                if let Some(key) = key
                    && let Some(choice) = FgOutput::from_ini_value(key.as_ref())
                {
                    this.config.fg_output = choice;
                    this.config_initialized = true;
                    cx.notify();
                }
            },
        );
        let sub_key = cx.subscribe_in(
            &key_capture,
            window,
            |this, _, event: &KeyCaptured, _, cx| {
                if this.config.shortcut_key != event.0 {
                    this.config.shortcut_key = event.0.clone();
                    this.config_initialized = true;
                    cx.notify();
                }
            },
        );
        let settings_model = models(cx).settings.clone();
        let sub_settings = cx.observe_in(&settings_model, window, |this, _, window, cx| {
            this.sync_global_defaults(window, cx);
        });

        Self {
            id,
            load: Load::Idle,
            load_gen: 0,
            busy: None,
            step: None,
            percent: None,
            cancel: None,
            config,
            global_config,
            global_shortcut,
            config_initialized: false,
            chosen_exe: None,
            channel_select,
            driver_select,
            proxy_select,
            dx12_upscaler_select,
            dx11_upscaler_select,
            fg_input_select,
            fg_output_select,
            key_capture,
            labels,
            language: LanguageStamp::new(),
            _subscriptions: vec![
                sub_channel,
                sub_driver,
                sub_proxy,
                sub_dx12_upscaler,
                sub_dx11_upscaler,
                sub_fg_input,
                sub_fg_output,
                sub_key,
                sub_settings,
            ],
        }
    }

    fn sync_global_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = backend(cx).settings.app().game.optiscaler.clone();
        let next_global = resolve_default_config(&defaults);
        let next_shortcut = default_shortcut_from(&defaults);
        if self.global_config == next_global && self.global_shortcut == next_shortcut {
            return;
        }
        let channel_changed = self.config.channel != next_global.channel;
        self.global_config = next_global.clone();
        self.global_shortcut = next_shortcut.clone();
        self.key_capture
            .update(cx, |k, cx| k.set_inherited(next_shortcut, cx));
        // Before install and before any per-game edits, inherit global defaults live.
        if !self.config_initialized && self.status().is_none_or(|s| s.manifest.is_none()) {
            self.config = next_global;
            self.sync_selects(window, cx);
            if channel_changed && !matches!(self.load, Load::Idle) && self.busy.is_none() {
                self.reload(window, cx);
                return;
            }
        }
        cx.notify();
    }

    fn applies(&self, cx: &Context<Self>) -> bool {
        backend(cx)
            .game(&self.id)
            .is_some_and(|g| supports_reshade(&g))
    }

    fn title(&self, cx: &Context<Self>) -> String {
        backend(cx)
            .game(&self.id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| self.id.app_name.to_string())
    }

    /// Read the install state the first time the panel is shown.
    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, Load::Idle) && self.applies(cx) {
            self.reload(window, cx);
        }
    }

    /// Read the install state again when it was read before: another
    /// graphics mod changed it.
    pub(crate) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.load, Load::Idle) && self.busy.is_none() {
            self.reload(window, cx);
        }
    }

    fn sync_selects(&self, window: &mut Window, cx: &mut Context<Self>) {
        let channel = SharedString::new_static(channel_key(self.config.channel));
        let driver = SharedString::new_static(driver_key(self.config.gpu_driver));
        let proxy = SharedString::new_static(self.config.proxy_dll.file_name());
        let dx12_up = SharedString::new_static(self.config.dx12_upscaler.as_ini_value());
        let dx11_up = SharedString::new_static(self.config.dx11_upscaler.as_dx11_vk_ini_value());
        let fg_in = SharedString::new_static(self.config.fg_input.as_ini_value());
        let fg_out = SharedString::new_static(self.config.fg_output.as_ini_value());
        self.channel_select
            .update(cx, |s, cx| s.set_selected_value(&channel, window, cx));
        self.driver_select
            .update(cx, |s, cx| s.set_selected_value(&driver, window, cx));
        self.proxy_select
            .update(cx, |s, cx| s.set_selected_value(&proxy, window, cx));
        self.dx12_upscaler_select
            .update(cx, |s, cx| s.set_selected_value(&dx12_up, window, cx));
        self.dx11_upscaler_select
            .update(cx, |s, cx| s.set_selected_value(&dx11_up, window, cx));
        self.fg_input_select
            .update(cx, |s, cx| s.set_selected_value(&fg_in, window, cx));
        self.fg_output_select
            .update(cx, |s, cx| s.set_selected_value(&fg_out, window, cx));
        let shortcut = self.config.shortcut_key.clone();
        self.key_capture
            .update(cx, |k, cx| k.set_value(shortcut, cx));
    }

    fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.labels = Labels::load();
        let ch_items = channel_items(&self.labels);
        let dr_items = driver_items(&self.labels);
        let dx12_items = dx12_upscaler_items(&self.labels);
        let dx11_items = dx11_upscaler_items(&self.labels);
        let fg_in_items = fg_input_items(&self.labels);
        let fg_out_items = fg_output_items(&self.labels);
        let channel = SharedString::new_static(channel_key(self.config.channel));
        let driver = SharedString::new_static(driver_key(self.config.gpu_driver));
        let dx12_up = SharedString::new_static(self.config.dx12_upscaler.as_ini_value());
        let dx11_up = SharedString::new_static(self.config.dx11_upscaler.as_dx11_vk_ini_value());
        let fg_in = SharedString::new_static(self.config.fg_input.as_ini_value());
        let fg_out = SharedString::new_static(self.config.fg_output.as_ini_value());
        self.channel_select.update(cx, |s, cx| {
            s.set_items(ch_items, window, cx);
            s.set_selected_value(&channel, window, cx);
        });
        self.driver_select.update(cx, |s, cx| {
            s.set_items(dr_items, window, cx);
            s.set_selected_value(&driver, window, cx);
        });
        self.dx12_upscaler_select.update(cx, |s, cx| {
            s.set_items(dx12_items, window, cx);
            s.set_selected_value(&dx12_up, window, cx);
        });
        self.dx11_upscaler_select.update(cx, |s, cx| {
            s.set_items(dx11_items, window, cx);
            s.set_selected_value(&dx11_up, window, cx);
        });
        self.fg_input_select.update(cx, |s, cx| {
            s.set_items(fg_in_items, window, cx);
            s.set_selected_value(&fg_in, window, cx);
        });
        self.fg_output_select.update(cx, |s, cx| {
            s.set_items(fg_out_items, window, cx);
            s.set_selected_value(&fg_out, window, cx);
        });
        cx.notify();
    }

    /// Refresh only the local manifest without hitting GitHub or rescanning
    /// the game directory. Used after Apply, Enable/Disable, and Remove.
    fn reload_local(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prev = match &self.load {
            Load::Ready(s) => Some((**s).clone()),
            _ => None,
        };
        if prev.is_none() {
            self.reload(window, cx);
            return;
        }
        self.load_gen = self.load_gen.wrapping_add(1);
        let generation = self.load_gen;
        let b = backend(cx);
        let id = self.id.clone();
        let channel = self.config.channel;
        let task = irori_ui::run(cx, async move {
            b.optiscaler_local_status(&id, channel, prev).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, _, cx| {
                if this.load_gen != generation {
                    return;
                }
                match result {
                    Ok(status) => this.load = Load::Ready(Box::new(status)),
                    Err(e) => this.load = Load::Failed(error_text(&e)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load = Load::Loading;
        self.load_gen = self.load_gen.wrapping_add(1);
        let generation = self.load_gen;
        let b = backend(cx);
        let id = self.id.clone();
        let channel = self.config.channel;
        let task = irori_ui::run(cx, async move { b.optiscaler_status(&id, channel).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                if this.load_gen != generation {
                    return;
                }
                match result {
                    Ok(status) => {
                        if !this.config_initialized
                            && let Some(installed) = status.installed_config().cloned()
                        {
                            this.config_initialized = true;
                            let channel_differs = installed.channel != status.channel;
                            this.config = installed;
                            this.sync_selects(window, cx);
                            if channel_differs {
                                this.reload(window, cx);
                                return;
                            }
                        }
                        this.load = Load::Ready(Box::new(status));
                    }
                    Err(e) => this.load = Load::Failed(error_text(&e)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn status(&self) -> Option<&OptiscalerStatus> {
        match &self.load {
            Load::Ready(s) => Some(s),
            _ => None,
        }
    }

    fn target_dir(&self, status: &OptiscalerStatus, cx: &Context<Self>) -> Option<PathBuf> {
        self.chosen_exe
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| status.target_dir().map(Path::to_path_buf))
            .or_else(|| backend(cx).game(&self.id).and_then(|g| g.install_path()))
    }

    /// Install, after asking when the game has anticheat.
    fn ask_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let anticheat = self
            .status()
            .map(|s| s.anticheat.join(", "))
            .unwrap_or_default();
        let installed = self.status().is_some_and(|s| s.manifest.is_some());
        if anticheat.is_empty() || installed {
            self.install(window, cx);
            return;
        }
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t_args(
                    "settings.optiscaler.anticheat.title",
                    &[("title", &title)],
                ))
                .description(t_args(
                    "settings.optiscaler.anticheat.description",
                    &[("title", &title), ("anticheat", &anticheat)],
                ))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.optiscaler.anticheat.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.install(window, cx)).ok();
                    true
                })
        });
    }

    fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.labels.choose_prompt.clone()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(exe) = paths.into_iter().next()
            {
                this.update(cx, |this, cx| {
                    this.chosen_exe = Some(exe);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_change(true, false, window, cx);
    }

    fn apply_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_change(false, false, window, cx);
    }

    fn set_busy(&mut self, busy: Option<Busy>, cx: &mut Context<Self>) {
        self.busy = busy;
        let disabled = busy.is_some();
        self.key_capture
            .update(cx, |k, cx| k.set_disabled(disabled, cx));
    }

    /// Ask the user in a prominent centered AlertDialog whether to overwrite an
    /// unmanaged DLL already occupying the target proxy slot.
    fn confirm_overwrite_proxy(
        &mut self,
        file: String,
        kind: ExistingDllKind,
        update_version: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.title(cx);
        let desc_key = match kind {
            ExistingDllKind::Optiscaler => "settings.optiscaler.overwrite.description_optiscaler",
            ExistingDllKind::Reshade => "settings.optiscaler.overwrite.description_reshade",
            ExistingDllKind::Unknown => "settings.optiscaler.overwrite.description_unknown",
        };
        let description = t_args(desc_key, &[("file", &file), ("title", &title)]);
        let dialog_title = t_args("settings.optiscaler.overwrite.title", &[("file", &file)]);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let this = this.clone();
            let warning = cx.theme().warning;
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(warning))
                .title(dialog_title.clone())
                .description(description.clone())
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.optiscaler.overwrite.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let this = this.clone();
                    let handle = window.window_handle();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.run_change(update_version, true, window, cx)
                            });
                        });
                    });
                    true
                })
        });
    }

    fn run_change(
        &mut self,
        update_version: bool,
        overwrite_proxy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(Busy::Installing), cx);
        self.step = None;
        self.percent = None;
        let cancel = CancellationToken::new();
        self.cancel = Some(cancel.clone());
        let (step, progress, mut rx) = progress_channel();
        let b = backend(cx);
        let id = self.id.clone();
        let chosen_for_inspect = self.chosen_exe.clone();
        let params = OptiscalerInstallParams {
            config: self.config.clone(),
            chosen_exe: self.chosen_exe.clone(),
            overwrite_proxy,
        };
        let task = irori_ui::run(cx, async move {
            if update_version {
                b.install_optiscaler(&id, params, step, progress, cancel)
                    .await
            } else {
                b.configure_optiscaler(&id, params, step, progress, cancel)
                    .await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(report) = rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match report {
                        Report::Step(s) => {
                            this.step = Some(s);
                            this.percent = None;
                        }
                        Report::Percent(p) => this.percent = p,
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let title = self.title(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                this.cancel = None;
                this.step = None;
                match result {
                    Ok(_) => {
                        this.chosen_exe = None;
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.optiscaler.installed_notice",
                                &[("title", &title)],
                            )),
                            cx,
                        );
                    }
                    Err(e) if irori_runtime::is_cancelled(&e) => window.push_notification(
                        Notification::info(t("settings.optiscaler.cancelled")),
                        cx,
                    ),
                    Err(e)
                        if !overwrite_proxy
                            && matches!(
                                ReshadeError::of(&e),
                                Some(ReshadeError::DllTaken { .. })
                            ) =>
                    {
                        let file = match ReshadeError::of(&e) {
                            Some(ReshadeError::DllTaken { name }) => name.clone(),
                            _ => this.config.proxy_dll.file_name().to_string(),
                        };
                        let b = backend(cx);
                        let id = this.id.clone();
                        let chosen = chosen_for_inspect.clone();
                        let file_for_inspect = file.clone();
                        let inspect = irori_ui::run(cx, async move {
                            Ok(
                                b.inspect_optiscaler_conflict(&id, &file_for_inspect, chosen)
                                    .await,
                            )
                        });
                        cx.spawn_in(window, async move |this, cx| {
                            let kind = inspect.await.unwrap_or(ExistingDllKind::Unknown);
                            let _ = this.update_in(cx, |this, window, cx| {
                                this.confirm_overwrite_proxy(
                                    file,
                                    kind,
                                    update_version,
                                    window,
                                    cx,
                                );
                            });
                        })
                        .detach();
                        return;
                    }
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e))
                            .title(t("settings.optiscaler.install_failed")),
                        cx,
                    ),
                }
                if update_version {
                    this.reload(window, cx);
                } else {
                    this.reload_local(window, cx);
                }
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn set_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(Busy::Toggling), cx);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(
            cx,
            async move { b.set_optiscaler_enabled(&id, enabled).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                        cx,
                    );
                }
                this.reload_local(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t_args(
                    "settings.optiscaler.remove.title",
                    &[("title", &title)],
                ))
                .description(t("settings.optiscaler.remove.description"))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.optiscaler.remove.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.remove(window, cx)).ok();
                    true
                })
        });
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(Busy::Removing), cx);
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move { b.remove_optiscaler(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                match result {
                    Ok(report) => {
                        this.chosen_exe = None;
                        let removed =
                            t_args("settings.optiscaler.removed_notice", &[("title", &title)]);
                        window.push_notification(removed_notification(removed, &report), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                        cx,
                    ),
                }
                this.reload_local(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn apply_shortcut_to_all_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_opt = self.config.shortcut_key.clone();
        let next_str = next_opt.clone().unwrap_or_default();
        let b = backend(cx);
        b.settings
            .update_app(|app| app.game.optiscaler.shortcut_key = next_str);
        self.global_shortcut = next_opt.clone();
        self.key_capture
            .update(cx, |k, cx| k.set_inherited(next_opt.clone(), cx));
        let key_name = vk_display_name(next_opt.as_deref().unwrap_or(""));
        let task = irori_ui::run(cx, async move {
            b.sync_global_optiscaler_shortcut(next_opt).await
        });
        cx.spawn_in(window, async move |_, cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(_) => window.push_notification(
                    Notification::success(t_args(
                        "settings.optiscaler.shortcut.applied_all",
                        &[("key", key_name.as_ref())],
                    )),
                    cx,
                ),
                Err(e) => window.push_notification(
                    Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                    cx,
                ),
            });
        })
        .detach();
        cx.notify();
    }

    fn render_installing(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut text = self
            .step
            .map(step_text)
            .unwrap_or_else(|| self.labels.step_checking.clone())
            .to_string();
        if let Some(p) = self.percent {
            text = format!("{text} {}%", p.round() as u32);
        }
        let row = RowState {
            label: self.labels.label.clone(),
            help: text.into(),
            ..Default::default()
        };
        let cancel = Button::new("optiscaler-cancel")
            .outline()
            .label(self.labels.cancel.clone())
            .disabled(self.cancel.as_ref().is_none_or(|c| c.is_cancelled()))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(c) = &this.cancel {
                    c.cancel();
                }
                cx.notify();
            }));
        let control = h_flex()
            .gap_2()
            .child(Button::new("optiscaler-installing").ghost().loading(true))
            .child(cancel)
            .into_any_element();
        field_row(row, control, cx).into_any_element()
    }

    fn render_status_row(&self, status: &OptiscalerStatus, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let (primary, muted_fg, danger, radius) = {
            let t = cx.theme();
            (t.primary, t.muted_foreground, t.danger, t.radius)
        };

        let emblem = div()
            .size(px(38.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius)
            .bg(primary.opacity(0.14))
            .border_1()
            .border_color(primary.opacity(0.32))
            .text_color(primary)
            .child(Icon::new(IconName::Sparkles).small());

        match &status.manifest {
            Some(manifest) => {
                let incomplete = !manifest.complete;
                let title = t_args(
                    "settings.optiscaler.installed_label",
                    &[("version", &manifest.version)],
                );
                let help: SharedString = installed_help(
                    status,
                    manifest,
                    self.id.runner,
                    self.global_shortcut.as_deref(),
                )
                .into();
                let status_tag = if incomplete {
                    Tag::danger()
                        .xsmall()
                        .child(self.labels.status_incomplete.clone())
                } else {
                    Tag::primary()
                        .xsmall()
                        .child(self.labels.status_installed.clone())
                };
                let toggle =
                    Switch::new("optiscaler-enabled")
                        .checked(manifest.enabled)
                        .disabled(busy || incomplete)
                        .accessibility_label(self.labels.enabled.clone())
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            this.set_enabled(*on, window, cx)
                        }));
                let channel_changed = manifest
                    .optiscaler
                    .as_ref()
                    .is_some_and(|installed| installed.channel != self.config.channel);
                let update = status
                    .update_available()
                    .then(|| status.latest.as_ref().map(|r| r.version.clone()))
                    .flatten()
                    .filter(|_| !incomplete);
                // Show Apply even when an update is available so changing
                // options never silently upgrades the installed OptiScaler version.
                let pending = !incomplete
                    && !channel_changed
                    && has_pending_changes(status, &self.config, self.chosen_exe.as_deref());

                let actions =
                    h_flex()
                        .flex_wrap()
                        .flex_shrink_0()
                        .gap_2()
                        .items_center()
                        .when(pending, |row| {
                            row.child(
                                Button::new("optiscaler-apply")
                                    .primary()
                                    .small()
                                    .label(self.labels.apply.clone())
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_config(window, cx)
                                    })),
                            )
                        })
                        .when_some(update, |row, latest| {
                            row.child(
                                Button::new("optiscaler-update")
                                    .outline()
                                    .small()
                                    .label(t_args(
                                        "settings.optiscaler.update",
                                        &[("version", &latest)],
                                    ))
                                    .disabled(busy)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.install(window, cx)),
                                    ),
                            )
                        })
                        .child(
                            Button::new("optiscaler-remove")
                                .ghost()
                                .small()
                                .label(self.labels.remove.clone())
                                .loading(self.busy == Some(Busy::Removing))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_remove(window, cx)
                                })),
                        )
                        .when(!incomplete, |row| row.child(toggle));

                group_panel(cx)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .px_4()
                            .py_3p5()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(rems(16.))
                                    .items_start()
                                    .gap_3()
                                    .child(emblem)
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .child(title),
                                                    )
                                                    .child(status_tag),
                                            )
                                            .child(div().text_xs().text_color(muted_fg).child(help))
                                            .when(incomplete, |col| {
                                                col.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(danger)
                                                        .child(self.labels.incomplete.clone()),
                                                )
                                            }),
                                    ),
                            )
                            .child(actions),
                    )
                    .into_any_element()
            }
            None => {
                let help: SharedString =
                    not_installed_help(status, &self.config, self.global_shortcut.as_deref())
                        .into();
                let install_btn = Button::new("optiscaler-install")
                    .primary()
                    .small()
                    .icon(IconName::Download)
                    .label(self.labels.install.clone())
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.ask_install(window, cx)));

                group_panel(cx)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .px_4()
                            .py_3p5()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(rems(16.))
                                    .items_start()
                                    .gap_3()
                                    .child(emblem)
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .child(self.labels.label.clone()),
                                                    )
                                                    .child(
                                                        Tag::secondary().xsmall().outline().child(
                                                            self.labels
                                                                .status_not_installed
                                                                .clone(),
                                                        ),
                                                    ),
                                            )
                                            .child(
                                                div().text_xs().text_color(muted_fg).child(help),
                                            ),
                                    ),
                            )
                            .child(div().flex_shrink_0().child(install_btn)),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_ready(&self, status: &OptiscalerStatus, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let (border, muted_fg, primary) = {
            let t = cx.theme();
            (t.border, t.muted_foreground, t.primary)
        };

        let reset_btn = |id: &'static str,
                         overridden: bool,
                         on_reset: fn(&mut Self, &mut Window, &mut Context<Self>),
                         cx: &mut Context<Self>|
         -> Option<AnyElement> {
            overridden.then(|| {
                Button::new(ElementId::Name(id.into()))
                    .ghost()
                    .xsmall()
                    .icon(IconName::RotateCcw)
                    .tooltip(t("settings.field.use_default"))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| on_reset(this, window, cx)))
                    .into_any_element()
            })
        };

        let bento_card = |icon: IconName, title: SharedString, body: gpui_kit::Div, cx: &App| {
            div().flex_1().min_w(rems(20.5)).child(
                group_panel(cx)
                    .h_full()
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2p5()
                            .border_b_1()
                            .border_color(border)
                            .child(Icon::new(icon).xsmall().flex_shrink_0().text_color(primary))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .child(title),
                            ),
                    )
                    .child(body),
            )
        };

        let stacked_field = |label: SharedString,
                             help: SharedString,
                             reset: Option<AnyElement>,
                             control: AnyElement| {
            v_flex()
                .w_full()
                .gap_1p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_xs().font_semibold().child(label))
                        .children(reset),
                )
                .child(control)
                .child(div().text_xs().text_color(muted_fg).child(help))
        };

        let switch_field = |label: SharedString,
                            help: SharedString,
                            reset: Option<AnyElement>,
                            control: AnyElement| {
            v_flex()
                .w_full()
                .pt_2p5()
                .border_t_1()
                .border_color(border.opacity(0.65))
                .gap_1()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x_2()
                        .gap_y_1p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(div().text_xs().font_semibold().child(label))
                                .children(reset),
                        )
                        .child(div().flex_shrink_0().child(control)),
                )
                .child(div().text_xs().text_color(muted_fg).child(help))
        };

        // Card 1: Main
        let can_apply_all = self.config.shortcut_key != self.global_shortcut;
        let main_body = v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .child(stacked_field(
                self.labels.channel_label.clone(),
                self.labels.channel_help.clone(),
                reset_btn(
                    "optiscaler-reset-channel",
                    self.config.channel != self.global_config.channel,
                    |this, window, cx| {
                        let next = this.global_config.channel;
                        this.config.channel = next;
                        this.sync_selects(window, cx);
                        if !matches!(this.load, Load::Idle) && this.busy.is_none() {
                            this.reload(window, cx);
                        } else {
                            cx.notify();
                        }
                    },
                    cx,
                ),
                Select::new(&self.channel_select)
                    .id("optiscaler-channel")
                    .accessibility_label(self.labels.channel_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(stacked_field(
                self.labels.driver_label.clone(),
                self.labels.driver_help.clone(),
                reset_btn(
                    "optiscaler-reset-driver",
                    self.config.gpu_driver != self.global_config.gpu_driver,
                    |this, window, cx| {
                        this.config.gpu_driver = this.global_config.gpu_driver;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.driver_select)
                    .id("optiscaler-gpu-driver")
                    .accessibility_label(self.labels.driver_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(stacked_field(
                self.labels.proxy_label.clone(),
                self.labels.proxy_help.clone(),
                reset_btn(
                    "optiscaler-reset-proxy",
                    self.config.proxy_dll != self.global_config.proxy_dll,
                    |this, window, cx| {
                        this.config.proxy_dll = this.global_config.proxy_dll;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.proxy_select)
                    .id("optiscaler-proxy-dll")
                    .accessibility_label(self.labels.proxy_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(border.opacity(0.65))
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_x_2()
                            .gap_y_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(self.labels.optipatcher_label.clone()),
                                    )
                                    .child(
                                        Button::new("optiscaler-optipatcher-games")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::ExternalLink)
                                            .accessibility_label(
                                                self.labels.optipatcher_supported_games.clone(),
                                            )
                                            .tooltip(
                                                self.labels.optipatcher_supported_games.clone(),
                                            )
                                            .on_click(|_, _, cx| {
                                                cx.open_url(OPTIPATCHER_SUPPORTED_GAMES_URL);
                                            }),
                                    )
                                    .children(reset_btn(
                                        "optiscaler-reset-optipatcher",
                                        self.config.enable_optipatcher
                                            != self.global_config.enable_optipatcher,
                                        |this, _, cx| {
                                            this.config.enable_optipatcher =
                                                this.global_config.enable_optipatcher;
                                            cx.notify();
                                        },
                                        cx,
                                    )),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Switch::new("optiscaler-optipatcher")
                                        .checked(self.config.enable_optipatcher)
                                        .disabled(busy)
                                        .accessibility_label(self.labels.optipatcher_label.clone())
                                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                                            this.config.enable_optipatcher = *on;
                                            this.config_initialized = true;
                                            cx.notify();
                                        })),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(self.labels.optipatcher_help.clone()),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(border.opacity(0.65))
                    .gap_1p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(self.labels.shortcut_label.clone()),
                            )
                            .when(can_apply_all, |row| {
                                row.child(
                                    Button::new("optiscaler-shortcut-apply-all")
                                        .ghost()
                                        .xsmall()
                                        .label(self.labels.shortcut_apply_all.clone())
                                        .tooltip(self.labels.shortcut_apply_all_tip.clone())
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_shortcut_to_all_games(window, cx)
                                        })),
                                )
                            }),
                    )
                    .child(self.key_capture.clone())
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(self.labels.shortcut_help.clone()),
                    ),
            );

        // Card 2: Upscaler
        let spoof_dxgi_group = ButtonGroup::new("optiscaler-spoof-dxgi")
            .outline()
            .xsmall()
            .child(
                Button::new("optiscaler-spoof-dxgi-auto")
                    .label(self.labels.tri_auto.clone())
                    .disabled(busy)
                    .selected(self.config.spoof_dxgi.is_none()),
            )
            .child(
                Button::new("optiscaler-spoof-dxgi-on")
                    .label(self.labels.tri_on.clone())
                    .disabled(busy)
                    .selected(self.config.spoof_dxgi == Some(true)),
            )
            .child(
                Button::new("optiscaler-spoof-dxgi-off")
                    .label(self.labels.tri_off.clone())
                    .disabled(busy)
                    .selected(self.config.spoof_dxgi == Some(false)),
            )
            .on_click(cx.listener(|this, clicked: &Vec<usize>, _, cx| {
                this.config.spoof_dxgi = match clicked.first().copied() {
                    Some(1) => Some(true),
                    Some(2) => Some(false),
                    _ => None,
                };
                this.config_initialized = true;
                cx.notify();
            }));

        let upscaler_body = v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .child(stacked_field(
                self.labels.dx12_upscaler_label.clone(),
                self.labels.dx12_upscaler_help.clone(),
                reset_btn(
                    "optiscaler-reset-dx12-upscaler",
                    self.config.dx12_upscaler != UpscalerChoice::Auto,
                    |this, window, cx| {
                        this.config.dx12_upscaler = UpscalerChoice::Auto;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.dx12_upscaler_select)
                    .id("optiscaler-dx12-upscaler")
                    .accessibility_label(self.labels.dx12_upscaler_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(stacked_field(
                self.labels.dx11_upscaler_label.clone(),
                self.labels.dx11_upscaler_help.clone(),
                reset_btn(
                    "optiscaler-reset-dx11-upscaler",
                    self.config.dx11_upscaler != UpscalerChoice::Auto,
                    |this, window, cx| {
                        this.config.dx11_upscaler = UpscalerChoice::Auto;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.dx11_upscaler_select)
                    .id("optiscaler-dx11-upscaler")
                    .accessibility_label(self.labels.dx11_upscaler_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(switch_field(
                self.labels.spoof_dxgi_label.clone(),
                self.labels.spoof_dxgi_help.clone(),
                reset_btn(
                    "optiscaler-reset-spoof-dxgi",
                    self.config.spoof_dxgi.is_some(),
                    |this, _, cx| {
                        this.config.spoof_dxgi = None;
                        cx.notify();
                    },
                    cx,
                ),
                spoof_dxgi_group.into_any_element(),
            ))
            .when(cfg!(target_os = "linux"), |col| {
                col.child(switch_field(
                    self.labels.fsr4_upgrade_label.clone(),
                    self.labels.fsr4_upgrade_help.clone(),
                    reset_btn(
                        "optiscaler-reset-fsr4-upgrade",
                        self.config.fsr4_upgrade,
                        |this, _, cx| {
                            this.config.fsr4_upgrade = false;
                            cx.notify();
                        },
                        cx,
                    ),
                    Switch::new("optiscaler-fsr4-upgrade")
                        .checked(self.config.fsr4_upgrade)
                        .disabled(busy)
                        .accessibility_label(self.labels.fsr4_upgrade_label.clone())
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.config.fsr4_upgrade = *on;
                            this.config_initialized = true;
                            cx.notify();
                        }))
                        .into_any_element(),
                ))
            });

        // Card 3: Frame generation
        let streamline_group = ButtonGroup::new("optiscaler-streamline-spoofing")
            .outline()
            .xsmall()
            .child(
                Button::new("optiscaler-streamline-auto")
                    .label(self.labels.tri_auto.clone())
                    .disabled(busy)
                    .selected(self.config.streamline_spoofing.is_none()),
            )
            .child(
                Button::new("optiscaler-streamline-on")
                    .label(self.labels.tri_on.clone())
                    .disabled(busy)
                    .selected(self.config.streamline_spoofing == Some(true)),
            )
            .child(
                Button::new("optiscaler-streamline-off")
                    .label(self.labels.tri_off.clone())
                    .disabled(busy)
                    .selected(self.config.streamline_spoofing == Some(false)),
            )
            .on_click(cx.listener(|this, clicked: &Vec<usize>, _, cx| {
                this.config.streamline_spoofing = match clicked.first().copied() {
                    Some(1) => Some(true),
                    Some(2) => Some(false),
                    _ => None,
                };
                this.config_initialized = true;
                cx.notify();
            }));

        let framegen_body = v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .child(stacked_field(
                self.labels.fg_input_label.clone(),
                self.labels.fg_input_help.clone(),
                reset_btn(
                    "optiscaler-reset-fg-input",
                    self.config.fg_input != FgInput::Auto,
                    |this, window, cx| {
                        this.config.fg_input = FgInput::Auto;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.fg_input_select)
                    .id("optiscaler-fg-input")
                    .accessibility_label(self.labels.fg_input_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(stacked_field(
                self.labels.fg_output_label.clone(),
                self.labels.fg_output_help.clone(),
                reset_btn(
                    "optiscaler-reset-fg-output",
                    self.config.fg_output != FgOutput::Auto,
                    |this, window, cx| {
                        this.config.fg_output = FgOutput::Auto;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.fg_output_select)
                    .id("optiscaler-fg-output")
                    .accessibility_label(self.labels.fg_output_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(switch_field(
                self.labels.streamline_label.clone(),
                self.labels.streamline_help.clone(),
                reset_btn(
                    "optiscaler-reset-streamline",
                    self.config.streamline_spoofing.is_some(),
                    |this, _, cx| {
                        this.config.streamline_spoofing = None;
                        cx.notify();
                    },
                    cx,
                ),
                streamline_group.into_any_element(),
            ));

        let bento_grid = h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap_3()
            .child(bento_card(
                IconName::SlidersVertical,
                self.labels.card_main.clone(),
                main_body,
                cx,
            ))
            .child(bento_card(
                IconName::Gpu,
                self.labels.card_upscaler.clone(),
                upscaler_body,
                cx,
            ))
            .child(bento_card(
                IconName::Layers,
                self.labels.card_framegen.clone(),
                framegen_body,
                cx,
            ));

        // Footer card: Game program & folder
        let target_folder = self.target_dir(status, cx);
        let open_folder_btn = {
            let folder = target_folder.clone();
            Button::new("optiscaler-open-folder")
                .ghost()
                .small()
                .icon(IconName::FolderOpen)
                .label(self.labels.open_folder.clone())
                .disabled(folder.is_none())
                .on_click(move |_, _, cx| {
                    if let Some(dir) = &folder {
                        cx.open_with_system(dir);
                    }
                })
        };
        let target_card = group_panel(cx).child(field_row(
            RowState {
                label: self.labels.target_label.clone(),
                help: target_summary(status, self.chosen_exe.as_deref(), &self.labels.target_auto),
                ..Default::default()
            },
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new("optiscaler-choose")
                        .outline()
                        .small()
                        .label(self.labels.choose_program.clone())
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.choose_program(window, cx)),
                        ),
                )
                .child(open_folder_btn)
                .into_any_element(),
            cx,
        ));

        v_flex()
            .w_full()
            .gap_3()
            .child(self.render_status_row(status, cx))
            .child(bento_grid)
            .child(target_card)
            .into_any_element()
    }
}

impl Render for OptiscalerPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                this.refresh_language(window, cx);
            });
        }
        if !self.applies(cx) {
            return div()
                .py_3()
                .child(muted(self.labels.unsupported.clone(), cx))
                .into_any_element();
        }
        let body: AnyElement = if self.busy == Some(Busy::Installing) {
            group_panel(cx)
                .child(self.render_installing(cx))
                .into_any_element()
        } else {
            match &self.load {
                Load::Idle | Load::Loading => group_panel(cx)
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .child(muted(self.labels.checking.clone(), cx)),
                    )
                    .into_any_element(),
                Load::Failed(e) => {
                    let row = RowState {
                        label: self.labels.label.clone(),
                        error: Some(e.clone()),
                        ..Default::default()
                    };
                    let retry = Button::new("optiscaler-retry")
                        .outline()
                        .small()
                        .label(self.labels.try_again.clone())
                        .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx)))
                        .into_any_element();
                    group_panel(cx)
                        .child(field_row(row, retry, cx))
                        .into_any_element()
                }
                Load::Ready(status) => self.render_ready(status, cx),
            }
        };
        v_flex().w_full().pt_2().child(body).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use irori_reshade::{Api, Detection, Machine, ReshadeError};

    use super::*;

    fn sample_manifest(config: OptiscalerConfig) -> Manifest {
        Manifest {
            kind: GraphicsMod::Optiscaler,
            version: "v0.7.9".into(),
            exe: PathBuf::from("/games/Foo/Binaries/Win64/Foo-Win64-Shipping.exe"),
            machine: Machine::X64,
            api: Api::Dxgi,
            dll: config.proxy_dll.file_name().into(),
            dir: PathBuf::from("/games/Foo/Binaries/Win64"),
            enabled: true,
            complete: true,
            overrides: vec!["dxgi".into(), "nvapi64".into()],
            files: Vec::new(),
            created_dirs: Vec::new(),
            addon: false,
            source: None,
            optiscaler: Some(config),
        }
    }

    #[test]
    fn key_conversions_round_trip() {
        assert_eq!(
            channel_from_key(channel_key(OptiscalerChannel::Stable)),
            OptiscalerChannel::Stable
        );
        assert_eq!(
            channel_from_key(channel_key(OptiscalerChannel::Nightly)),
            OptiscalerChannel::Nightly
        );
        assert_eq!(
            driver_from_key(driver_key(GpuDriverMode::MesaAuto)),
            GpuDriverMode::MesaAuto
        );
        assert_eq!(
            driver_from_key(driver_key(GpuDriverMode::Nvidia)),
            GpuDriverMode::Nvidia
        );
        assert_eq!(proxy_items().len(), ProxyDll::ALL.len());
    }

    #[test]
    fn pending_changes_tracks_config_and_executable() {
        let base = OptiscalerConfig::default();
        let status = OptiscalerStatus {
            manifest: Some(sample_manifest(base.clone())),
            ..Default::default()
        };
        assert!(!has_pending_changes(&status, &base, None));

        let mut modified = base.clone();
        modified.enable_optipatcher = true;
        assert!(has_pending_changes(&status, &modified, None));

        let mut upscaler_mod = base.clone();
        upscaler_mod.dx12_upscaler = UpscalerChoice::Fsr31;
        assert!(has_pending_changes(&status, &upscaler_mod, None));

        let mut fg_mod = base.clone();
        fg_mod.fg_output = FgOutput::OptiFg;
        assert!(has_pending_changes(&status, &fg_mod, None));

        let mut fsr4_mod = base.clone();
        fsr4_mod.fsr4_upgrade = true;
        assert!(has_pending_changes(&status, &fsr4_mod, None));

        let same_exe = PathBuf::from("/games/Foo/Binaries/Win64/Foo-Win64-Shipping.exe");
        assert!(!has_pending_changes(&status, &base, Some(&same_exe)));

        let other_exe = PathBuf::from("/games/Foo/Other.exe");
        assert!(has_pending_changes(&status, &base, Some(&other_exe)));
    }

    #[test]
    fn target_summary_prefers_chosen_then_detected_then_auto() {
        crate::i18n::register();
        let auto = t("settings.optiscaler.target.auto");
        let mut status = OptiscalerStatus::default();
        assert_eq!(target_summary(&status, None, &auto), auto);

        status.detected = Some(Detection {
            exe: PathBuf::from("/games/Foo/Binaries/Win64/Foo.exe"),
            dir: PathBuf::from("/games/Foo/Binaries/Win64"),
            machine: Machine::X64,
            api: Some(Api::Dxgi),
            dll: Some("dxgi.dll".into()),
            searched: false,
            banned: None,
        });
        let detected = target_summary(&status, None, &auto);
        assert!(detected.contains("Foo.exe"), "{detected}");
        assert!(detected.contains("/games/Foo/Binaries/Win64"), "{detected}");

        let chosen = PathBuf::from("/games/Foo/Custom/Alt.exe");
        let summary = target_summary(&status, Some(&chosen), &auto);
        assert!(summary.contains("Alt.exe"), "{summary}");
        assert!(summary.contains("/games/Foo/Custom"), "{summary}");
    }

    #[test]
    fn installed_help_mentions_dll_overrides_and_catalog_errors() {
        crate::i18n::register();
        let cfg = OptiscalerConfig {
            gpu_driver: GpuDriverMode::Nvidia,
            shortcut_key: Some("0x2E".into()),
            ..Default::default()
        };
        let manifest = sample_manifest(cfg);
        let status = OptiscalerStatus {
            manifest: Some(manifest.clone()),
            catalog_error: Some("offline".into()),
            ..Default::default()
        };
        let help = installed_help(&status, &manifest, Runner::Sideload, None);
        assert!(help.contains("dxgi.dll"), "{help}");
        assert!(help.contains("Foo-Win64-Shipping.exe"), "{help}");
        assert!(help.contains("Delete"), "{help}");
        assert!(help.contains("offline"), "{help}");
        if !cfg!(target_os = "windows") {
            assert!(help.contains("dxgi.dll, nvapi64.dll"), "{help}");
        }
        if cfg!(target_os = "linux") {
            assert!(help.contains("PROTON_ENABLE_NVAPI=1"), "{help}");
        }

        let steam_help = installed_help(&status, &manifest, Runner::Steam, None);
        if !cfg!(target_os = "windows") {
            assert!(steam_help.contains("Proton"), "{steam_help}");
            assert!(
                !steam_help.contains("PROTON_ENABLE_NVAPI=1"),
                "{steam_help}"
            );
        }

        // Inherited global shortcut key is shown when manifest has no per-game override.
        let mut inherited_manifest = manifest;
        inherited_manifest.optiscaler.as_mut().unwrap().shortcut_key = None;
        let inherited_help =
            installed_help(&status, &inherited_manifest, Runner::Sideload, Some("0x24"));
        assert!(inherited_help.contains("Home"), "{inherited_help}");
    }

    #[test]
    fn dll_taken_error_suggests_alternative_proxies() {
        crate::i18n::register();
        let err = anyhow::Error::new(ReshadeError::DllTaken {
            name: "dxgi.dll".into(),
        });
        let text = error_text(&err);
        assert!(text.contains("dxgi.dll"), "{text}");
        assert!(text.contains("winmm.dll"), "{text}");
        assert!(text.contains("version.dll"), "{text}");
        assert!(text.contains("OptiScaler.asi"), "{text}");
    }

    #[test]
    fn unsupported_arch_error_mentions_optiscaler_not_reshade() {
        crate::i18n::register();
        let err = anyhow::Error::new(ReshadeError::UnsupportedArch);
        let optiscaler_text = error_text(&err);
        assert!(optiscaler_text.contains("OptiScaler"), "{optiscaler_text}");
        assert!(optiscaler_text.contains("64-bit"), "{optiscaler_text}");
        assert!(
            !optiscaler_text.contains("ReShade"),
            "OptiScaler arch error should not mention ReShade: {optiscaler_text}"
        );

        let reshade_text = crate::graphics_mods::error_text(&err, GraphicsMod::Reshade);
        assert!(reshade_text.contains("ReShade"), "{reshade_text}");
    }

    #[test]
    fn optiscaler_steps_have_localized_text() {
        crate::i18n::register();
        for step in [
            Step::DownloadingOptiscaler,
            Step::DownloadingFakenvapi,
            Step::DownloadingOptipatcher,
        ] {
            let text = step_text(step);
            assert!(!text.is_empty(), "{step:?} returned empty text");
        }
    }

    #[test]
    fn not_installed_help_follows_active_shortcut_key() {
        crate::i18n::register();
        let status = OptiscalerStatus::default();
        let mut cfg = OptiscalerConfig::default();

        let default_help = not_installed_help(&status, &cfg, None);
        assert!(default_help.contains("Insert"), "{default_help}");
        assert!(!default_help.contains("FakeNVAPI"), "{default_help}");
        assert!(!default_help.contains("GitHub"), "{default_help}");

        let inherited_help = not_installed_help(&status, &cfg, Some("0x24"));
        assert!(inherited_help.contains("Home"), "{inherited_help}");
        assert!(!inherited_help.contains("Insert"), "{inherited_help}");

        cfg.shortcut_key = Some("0x2E".into());
        let override_help = not_installed_help(&status, &cfg, Some("0x24"));
        assert!(override_help.contains("Delete"), "{override_help}");
        assert!(!override_help.contains("Insert"), "{override_help}");
        assert!(!override_help.contains("Home"), "{override_help}");

        let err_status = OptiscalerStatus {
            catalog_error: Some("offline".into()),
            ..Default::default()
        };
        let err_help = not_installed_help(&err_status, &cfg, None);
        assert!(err_help.contains("Delete"), "{err_help}");
        assert!(err_help.contains("offline"), "{err_help}");

        let labels = Labels::load();
        assert!(!labels.channel_help.contains("optiscaler/OptiScaler"));
        assert!(!labels.driver_help.contains("FakeNVAPI"));
        assert!(!labels.optipatcher_help.contains("OptiPatcher.asi"));
        assert!(!labels.shortcut_help.contains("ShortcutKey"));
    }

    #[test]
    fn optiscaler_and_replay_route_ids_open_dedicated_sections() {
        assert_eq!(
            crate::game_view::GameSection::from_id("optiscaler"),
            Some(crate::game_view::GameSection::Optiscaler)
        );
        assert_eq!(
            crate::game_view::GameSection::from_id("replay"),
            Some(crate::game_view::GameSection::Replay)
        );
        assert_eq!(
            crate::game_view::GameSection::from_id("hud"),
            Some(crate::game_view::GameSection::PerformanceHud)
        );
    }
}

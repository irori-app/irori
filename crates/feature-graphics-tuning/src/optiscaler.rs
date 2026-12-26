//! Per-game OptiScaler setup, staged visual settings and install management.
//! The frame generation editor is also embedded in the external layer panel.

use irori_services_media_tuning::MediaTuningServiceExt as _;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window,
    div, rems,
};
use irori_core::process::CancellationToken;
use irori_core::{GameId, GameSettings, Runner};
use irori_reshade::optiscaler::{
    FgInput, FgOutput, Fsr4GpuMode, GpuDriverMode, LowLatencyOutput, OptiscalerChannel,
    OptiscalerConfig, ProxyDll, UpscalerChoice, default_shortcut_from,
};
use irori_reshade::optiscaler_keys::vk_display_name;
use irori_reshade::{ExistingDllKind, GraphicsMod, Manifest, ReshadeError, Step};
use irori_services_media_tuning::{OptiscalerInstallParams, OptiscalerStatus, supports_reshade};
use irori_ui::UiColors;
use irori_ui::components::{
    CapsuleBtn, HeroStatusCard, Pill, PillTone, SectionCard, divided_stack,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::settings_widgets::{
    ChoiceItem, RowState, SegmentedOption, capsule_choice, capsule_input_shell, field_row,
    group_panel, muted,
};
use irori_ui::{backend, models};

pub use irori_ui::hooks::OptiLane;

use crate::graphics_mods::{
    self, GraphicsModsChanged, Report, progress_channel, removed_notification, step_text,
};
use crate::optiscaler_key::{KeyCaptured, OptiscalerKeyCapture};

fn error_text(e: &anyhow::Error) -> SharedString {
    graphics_mods::error_text(e, GraphicsMod::Optiscaler)
}

const OPTIPATCHER_SUPPORTED_GAMES_URL: &str =
    "https://github.com/optiscaler/OptiPatcher/blob/main/GameSupport.md";
const ANR_FG_WEBSITE_URL: &str = "https://apexcompute.com/neural-rendering";

/// Emitted when the user clicks the cross-tab shortcut to open `Frame gen`.
pub(crate) struct OpenFrameGenRequested;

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

use self::labels::*;
mod switching;

pub struct OptiscalerPanel {
    id: GameId,
    load: Load,
    load_gen: u64,
    local_manifest: Option<Manifest>,
    probing_manifest: bool,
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
    active_lane: Option<OptiLane>,
    setup_open: bool,
    files_open: bool,
    preinstall_open: bool,
    // Temporary manual choices and the last applied snapshot for Discard.
    manual_fg: Option<(FgInput, FgOutput)>,
    saved_manual_fg: Option<(FgInput, FgOutput)>,
    chosen_exe: Option<PathBuf>,
    proxy_select: Entity<SelectState<Vec<ChoiceItem>>>,
    key_capture: Entity<OptiscalerKeyCapture>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<GraphicsModsChanged> for OptiscalerPanel {}
impl EventEmitter<OpenFrameGenRequested> for OptiscalerPanel {}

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

/// Name of the active Linux frame generation engine in `settings`, if any.
pub(crate) fn active_frame_gen_engine_name(settings: &GameSettings) -> Option<&'static str> {
    cfg!(target_os = "linux")
        .then(|| {
            irori_ui::perf::perf_domain::active_frame_gen_method(
                &settings.lsfg,
                &settings.afmf,
                settings.smooth_motion,
            )
            .brand_name()
        })
        .flatten()
}

/// Whether `out` actively generates frames inside OptiScaler.
pub(crate) fn is_generating_fg_output(out: FgOutput) -> bool {
    matches!(out, FgOutput::OptiFg | FgOutput::FsrFg | FgOutput::Nukems)
}

impl OptiscalerPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let defaults = backend(cx).settings.app().game.optiscaler.clone();
        let global_config = resolve_default_config(&defaults);
        let global_shortcut = default_shortcut_from(&defaults);
        let config = global_config.clone();

        let proxy_select = cx.new(|cx| {
            let mut s = SelectState::new(proxy_items(), None, window, cx);
            s.set_selected_value(
                &SharedString::new_static(config.proxy_dll.file_name()),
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
            local_manifest: None,
            probing_manifest: false,
            busy: None,
            step: None,
            percent: None,
            cancel: None,
            config,
            global_config,
            global_shortcut,
            config_initialized: false,
            active_lane: Some(OptiLane::Upscaling),
            setup_open: false,
            files_open: false,
            preinstall_open: false,
            manual_fg: None,
            saved_manual_fg: None,
            chosen_exe: None,
            proxy_select,
            key_capture,
            _subscriptions: vec![sub_proxy, sub_key, sub_settings],
        }
    }

    /// Lightweight local-only manifest check (zero network or directory scans)
    /// so sidebar status dots and Frame gen conflict banners stay accurate even
    /// before the user opens the OptiScaler section.
    pub(crate) fn probe_local_manifest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.applies(cx) {
            return;
        }
        let b = backend(cx);
        let id = self.id.clone();
        self.probing_manifest = true;
        let generation = self.load_gen;
        let task = irori_ui::run(cx, async move { Ok(b.optiscaler_manifest(&id).await) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.probing_manifest = false;
                cx.notify();
                if this.load_gen != generation {
                    return;
                }
                let Ok(manifest) = result else {
                    return;
                };
                if !this.config_initialized
                    && let Some(installed) = manifest.as_ref().and_then(|m| m.optiscaler.clone())
                {
                    this.config = installed;
                    this.config_initialized = true;
                    this.sync_selects(window, cx);
                }
                this.local_manifest = manifest;
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn select_lane(&mut self, lane: OptiLane, cx: &mut Context<Self>) {
        self.active_lane = Some(lane);
        self.preinstall_open = true;
        cx.notify();
    }

    /// Guards navigation even if refreshing the selected release channel.
    pub fn has_unsaved_changes(&self) -> bool {
        self.busy.is_none()
            && self.current_manifest().is_some_and(|m| {
                m.complete
                    && (m
                        .optiscaler
                        .as_ref()
                        .is_some_and(|cfg| !cfg.user_options_eq(&self.config))
                        || self.chosen_exe.as_deref().is_some_and(|exe| exe != m.exe))
            })
    }

    fn current_manifest(&self) -> Option<&Manifest> {
        self.status()
            .and_then(|s| s.manifest.as_ref())
            .or(self.local_manifest.as_ref())
    }

    pub(crate) fn is_installed_and_enabled(&self) -> bool {
        self.current_manifest()
            .is_some_and(|m| m.complete && m.enabled)
    }

    /// Active OptiScaler frame generation output when OptiScaler is installed
    /// and enabled, used for cross-tab conflict detection with `Frame gen`.
    pub(crate) fn active_fg_output(&self) -> Option<FgOutput> {
        let manifest = self.current_manifest()?;
        if !manifest.complete || !manifest.enabled {
            return None;
        }
        let out = if self.config_initialized {
            self.config.fg_output
        } else {
            manifest
                .optiscaler
                .as_ref()
                .map(|c| c.fg_output)
                .unwrap_or(self.config.fg_output)
        };
        is_generating_fg_output(out).then_some(out)
    }

    /// Display name of the active OptiScaler frame generator (`ANR FG`, `OptiFG`,
    /// `FSR FG`, `Nukem's`) when OptiScaler is installed and enabled.
    pub(crate) fn active_fg_display(&self) -> Option<SharedString> {
        let manifest = self.current_manifest()?;
        if !manifest.complete || !manifest.enabled {
            return None;
        }
        let anr_on = if self.config_initialized {
            self.config.enable_anr_fg
        } else {
            manifest
                .optiscaler
                .as_ref()
                .is_some_and(|c| c.enable_anr_fg)
        };
        if anr_on {
            return Some(SharedString::new_static("ANR FG"));
        }
        self.active_fg_output().map(fg_output_display)
    }

    /// Name of the conflicting `Frame gen` engine when both OptiScaler FG and a
    /// Linux frame generation layer are enabled for this game.
    pub(crate) fn has_frame_gen_conflict(&self, cx: &App) -> Option<SharedString> {
        let generating = if self.current_manifest().is_some() {
            self.active_fg_display().is_some()
        } else {
            self.config.enable_anr_fg || is_generating_fg_output(self.config.fg_output)
        };
        if !generating {
            return None;
        }
        let game = backend(cx).settings.game(&self.id);
        active_frame_gen_engine_name(&game).map(SharedString::new_static)
    }

    pub(super) fn lane_modified(&self, lane: OptiLane) -> bool {
        let (c, g) = (&self.config, &self.global_config);
        match lane {
            OptiLane::Upscaling => {
                c.dx12_upscaler != g.dx12_upscaler
                    || c.dx11_upscaler != g.dx11_upscaler
                    || c.effective_fsr4_mode() != g.effective_fsr4_mode()
                    || c.spoof_dxgi != g.spoof_dxgi
            }
            OptiLane::FrameGen => {
                c.enable_anr_fg != g.enable_anr_fg
                    || c.anr_fg_max_generated != g.anr_fg_max_generated
                    || c.anr_fg_scene_cut != g.anr_fg_scene_cut
                    || c.fg_input != g.fg_input
                    || c.fg_output != g.fg_output
                    || c.streamline_spoofing != g.streamline_spoofing
                    || c.force_mlfg_rdna3 != g.force_mlfg_rdna3
            }
            OptiLane::Latency => {
                c.effective_low_latency() != g.effective_low_latency()
                    || c.latency_flex_mode != g.latency_flex_mode
                    || c.force_reflex != g.force_reflex
            }
        }
    }

    pub(super) fn set_channel(
        &mut self,
        next: OptiscalerChannel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.channel == next {
            return;
        }
        self.config.channel = next;
        self.config_initialized = true;
        if !matches!(self.load, Load::Idle) && self.busy.is_none() {
            self.reload(window, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn set_driver(&mut self, next: GpuDriverMode, cx: &mut Context<Self>) {
        if self.config.gpu_driver == next {
            return;
        }
        self.config.gpu_driver = next;
        self.config_initialized = true;
        cx.notify();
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
        if !self.config_initialized && self.current_manifest().is_none() {
            self.config = next_global;
            self.sync_selects(window, cx);
            if channel_changed && !matches!(self.load, Load::Idle) && self.busy.is_none() {
                self.reload(window, cx);
                return;
            }
        }
        cx.notify();
    }

    pub(crate) fn applies(&self, cx: &App) -> bool {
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

    pub(super) fn sync_selects(&self, window: &mut Window, cx: &mut Context<Self>) {
        let proxy = SharedString::new_static(self.config.proxy_dll.file_name());
        self.proxy_select
            .update(cx, |s, cx| s.set_selected_value(&proxy, window, cx));
        let shortcut = self.config.shortcut_key.clone();
        self.key_capture
            .update(cx, |k, cx| k.set_value(shortcut, cx));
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
                    Ok(status) => {
                        this.config.anr_fg_version = status
                            .installed_config()
                            .and_then(|c| c.anr_fg_version.clone());
                        this.local_manifest = status.manifest.clone();
                        this.load = Load::Ready(Box::new(status));
                    }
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
                                this.local_manifest = status.manifest.clone();
                                this.reload(window, cx);
                                return;
                            }
                        } else {
                            this.config.anr_fg_version = status
                                .installed_config()
                                .and_then(|c| c.anr_fg_version.clone());
                        }
                        this.local_manifest = status.manifest.clone();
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

    pub(super) fn status(&self) -> Option<&OptiscalerStatus> {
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

    #[cfg(test)]
    pub(crate) fn set_status_for_test(
        &mut self,
        status: OptiscalerStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(installed) = status.installed_config().cloned() {
            self.config = installed;
            self.config_initialized = true;
            self.sync_selects(window, cx);
        }
        self.local_manifest = status.manifest.clone();
        self.load = Load::Ready(Box::new(status));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_installing_for_test(&mut self, percent: Option<f32>, cx: &mut Context<Self>) {
        self.busy = Some(Busy::Installing);
        self.step = None;
        self.percent = percent;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn clear_busy_for_test(&mut self, cx: &mut Context<Self>) {
        self.busy = None;
        self.step = None;
        self.percent = None;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_fg_output_for_test(&mut self, out: FgOutput, cx: &mut Context<Self>) {
        self.config.fg_output = out;
        self.config_initialized = true;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_anr_fg_for_test(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.config.enable_anr_fg = enabled;
        if enabled {
            self.config.fg_input = FgInput::NvngxFg;
            self.config.fg_output = FgOutput::Auto;
            self.config.channel = OptiscalerChannel::Nightly;
        }
        self.config_initialized = true;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn active_lane_for_test(&self) -> Option<OptiLane> {
        self.active_lane
    }
}

mod actions;
mod controls;
mod labels;
mod render_framegen;
mod render_lanes;
mod render_latency;
mod render_ready;
mod render_status;

#[cfg(test)]
mod tests;

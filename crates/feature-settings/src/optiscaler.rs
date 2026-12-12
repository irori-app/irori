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
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window,
    div, rems,
};
use irori_core::process::CancellationToken;
use irori_core::{GameId, Runner};
use irori_reshade::optiscaler::{
    FgInput, FgOutput, Fsr4GpuMode, GpuDriverMode, LowLatencyOutput, OptiscalerChannel,
    OptiscalerConfig, ProxyDll, UpscalerChoice, default_shortcut_from,
};
use irori_reshade::optiscaler_keys::vk_display_name;
use irori_reshade::{ExistingDllKind, GraphicsMod, Manifest, ReshadeError, Step};
use irori_services::{OptiscalerInstallParams, OptiscalerStatus, supports_reshade};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use crate::form::ChoiceItem;
use crate::graphics_mods::{
    self, GraphicsModsChanged, Report, progress_channel, removed_notification, step_text,
};
use crate::i18n::LanguageStamp;
use crate::optiscaler_key::{KeyCaptured, OptiscalerKeyCapture};
use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, capsule_input_shell, field_row,
    group_panel, label_with_tooltip, muted, neutral_pill_tag, semantic_pill_tag,
};

fn error_text(e: &anyhow::Error) -> SharedString {
    graphics_mods::error_text(e, GraphicsMod::Optiscaler)
}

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

use self::labels::*;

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
    /// Progressive disclosure of configuration cards before OptiScaler is installed.
    pre_install_open: bool,
    chosen_exe: Option<PathBuf>,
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
            pre_install_open: true,
            chosen_exe: None,
            proxy_select,
            dx12_upscaler_select,
            dx11_upscaler_select,
            fg_input_select,
            fg_output_select,
            key_capture,
            labels,
            language: LanguageStamp::new(),
            _subscriptions: vec![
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
        let proxy = SharedString::new_static(self.config.proxy_dll.file_name());
        let dx12_up = SharedString::new_static(self.config.dx12_upscaler.as_ini_value());
        let dx11_up = SharedString::new_static(self.config.dx11_upscaler.as_dx11_vk_ini_value());
        let fg_in = SharedString::new_static(self.config.fg_input.as_ini_value());
        let fg_out = SharedString::new_static(self.config.fg_output.as_ini_value());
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
        let dx12_items = dx12_upscaler_items(&self.labels);
        let dx11_items = dx11_upscaler_items(&self.labels);
        let fg_in_items = fg_input_items(&self.labels);
        let fg_out_items = fg_output_items(&self.labels);
        let dx12_up = SharedString::new_static(self.config.dx12_upscaler.as_ini_value());
        let dx11_up = SharedString::new_static(self.config.dx11_upscaler.as_dx11_vk_ini_value());
        let fg_in = SharedString::new_static(self.config.fg_input.as_ini_value());
        let fg_out = SharedString::new_static(self.config.fg_output.as_ini_value());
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
}

mod actions;
mod labels;
mod render_framegen;
mod render_latency;
mod render_ready;
mod render_status;

#[cfg(test)]
mod tests;

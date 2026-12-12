//! Performance HUD settings panel (MangoHud on Linux, Metal HUD on macOS).
//!
//! Supports both Global application defaults and Per-Game overrides (including
//! native Linux OpenGL legacy wrapper visibility and Steam Launch Options
//! snippet generation). All strings shown during `render()` are cached in
//! component state and refreshed on settings, language, or theme changes so
//! rendering allocates zero `String`s.

mod helpers;
mod labels;
mod missing_banner;
mod position_grid;
mod render;
mod sections;
mod sections_colors;
mod sections_layout;
mod sections_metrics;
mod sections_steam;
mod state;
#[cfg(test)]
mod tests;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window, div, rems,
};
use irori_core::hud::{
    DEFAULT_FPS_COLOR_HIGH, DEFAULT_FPS_COLOR_LOW, DEFAULT_TOGGLE_HUD, DEFAULT_TOGGLE_LOGGING,
    DEFAULT_TOGGLE_PRESET, MAX_FPS_COLOR_THRESHOLD, MIN_FPS_COLOR_THRESHOLD, sanitize_hex6,
    sanitize_hud_label,
};
use irori_core::{
    GameHudMode, GameHudSettings, GameId, GlobalHudMode, GlobalHudSettings, HudBackend,
    MangoHudProfile, MetalHudSettings, ThemeHudColors,
};
use irori_runtime::hud::hardware_linux::{
    LinuxHudEnv, cached_linux_hud_env_effective, default_gpu_short_label,
    detect_linux_hud_env_effective,
};
use irori_services::mangohud::install::{
    MangoHudInstallPlan, cached_install_plan, detect_install_plan,
};
use irori_ui::models;

use crate::hud::color_wheel::{ColorWheelLabels, HudColorWheel};
use crate::hud::preview::HudPreview;
use crate::hud::shortcut_recorder::ShortcutRecorder;
use crate::i18n::LanguageStamp;
use crate::widgets::muted;

pub(super) use self::helpers::ColorSlot;
use self::helpers::{
    COLOR_SLOTS, CachedDisplay, DisplayInputs, HudOption, build_cached_display, build_gpu_options,
    effective_global_mode, effective_mangohud_profile, effective_metal_settings, gpu_selection_key,
    legacy_hud_toggle, parse_gpu_selection_key, read_hud_settings, slider_event_value,
};
use self::labels::HudLabels;
use self::missing_banner::MangoHudInstallState;

fn color_pair_hex(slot: ColorSlot, colors: &ThemeHudColors) -> Option<String> {
    match slot {
        ColorSlot::Background => Some(sanitize_hex6(
            ColorSlot::Text.get(colors),
            ColorSlot::Text.fallback(),
        )),
        ColorSlot::Text => Some(sanitize_hex6(
            ColorSlot::Background.get(colors),
            ColorSlot::Background.fallback(),
        )),
        _ => None,
    }
}

/// Emitted when the user clicks the `FPS cap` shortcut chip inside per-game
/// [`HudPanel`], asking the host view to switch in-place to `Performance` and
/// highlight `Limit frame rate`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OpenFpsCap;

impl EventEmitter<OpenFpsCap> for HudPanel {}

/// Where [`HudPanel`] is mounted and which capabilities apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HudPanelScope {
    Global,
    PerGame {
        id: GameId,
        is_native_linux: bool,
        is_steam: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HudTab {
    #[default]
    Metrics,
    Layout,
    Appearance,
}

/// Complete Performance HUD configuration panel for Global or Per-Game settings.
pub struct HudPanel {
    scope: HudPanelScope,
    backend: HudBackend,
    pinned_preview: bool,
    active_tab: HudTab,
    global: GlobalHudSettings,
    game: GameHudSettings,
    env: LinuxHudEnv,
    env_loaded: bool,
    extra_steam_args: Vec<String>,
    mangohud_install_plan: Option<MangoHudInstallPlan>,
    mangohud_install_state: MangoHudInstallState,
    mangohud_copied: bool,
    mangohud_copy_reset: Option<Task<()>>,
    /// Legacy `showMangohud` (Linux) or `showFps` (macOS) toggle, which
    /// counts as "On" while the global mode is Off.
    legacy_on: bool,
    labels: HudLabels,
    display: CachedDisplay,
    language: LanguageStamp,
    theme_stamp: (Hsla, Hsla, Hsla),

    preview: Entity<HudPreview>,
    shortcut: Entity<ShortcutRecorder>,
    preset_shortcut: Entity<ShortcutRecorder>,
    logging_shortcut: Entity<ShortcutRecorder>,
    gpu_select: Entity<SelectState<Vec<HudOption>>>,
    gpu_label_input: Entity<InputState>,
    cpu_label_input: Entity<InputState>,
    fps_threshold_low_input: Entity<InputState>,
    fps_threshold_high_input: Entity<InputState>,
    round_corners_slider: Entity<SliderState>,
    font_scale_slider: Entity<SliderState>,
    bg_alpha_slider: Entity<SliderState>,
    alpha_slider: Entity<SliderState>,
    color_inputs: [Entity<InputState>; 10],
    color_wheel: Entity<HudColorWheel>,
    open_color_slot: Option<ColorSlot>,
    slider_debounce: Option<Task<()>>,
    /// True while programmatic control synchronization is updating inputs/sliders.
    syncing_controls: bool,
    _subscriptions: Vec<Subscription>,
}

impl HudPanel {
    pub fn new(
        scope: HudPanelScope,
        backend_override: Option<HudBackend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hud_backend = backend_override.unwrap_or_else(HudBackend::current);
        let (global, game) = read_hud_settings(&scope, cx);
        let active_profile = effective_mangohud_profile(&scope, &global, &game);
        let active_metal = effective_metal_settings(&scope, &global, &game);
        let labels = HudLabels::load();
        let cached_env = if hud_backend == HudBackend::MangoHud {
            cached_linux_hud_env_effective()
        } else {
            None
        };
        let env_loaded = hud_backend != HudBackend::MangoHud || cached_env.is_some();
        let env = cached_env.unwrap_or_default();
        let mangohud_missing_now =
            env_loaded && !env.has_vulkan_layer && env.mangohud_bin_path.is_none();
        let cached_plan = if hud_backend == HudBackend::MangoHud && mangohud_missing_now {
            cached_install_plan().cloned()
        } else {
            None
        };
        let plan_needed = hud_backend == HudBackend::MangoHud
            && (!env_loaded || (mangohud_missing_now && cached_plan.is_none()));
        let mangohud_install_plan = cached_plan.flatten();

        let preview = cx.new(|cx| {
            HudPreview::new(
                hud_backend,
                active_profile.clone(),
                active_metal.clone(),
                env.clone(),
                cx,
            )
        });

        let weak = cx.entity().downgrade();
        let shortcut = cx.new(|cx| {
            ShortcutRecorder::with_options(
                "hud-shortcut",
                DEFAULT_TOGGLE_HUD,
                active_profile.toggle_hud.clone(),
                false,
                move |combo, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.edit_mangohud(window, cx, |p| {
                            p.toggle_hud = combo.to_string();
                        });
                    });
                },
                window,
                cx,
            )
        });

        let weak_preset = cx.entity().downgrade();
        let preset_shortcut = cx.new(|cx| {
            ShortcutRecorder::with_options(
                "hud-preset-shortcut",
                DEFAULT_TOGGLE_PRESET,
                active_profile.toggle_preset.clone(),
                false,
                move |combo, window, cx| {
                    let _ = weak_preset.update(cx, |this, cx| {
                        this.edit_mangohud(window, cx, |p| {
                            p.toggle_preset = combo.to_string();
                        });
                    });
                },
                window,
                cx,
            )
        });

        let weak_logging = cx.entity().downgrade();
        let logging_shortcut = cx.new(|cx| {
            ShortcutRecorder::with_options(
                "hud-logging-shortcut",
                DEFAULT_TOGGLE_LOGGING,
                active_profile.toggle_logging.clone(),
                false,
                move |combo, window, cx| {
                    let _ = weak_logging.update(cx, |this, cx| {
                        this.edit_mangohud(window, cx, |p| {
                            p.toggle_logging = combo.to_string();
                        });
                    });
                },
                window,
                cx,
            )
        });

        let gpu_items = build_gpu_options(&labels, &env, &active_profile.gpu_selection);
        let gpu_key = gpu_selection_key(&active_profile.gpu_selection, &env);
        let gpu_select = cx.new(|cx| {
            let mut s = SelectState::new(gpu_items, None, window, cx);
            s.set_selected_value(&gpu_key, window, cx);
            s
        });

        let gpu_placeholder = default_gpu_short_label(&active_profile.gpu_selection, &env.gpus);
        let gpu_label_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(gpu_placeholder);
            s.set_value(active_profile.gpu_label_override.clone(), window, cx);
            s
        });

        let cpu_placeholder = if env.cpu_label.trim().is_empty() {
            "CPU".to_string()
        } else {
            env.cpu_label.clone()
        };
        let cpu_label_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(cpu_placeholder);
            s.set_value(active_profile.cpu_label_override.clone(), window, cx);
            s
        });

        let (fps_low, fps_high) = active_profile.effective_fps_color_thresholds();
        let fps_threshold_low_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(DEFAULT_FPS_COLOR_LOW.to_string());
            s.set_value(fps_low.to_string(), window, cx);
            s
        });
        let fps_threshold_high_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(DEFAULT_FPS_COLOR_HIGH.to_string());
            s.set_value(fps_high.to_string(), window, cx);
            s
        });

        let round_corners_slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(24.)
                .step(1.)
                .default_value(f32::from(active_profile.round_corners))
        });
        let font_scale_slider = cx.new(|_| {
            SliderState::new()
                .min(0.5)
                .max(2.0)
                .step(0.1)
                .default_value(active_profile.font_scale.clamp(0.5, 2.0))
        });
        let bg_alpha_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.05)
                .default_value(active_profile.background_alpha.clamp(0.0, 1.0))
        });
        let alpha_slider = cx.new(|_| {
            SliderState::new()
                .min(0.1)
                .max(1.0)
                .step(0.05)
                .default_value(active_profile.alpha.clamp(0.1, 1.0))
        });

        let color_inputs: [Entity<InputState>; 10] = std::array::from_fn(|ix| {
            let slot = COLOR_SLOTS[ix];
            let initial = sanitize_hex6(slot.get(&active_profile.custom_colors), slot.fallback());
            cx.new(|cx| {
                let mut s = InputState::new(window, cx).placeholder(slot.fallback());
                s.set_value(initial, window, cx);
                s
            })
        });

        let initial_slot = ColorSlot::Background;
        let initial_wheel_hex = sanitize_hex6(
            initial_slot.get(&active_profile.custom_colors),
            initial_slot.fallback(),
        );
        let initial_pair_hex = color_pair_hex(initial_slot, &active_profile.custom_colors);
        let weak_color = cx.entity().downgrade();
        let color_wheel = cx.new(|cx| {
            HudColorWheel::new(
                initial_slot,
                &initial_wheel_hex,
                initial_pair_hex.as_deref(),
                ColorWheelLabels {
                    slot: labels.color_slot_labels[initial_slot as usize].clone(),
                    brightness: labels.color_brightness.clone(),
                    quick_swatches: labels.color_quick_swatches.clone(),
                    reset_slot: labels.color_reset_slot.clone(),
                    hex_input: labels.color_hex_input.clone(),
                },
                move |slot, hex, released, window, cx| {
                    let _ = weak_color.update(cx, |this, cx| {
                        this.edit_mangohud_color(slot, hex, released, window, cx);
                    });
                },
                window,
                cx,
            )
        });

        let mut subscriptions = Vec::new();

        subscriptions.push(cx.subscribe_in(
            &gpu_select,
            window,
            |this, _, event: &SelectEvent<Vec<HudOption>>, window, cx| {
                if this.syncing_controls {
                    return;
                }
                if let SelectEvent::Confirm(Some(key)) = event {
                    let selection = parse_gpu_selection_key(key, &this.env);
                    if selection != this.active_mangohud().gpu_selection {
                        this.edit_mangohud(window, cx, |p| p.gpu_selection = selection);
                        this.sync_placeholders(window, cx);
                    }
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &gpu_label_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if this.syncing_controls {
                    return;
                }
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let clean = sanitize_hud_label(state.read(cx).value().as_ref());
                    if state.read(cx).value().as_ref() != clean {
                        state.update(cx, |s, cx| s.set_value(clean.clone(), window, cx));
                    }
                    if clean != this.active_mangohud().gpu_label_override {
                        this.edit_mangohud(window, cx, |p| p.gpu_label_override = clean);
                    }
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &cpu_label_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if this.syncing_controls {
                    return;
                }
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let clean = sanitize_hud_label(state.read(cx).value().as_ref());
                    if state.read(cx).value().as_ref() != clean {
                        state.update(cx, |s, cx| s.set_value(clean.clone(), window, cx));
                    }
                    if clean != this.active_mangohud().cpu_label_override {
                        this.edit_mangohud(window, cx, |p| p.cpu_label_override = clean);
                    }
                }
            },
        ));

        let cpu_label_input_ref = cpu_label_input.clone();
        let _ = cpu_label_input_ref;

        subscriptions.push(cx.subscribe_in(
            &fps_threshold_low_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if this.syncing_controls {
                    return;
                }
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let (cur_low, cur_high) =
                        this.active_mangohud().effective_fps_color_thresholds();
                    let raw = state.read(cx).value().trim().to_string();
                    let next_low = raw
                        .parse::<u32>()
                        .ok()
                        .map(|v| v.clamp(MIN_FPS_COLOR_THRESHOLD, MAX_FPS_COLOR_THRESHOLD - 1))
                        .unwrap_or(cur_low);
                    let next_high = cur_high.max(next_low + 1);
                    let low_str = next_low.to_string();
                    if state.read(cx).value().as_ref() != low_str {
                        state.update(cx, |s, cx| s.set_value(low_str, window, cx));
                    }
                    if (next_low, next_high) != (cur_low, cur_high) {
                        this.edit_mangohud(window, cx, |p| {
                            p.set_fps_color_thresholds(next_low, next_high);
                        });
                    }
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &fps_threshold_high_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if this.syncing_controls {
                    return;
                }
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let (cur_low, cur_high) =
                        this.active_mangohud().effective_fps_color_thresholds();
                    let raw = state.read(cx).value().trim().to_string();
                    let next_high = raw
                        .parse::<u32>()
                        .ok()
                        .map(|v| v.clamp(cur_low + 1, MAX_FPS_COLOR_THRESHOLD))
                        .unwrap_or(cur_high);
                    let high_str = next_high.to_string();
                    if state.read(cx).value().as_ref() != high_str {
                        state.update(cx, |s, cx| s.set_value(high_str, window, cx));
                    }
                    if next_high != cur_high {
                        this.edit_mangohud(window, cx, |p| {
                            p.set_fps_color_thresholds(cur_low, next_high);
                        });
                    }
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &round_corners_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                if this.syncing_controls {
                    return;
                }
                let (v, released) = slider_event_value(event);
                let rounded = v.round().clamp(0.0, 24.0) as u8;
                if rounded != this.active_mangohud().round_corners {
                    this.edit_mangohud_slider(released, window, cx, |p| p.round_corners = rounded);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &font_scale_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                if this.syncing_controls {
                    return;
                }
                let (v, released) = slider_event_value(event);
                let scaled = ((v.clamp(0.5, 2.0) * 10.0).round()) / 10.0;
                if (scaled - this.active_mangohud().font_scale).abs() > 0.001 {
                    this.edit_mangohud_slider(released, window, cx, |p| p.font_scale = scaled);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &bg_alpha_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                if this.syncing_controls {
                    return;
                }
                let (v, released) = slider_event_value(event);
                let alpha = ((v.clamp(0.0, 1.0) * 20.0).round()) / 20.0;
                if (alpha - this.active_mangohud().background_alpha).abs() > 0.001 {
                    this.edit_mangohud_slider(released, window, cx, |p| p.background_alpha = alpha);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &alpha_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                if this.syncing_controls {
                    return;
                }
                let (v, released) = slider_event_value(event);
                let alpha = ((v.clamp(0.1, 1.0) * 20.0).round()) / 20.0;
                if (alpha - this.active_mangohud().alpha).abs() > 0.001 {
                    this.edit_mangohud_slider(released, window, cx, |p| p.alpha = alpha);
                }
            },
        ));

        for slot in COLOR_SLOTS {
            let input = &color_inputs[slot as usize];
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                move |this, state, event: &InputEvent, window, cx| {
                    if this.syncing_controls {
                        return;
                    }
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        let raw = state.read(cx).value().to_string();
                        let hex = sanitize_hex6(&raw, slot.fallback());
                        if state.read(cx).value().as_ref() != hex {
                            state.update(cx, |s, cx| s.set_value(hex.clone(), window, cx));
                        }
                        let current = sanitize_hex6(
                            slot.get(&this.active_mangohud().custom_colors),
                            slot.fallback(),
                        );
                        if hex != current {
                            this.edit_mangohud(window, cx, |p| {
                                slot.set(&mut p.custom_colors, hex.clone());
                            });
                        }
                        if this.open_color_slot == Some(slot) {
                            let pair = color_pair_hex(slot, &this.active_mangohud().custom_colors);
                            this.color_wheel.update(cx, |w, cx| {
                                w.set_hex_if_slot(slot, &hex, pair.as_deref(), window, cx);
                            });
                        }
                    }
                },
            ));
        }

        let settings_model = models(cx).settings.clone();
        subscriptions.push(
            cx.observe_in(&settings_model, window, |this, _, window, cx| {
                this.reload_from_settings(window, cx)
            }),
        );

        let legacy_on = legacy_hud_toggle(&scope, hud_backend, cx);
        let display = build_cached_display(
            DisplayInputs {
                scope: &scope,
                hud_backend,
                global: &global,
                game: &game,
                legacy_on,
                env: &env,
                extra_steam_args: &[],
                labels: &labels,
            },
            cx,
        );
        let theme = cx.theme();
        let theme_stamp = (theme.background, theme.foreground, theme.primary);

        let panel = Self {
            scope,
            backend: hud_backend,
            pinned_preview: false,
            active_tab: HudTab::Metrics,
            global,
            game,
            env,
            env_loaded,
            extra_steam_args: Vec::new(),
            mangohud_install_plan,
            mangohud_install_state: MangoHudInstallState::Idle,
            mangohud_copied: false,
            mangohud_copy_reset: None,
            legacy_on,
            labels,
            display,
            language: LanguageStamp::new(),
            theme_stamp,
            preview,
            shortcut,
            preset_shortcut,
            logging_shortcut,
            gpu_select,
            gpu_label_input,
            cpu_label_input,
            fps_threshold_low_input,
            fps_threshold_high_input,
            round_corners_slider,
            font_scale_slider,
            bg_alpha_slider,
            alpha_slider,
            color_inputs,
            color_wheel,
            open_color_slot: None,
            slider_debounce: None,
            syncing_controls: false,
            _subscriptions: subscriptions,
        };

        if plan_needed {
            let detect_task = irori_ui::state::run_infallible(cx, async {
                tokio::task::spawn_blocking(|| {
                    let env = detect_linux_hud_env_effective();
                    let plan = if !env.has_vulkan_layer && env.mangohud_bin_path.is_none() {
                        detect_install_plan().clone()
                    } else {
                        None
                    };
                    (env, plan)
                })
                .await
                .unwrap_or_else(|_| {
                    let env = detect_linux_hud_env_effective();
                    let plan = if !env.has_vulkan_layer && env.mangohud_bin_path.is_none() {
                        detect_install_plan().clone()
                    } else {
                        None
                    };
                    (env, plan)
                })
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Some((env, plan)) = detect_task.await {
                    let _ = this.update_in(cx, |this, window, cx| {
                        let first_load = !this.env_loaded;
                        this.env = env;
                        this.env_loaded = true;
                        this.mangohud_install_plan = plan;
                        if first_load {
                            this.rebuild_gpu_options(window, cx);
                            this.sync_placeholders(window, cx);
                            this.sync_preview_and_display(cx);
                            this.sync_live_mangohud_config(cx);
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
            if env_loaded {
                panel.sync_live_mangohud_config(cx);
            }
        } else if hud_backend == HudBackend::MangoHud {
            panel.sync_live_mangohud_config(cx);
        }

        panel
    }

    /// Active backend rendered by this panel.
    pub fn backend(&self) -> HudBackend {
        self.backend
    }

    /// Pin the HUD preview at the top of the panel with an inner scrollable
    /// body below (used by the standalone Global settings page).
    pub fn with_pinned_preview(mut self, pinned: bool) -> Self {
        self.pinned_preview = pinned;
        self
    }

    fn is_steam(&self) -> bool {
        matches!(self.scope, HudPanelScope::PerGame { is_steam: true, .. })
    }

    fn is_third_party_launcher(&self) -> bool {
        matches!(
            self.scope,
            HudPanelScope::PerGame { ref id, .. } if id.runner == irori_core::Runner::Launchers
        )
    }

    fn scope_notice(&self) -> Option<(&'static str, &SharedString)> {
        match self.scope {
            HudPanelScope::PerGame { .. } if self.is_third_party_launcher() => Some((
                "hud-launcher-restart-notice",
                &self.labels.launcher_restart_notice,
            )),
            HudPanelScope::Global | HudPanelScope::PerGame { .. } => None,
        }
    }

    fn show_opengl_compat(&self) -> bool {
        self.backend == HudBackend::MangoHud
            && matches!(
                self.scope,
                HudPanelScope::PerGame {
                    ref id,
                    is_steam: false,
                    ..
                } if id.runner != irori_core::Runner::Launchers
            )
    }

    fn is_editing_profile(&self) -> bool {
        match &self.scope {
            HudPanelScope::Global => self.effective_global_mode() == GlobalHudMode::IroriProfile,
            HudPanelScope::PerGame { .. } => match self.game.mode {
                GameHudMode::Custom => true,
                GameHudMode::Disabled => false,
                GameHudMode::InheritGlobal => {
                    self.effective_global_mode() != GlobalHudMode::MangoHudUserConfig
                }
            },
        }
    }

    /// Effective global HUD mode for the active backend, including the legacy toggle.
    pub(super) fn effective_global_mode(&self) -> GlobalHudMode {
        effective_global_mode(&self.global, self.legacy_on, self.backend)
    }

    /// Whether the global mode counts as active, including the legacy toggle.
    #[cfg(test)]
    fn global_on(&self) -> bool {
        self.effective_global_mode() != GlobalHudMode::Off
    }

    fn active_mangohud(&self) -> &MangoHudProfile {
        match &self.scope {
            HudPanelScope::Global => &self.global.mangohud,
            HudPanelScope::PerGame { .. } if self.game.mode == GameHudMode::Custom => self
                .game
                .custom_mangohud
                .as_ref()
                .unwrap_or(&self.global.mangohud),
            HudPanelScope::PerGame { .. } => &self.global.mangohud,
        }
    }

    fn active_metal(&self) -> &MetalHudSettings {
        match &self.scope {
            HudPanelScope::Global => &self.global.metal,
            HudPanelScope::PerGame { .. } if self.game.mode == GameHudMode::Custom => self
                .game
                .custom_metal
                .as_ref()
                .unwrap_or(&self.global.metal),
            HudPanelScope::PerGame { .. } => &self.global.metal,
        }
    }

    /// Switch the active HUD subtab by route id (`"metrics"`, `"layout"`,
    /// `"appearance"`).
    pub(crate) fn set_tab_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let next = match id {
            "layout" => HudTab::Layout,
            "appearance" | "colors" => HudTab::Appearance,
            _ => HudTab::Metrics,
        };
        if next != HudTab::Appearance {
            self.open_color_slot = None;
        }
        if self.active_tab != next {
            self.active_tab = next;
            cx.notify();
        }
    }

    /// Switch an inherited per-game HUD to Custom by cloning the current global
    /// profile first so the first intentional edit preserves every other option.
    fn ensure_per_game_custom(&mut self) {
        if self.game.mode == GameHudMode::InheritGlobal {
            self.game.mode = GameHudMode::Custom;
            self.game.restore_from_global(&self.global);
        } else {
            self.game.ensure_custom_from(&self.global);
        }
    }
}

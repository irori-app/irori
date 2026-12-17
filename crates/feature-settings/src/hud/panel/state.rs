//! Persistence, live MangoHud config syncing, and control synchronization for [`HudPanel`].

use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, PathPromptOptions, Subscription, Window,
};
use irori_core::hud::{sanitize_hex6, sanitize_hud_label};
use irori_core::{
    GameHudMode, GameHudSettings, GlobalHudMode, HudBackend, HudColorPalette, MangoHudProfile,
    MetalHudSettings, ResolvedHud, ThemeHudColors,
};
use irori_runtime::hud::hardware_linux::{
    LinuxHudEnv, default_gpu_short_label, default_gpu_vendor, detect_linux_hud_env_effective,
    resolve_pci_dev,
};
use irori_runtime::hud::mangohud_conf::{
    ConfRenderContext, render_mangohud_conf, render_mangohud_presets,
};
use irori_services::mangohud::LiveMangoHudSync;
use irori_services::mangohud::install::{MangoHudInstallPlan, detect_install_plan};
use irori_ui::backend;
use irori_ui::perf::perf_domain::mirror_custom_presets;
use irori_ui::theme::theme_hud_colors;

use crate::hud::color_wheel::ColorWheelLabels;
use crate::hud::shortcut_recorder::ShortcutRecorder;

use super::helpers::{
    COLOR_SLOTS, ColorSlot, DisplayInputs, build_cached_display, build_gpu_options,
    gpu_selection_key, hud_conf_name, legacy_hud_toggle, read_hud_settings, resolve_hud_for_scope,
    slider_event_value,
};
use super::labels::HudLabels;
use super::{HudPanel, HudPanelScope, color_pair_hex};

impl HudPanel {
    pub(super) fn persist_current(&mut self, cx: &mut Context<Self>) {
        self.persist_current_with_updates(None, None, cx);
    }

    pub(super) fn persist_current_with_updates(
        &mut self,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let mut sync_global_too = false;
        match &self.scope {
            HudPanelScope::Global => {
                let mut next = self.global.clone();
                let mut mangohud = next.mangohud.clone();
                mirror_custom_presets(&mut next, &mut mangohud);
                next.mangohud = mangohud;
                if next.mangohud.palette == HudColorPalette::SyncIroriTheme {
                    next.cached_theme_colors = Some(theme_hud_colors(cx.theme()));
                }
                self.global = next.clone();
                backend(cx).settings.update_app(|a| {
                    a.hud = next;
                });
            }
            HudPanelScope::PerGame { id, .. } => {
                if let Some(profile) = self.game.custom_mangohud.as_mut() {
                    sync_global_too = mirror_custom_presets(&mut self.global, profile);
                }
                if sync_global_too {
                    let mut global_mangohud = self.global.mangohud.clone();
                    self.global.hydrate_profile(&mut global_mangohud);
                    self.global.mangohud = global_mangohud;
                    let next_global = self.global.clone();
                    backend(cx).settings.update_app(|a| {
                        a.hud = next_global;
                    });
                }
                let next = self.game.clone();
                let value = if next == GameHudSettings::default() {
                    None
                } else {
                    serde_json::to_value(&next).ok()
                };
                backend(cx)
                    .settings
                    .set_game_value(id, "iroriGameHud", value);
            }
        }
        self.sync_live_mangohud_config_with_updates(fps_limit_update, no_display_update, cx);
        if sync_global_too {
            self.sync_global_mangohud_if_active(cx);
        }
    }

    /// Rewrite `<data>/mangohud/<scope>_presets.conf` and `<scope>.conf` in
    /// place and sync matching running sessions so Steam, external launchers,
    /// gamescope and Irori-launched games pick up edits live via `inotify`.
    pub(in crate::hud) fn sync_live_mangohud_config(&self, cx: &App) {
        self.sync_live_mangohud_config_with_updates(None, None, cx);
    }

    pub(super) fn sync_live_mangohud_config_with_updates(
        &self,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
        cx: &App,
    ) {
        if self.backend != HudBackend::MangoHud {
            return;
        }
        let resolved =
            resolve_hud_for_scope(&self.scope, self.backend, &self.global, &self.game, cx);
        let ResolvedHud::MangoHudProfile(profile) = resolved else {
            return;
        };
        let conf_name = hud_conf_name(&self.scope, &self.game);
        self.dispatch_live_mangohud_sync(
            conf_name,
            &profile,
            fps_limit_update,
            no_display_update,
            cx,
        );
    }

    pub(super) fn sync_global_mangohud_if_active(&self, cx: &App) {
        if self.backend != HudBackend::MangoHud {
            return;
        }
        let resolved = resolve_hud_for_scope(
            &HudPanelScope::Global,
            self.backend,
            &self.global,
            &GameHudSettings::default(),
            cx,
        );
        let ResolvedHud::MangoHudProfile(profile) = resolved else {
            return;
        };
        self.dispatch_live_mangohud_sync("global".to_string(), &profile, None, None, cx);
    }

    pub(super) fn dispatch_live_mangohud_sync(
        &self,
        conf_name: String,
        profile: &MangoHudProfile,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
        cx: &App,
    ) {
        let ctx = ConfRenderContext {
            detected_gpu_label: default_gpu_short_label(&profile.gpu_selection, &self.env.gpus),
            detected_cpu_label: self.env.cpu_label.clone(),
            gpu_vendor: default_gpu_vendor(&profile.gpu_selection, &self.env.gpus),
            cpu_vendor: self.env.cpu_vendor,
            pci_dev: resolve_pci_dev(&profile.gpu_selection, &self.env.gpus),
            theme_colors: Some(theme_hud_colors(cx.theme())),
        };
        let sync = LiveMangoHudSync {
            conf_name,
            config_body: render_mangohud_conf(profile, &ctx),
            presets_body: render_mangohud_presets(profile),
            fps_limit_update,
            no_display_update,
        };
        backend(cx).schedule_live_mangohud_sync(sync);
    }

    pub(super) fn edit_mangohud(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MangoHudProfile),
    ) {
        let prev = self.active_mangohud();
        let prev_fps_limit = prev.fps_limit;
        let prev_no_display = prev.no_display;
        match &self.scope {
            HudPanelScope::Global => {
                f(&mut self.global.mangohud);
            }
            HudPanelScope::PerGame { .. } => {
                self.ensure_per_game_custom();
                if let Some(profile) = self.game.custom_mangohud.as_mut() {
                    f(profile);
                }
            }
        }
        let next = self.active_mangohud();
        let fps_limit_update = (next.fps_limit != prev_fps_limit).then_some(next.fps_limit);
        let no_display_update = (next.no_display != prev_no_display).then_some(next.no_display);
        self.persist_current_with_updates(fps_limit_update, no_display_update, cx);
        self.sync_controls(window, cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }

    pub(super) fn edit_mangohud_slider(
        &mut self,
        released: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MangoHudProfile),
    ) {
        match &self.scope {
            HudPanelScope::Global => {
                f(&mut self.global.mangohud);
            }
            HudPanelScope::PerGame { .. } => {
                self.ensure_per_game_custom();
                if let Some(profile) = self.game.custom_mangohud.as_mut() {
                    f(profile);
                }
            }
        }
        self.sync_preview_and_display(cx);
        cx.notify();

        self.slider_debounce = None;
        if released {
            self.persist_current(cx);
        } else {
            self.slider_debounce = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.slider_debounce = None;
                    this.persist_current(cx);
                });
            }));
        }
    }

    /// Whether a live HUD preview test is active.
    pub(crate) fn has_active_work(&self, cx: &gpui_kit::App) -> bool {
        self.preview.read(cx).has_active_work()
    }

    pub(super) fn on_color_popover_change(
        &mut self,
        slot: ColorSlot,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.open_color_slot = Some(slot);
            let colors = &self.active_mangohud().custom_colors;
            let hex = sanitize_hex6(slot.get(colors), slot.fallback());
            let pair = color_pair_hex(slot, colors);
            let slot_label = self.labels.color_slot_labels[slot as usize].clone();
            self.color_wheel.update(cx, |w, cx| {
                w.set_slot(slot, slot_label, &hex, pair.as_deref(), window, cx);
            });
            cx.notify();
        } else if self.open_color_slot == Some(slot) {
            self.open_color_slot = None;
            cx.notify();
        }
    }

    pub(super) fn reset_custom_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_mangohud(window, cx, |p| {
            p.custom_colors = ThemeHudColors::default();
        });
    }

    pub(super) fn choose_log_output_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.labels.logging_folder_label.clone()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let folder = dir.to_string_lossy().to_string();
                let _ = this.update_in(cx, |this, window, cx| {
                    this.edit_mangohud(window, cx, |p| p.log_output_folder = folder);
                });
            }
        })
        .detach();
    }

    pub(super) fn open_log_output_folder(&self, cx: &mut Context<Self>) {
        let dir = self.active_mangohud().log_output_folder.trim();
        if !dir.is_empty() {
            cx.open_with_system(std::path::Path::new(dir));
        }
    }

    pub(super) fn reset_layout_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_mangohud(window, cx, |p| {
            p.font_scale = 1.0;
            p.round_corners = 8;
            p.background_alpha = 0.5;
            p.alpha = 1.0;
            let compact_changed = p.hud_compact;
            p.hud_compact = false;
            p.hud_no_margin = false;
            if compact_changed {
                p.mark_custom();
            }
        });
    }

    pub(super) fn edit_mangohud_color(
        &mut self,
        slot: ColorSlot,
        hex: String,
        released: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clean = sanitize_hex6(&hex, slot.fallback());
        let input = &self.color_inputs[slot as usize];
        if input.read(cx).value().as_ref() != clean {
            input.update(cx, |s, cx| s.set_value(clean.clone(), window, cx));
        }
        self.edit_mangohud_slider(released, window, cx, |p| {
            slot.set(&mut p.custom_colors, clean);
        });
    }

    pub(super) fn edit_metal(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MetalHudSettings),
    ) {
        match &self.scope {
            HudPanelScope::Global => {
                f(&mut self.global.metal);
            }
            HudPanelScope::PerGame { .. } => {
                self.ensure_per_game_custom();
                if let Some(metal) = self.game.custom_metal.as_mut() {
                    f(metal);
                }
            }
        }
        self.persist_current(cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }

    pub(super) fn set_global_mode(
        &mut self,
        mode: GlobalHudMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clears_legacy = mode != GlobalHudMode::IroriProfile && self.legacy_on;
        if self.global.mode == mode && !clears_legacy {
            return;
        }
        self.global.mode = mode;
        if clears_legacy {
            // Leaving the managed profile clears the legacy toggle so Off or
            // MangoHudUserConfig matches what games actually launch with.
            let metal = self.backend == HudBackend::MetalHud;
            backend(cx).settings.update_app(|a| {
                a.game.show_mangohud = false;
                if metal {
                    a.game.show_fps = false;
                }
            });
            self.legacy_on = false;
        }
        self.persist_current(cx);
        self.sync_controls(window, cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }

    pub(super) fn set_game_mode(
        &mut self,
        mode: GameHudMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.game.mode == mode {
            return;
        }
        self.game.mode = mode;
        if mode == GameHudMode::Custom {
            self.game.ensure_custom_from(&self.global);
        }
        self.persist_current(cx);
        self.sync_controls(window, cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }

    pub(super) fn restore_game_from_global(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.scope, HudPanelScope::PerGame { .. }) {
            return;
        }
        let prev = self.active_mangohud();
        let prev_fps_limit = prev.fps_limit;
        let prev_no_display = prev.no_display;
        self.game.restore_from_global(&self.global);
        let next = self.active_mangohud();
        let fps_limit_update = (next.fps_limit != prev_fps_limit).then_some(next.fps_limit);
        let no_display_update = (next.no_display != prev_no_display).then_some(next.no_display);
        self.persist_current_with_updates(fps_limit_update, no_display_update, cx);
        self.sync_controls(window, cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }

    pub(super) fn reload_from_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (global, game) = read_hud_settings(&self.scope, cx);
        let legacy_on = legacy_hud_toggle(&self.scope, self.backend, cx);
        if self.global == global && self.game == game && self.legacy_on == legacy_on {
            return;
        }
        self.global = global;
        self.game = game;
        self.legacy_on = legacy_on;
        self.sync_controls(window, cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }

    pub(super) fn rebuild_gpu_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.syncing_controls = true;
        let selection = self.active_mangohud().gpu_selection.clone();
        let items = build_gpu_options(&self.labels, &self.env, &selection);
        let key = gpu_selection_key(&selection, &self.env);
        self.gpu_select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            s.set_selected_value(&key, window, cx);
        });
        self.syncing_controls = false;
    }

    pub(super) fn sync_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gpu_ph = default_gpu_short_label(&self.active_mangohud().gpu_selection, &self.env.gpus);
        let cpu_ph = if self.env.cpu_label.trim().is_empty() {
            "CPU".to_string()
        } else {
            self.env.cpu_label.clone()
        };
        self.gpu_label_input
            .update(cx, |s, cx| s.set_placeholder(gpu_ph, window, cx));
        self.cpu_label_input
            .update(cx, |s, cx| s.set_placeholder(cpu_ph, window, cx));
    }

    pub(super) fn sync_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.syncing_controls = true;
        let profile = self.active_mangohud().clone();

        self.shortcut
            .update(cx, |s, cx| s.set_combo(profile.toggle_hud.clone(), cx));
        self.preset_shortcut
            .update(cx, |s, cx| s.set_combo(profile.toggle_preset.clone(), cx));
        self.logging_shortcut
            .update(cx, |s, cx| s.set_combo(profile.toggle_logging.clone(), cx));

        let gpu_key = gpu_selection_key(&profile.gpu_selection, &self.env);
        self.gpu_select
            .update(cx, |s, cx| s.set_selected_value(&gpu_key, window, cx));

        sync_text_input(
            &self.gpu_label_input,
            &profile.gpu_label_override,
            window,
            cx,
        );
        sync_text_input(
            &self.cpu_label_input,
            &profile.cpu_label_override,
            window,
            cx,
        );

        let (fps_low, fps_high) = profile.effective_fps_color_thresholds();
        sync_text_input(
            &self.fps_threshold_low_input,
            &fps_low.to_string(),
            window,
            cx,
        );
        sync_text_input(
            &self.fps_threshold_high_input,
            &fps_high.to_string(),
            window,
            cx,
        );

        self.round_corners_slider.update(cx, |s, cx| {
            s.set_value(f32::from(profile.round_corners), window, cx);
        });
        self.font_scale_slider.update(cx, |s, cx| {
            s.set_value(profile.font_scale.clamp(0.5, 2.0), window, cx);
        });
        self.bg_alpha_slider.update(cx, |s, cx| {
            s.set_value(profile.background_alpha.clamp(0.0, 1.0), window, cx);
        });
        self.alpha_slider.update(cx, |s, cx| {
            s.set_value(profile.alpha.clamp(0.1, 1.0), window, cx);
        });

        for slot in COLOR_SLOTS {
            let input = &self.color_inputs[slot as usize];
            if !input.read(cx).focus_handle(cx).is_focused(window) {
                let hex = sanitize_hex6(slot.get(&profile.custom_colors), slot.fallback());
                if input.read(cx).value().as_ref() != hex {
                    input.update(cx, |s, cx| s.set_value(hex, window, cx));
                }
            }
        }
        if let Some(slot) = self.open_color_slot
            && !self.color_wheel.read(cx).is_dragging(cx)
        {
            let hex = sanitize_hex6(slot.get(&profile.custom_colors), slot.fallback());
            let pair = color_pair_hex(slot, &profile.custom_colors);
            self.color_wheel.update(cx, |w, cx| {
                w.set_hex_if_slot(slot, &hex, pair.as_deref(), window, cx);
            });
        }
        self.syncing_controls = false;
    }

    pub(super) fn sync_preview_and_display(&mut self, cx: &mut Context<Self>) {
        let profile = self.active_mangohud().clone();
        let metal = self.active_metal().clone();
        let env = self.env.clone();
        let backend = self.backend;
        self.preview
            .update(cx, |p, cx| p.set_state(backend, profile, metal, env, cx));
        self.rebuild_display(cx);
    }

    pub(super) fn rebuild_display(&mut self, cx: &App) {
        let theme = cx.theme();
        self.theme_stamp = (theme.background, theme.foreground, theme.primary);
        self.display = build_cached_display(
            DisplayInputs {
                scope: &self.scope,
                hud_backend: self.backend,
                global: &self.global,
                game: &self.game,
                legacy_on: self.legacy_on,
                env: &self.env,
                extra_steam_args: &self.extra_steam_args,
                labels: &self.labels,
            },
            cx,
        );
    }

    pub(super) fn retranslate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.labels = HudLabels::load();
        self.rebuild_gpu_options(window, cx);
        let slot_label = self
            .open_color_slot
            .map(|s| self.labels.color_slot_labels[s as usize].clone());
        let wheel_labels = ColorWheelLabels {
            slot: slot_label.clone().unwrap_or_default(),
            brightness: self.labels.color_brightness.clone(),
            quick_swatches: self.labels.color_quick_swatches.clone(),
            reset_slot: self.labels.color_reset_slot.clone(),
            hex_input: self.labels.color_hex_input.clone(),
        };
        self.color_wheel.update(cx, |w, cx| {
            w.set_labels(wheel_labels, slot_label.is_some(), cx);
        });
        self.sync_placeholders(window, cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }
}

fn sync_text_input(input: &Entity<InputState>, desired: &str, window: &mut Window, cx: &mut App) {
    if !input.read(cx).focus_handle(cx).is_focused(window)
        && input.read(cx).value().as_ref() != desired
    {
        let value = desired.to_string();
        input.update(cx, |s, cx| s.set_value(value, window, cx));
    }
}

pub(super) fn make_text_input(
    placeholder: String,
    initial: String,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder(placeholder);
        s.set_value(initial, window, cx);
        s
    })
}

pub(super) fn detect_env_and_plan() -> (LinuxHudEnv, Option<MangoHudInstallPlan>) {
    let env = detect_linux_hud_env_effective();
    let plan = if !env.has_vulkan_layer && env.mangohud_bin_path.is_none() {
        detect_install_plan().clone()
    } else {
        None
    };
    (env, plan)
}

pub(super) fn make_shortcut_recorder(
    id: &'static str,
    default_combo: &'static str,
    initial: String,
    set_field: fn(&mut MangoHudProfile, String),
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<ShortcutRecorder> {
    let weak = cx.entity().downgrade();
    cx.new(|cx| {
        ShortcutRecorder::with_options(
            id,
            default_combo,
            initial,
            false,
            move |combo, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.edit_mangohud(window, cx, |p| set_field(p, combo.to_string()));
                });
            },
            window,
            cx,
        )
    })
}

pub(super) fn make_slider(
    min: f32,
    max: f32,
    step: f32,
    value: f32,
    cx: &mut Context<HudPanel>,
) -> Entity<SliderState> {
    cx.new(|_| {
        SliderState::new()
            .min(min)
            .max(max)
            .step(step)
            .default_value(value.clamp(min, max))
    })
}

pub(super) fn subscribe_label_input(
    input: &Entity<InputState>,
    get: fn(&MangoHudProfile) -> &str,
    set: fn(&mut MangoHudProfile, String),
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Subscription {
    cx.subscribe_in(
        input,
        window,
        move |this, state, event: &InputEvent, window, cx| {
            if this.syncing_controls {
                return;
            }
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                let clean = sanitize_hud_label(state.read(cx).value().as_ref());
                if state.read(cx).value().as_ref() != clean {
                    state.update(cx, |s, cx| s.set_value(clean.clone(), window, cx));
                }
                if clean != get(this.active_mangohud()) {
                    this.edit_mangohud(window, cx, |p| set(p, clean));
                }
            }
        },
    )
}

pub(super) fn subscribe_f32_slider(
    slider: &Entity<SliderState>,
    (min, max, scale): (f32, f32, f32),
    get: fn(&MangoHudProfile) -> f32,
    set: fn(&mut MangoHudProfile, f32),
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Subscription {
    cx.subscribe_in(
        slider,
        window,
        move |this, _, event: &SliderEvent, window, cx| {
            if this.syncing_controls {
                return;
            }
            let (v, released) = slider_event_value(event);
            let quantized = ((v.clamp(min, max) * scale).round()) / scale;
            if (quantized - get(this.active_mangohud())).abs() > 0.001 {
                this.edit_mangohud_slider(released, window, cx, |p| set(p, quantized));
            }
        },
    )
}

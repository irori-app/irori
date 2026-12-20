//! Persistence, live MangoHud config syncing, and control synchronization for [`HudPanel`].

use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, PathPromptOptions, Subscription, Window,
};
use irori_core::hud::{
    MAX_FPS_COLOR_THRESHOLD, MIN_FPS_COLOR_THRESHOLD, sanitize_hex6, sanitize_hud_label,
};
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
use irori_ui::i18n::t;
use irori_ui::perf::perf_domain::mirror_custom_presets;
use irori_ui::theme::theme_hud_colors;

use crate::hud::shortcut_recorder::ShortcutRecorder;

use super::helpers::{
    COLOR_SLOTS, ColorSlot, DisplayInputs, build_cached_display, build_gpu_options,
    gpu_selection_key, hud_conf_name, legacy_hud_toggle, read_hud_settings, resolve_hud_for_scope,
};
use super::{HudPanel, HudPanelScope, color_wheel_args};

type SliderDef = (
    (f32, f32, f32, f32),
    fn(&MangoHudProfile) -> f32,
    fn(&mut MangoHudProfile, f32),
);

const SLIDER_DEFS: [SliderDef; 4] = [
    (
        (0.0, 24.0, 1.0, 1.0),
        |p| f32::from(p.round_corners),
        |p, v| p.round_corners = v.round().clamp(0.0, 24.0) as u8,
    ),
    (
        (0.5, 2.0, 0.1, 10.0),
        |p| p.font_scale,
        |p, v| p.font_scale = v,
    ),
    (
        (0.0, 1.0, 0.05, 20.0),
        |p| p.background_alpha,
        |p, v| p.background_alpha = v,
    ),
    ((0.1, 1.0, 0.05, 20.0), |p| p.alpha, |p, v| p.alpha = v),
];

pub(in crate::hud) fn mangohud_conf_ctx(
    profile: &MangoHudProfile,
    env: &LinuxHudEnv,
    cx: &App,
) -> ConfRenderContext {
    ConfRenderContext {
        detected_gpu_label: default_gpu_short_label(&profile.gpu_selection, &env.gpus),
        detected_cpu_label: env.cpu_label.clone(),
        gpu_vendor: default_gpu_vendor(&profile.gpu_selection, &env.gpus),
        cpu_vendor: env.cpu_vendor,
        pci_dev: resolve_pci_dev(&profile.gpu_selection, &env.gpus),
        theme_colors: Some(theme_hud_colors(cx.theme())),
    }
}

pub(super) fn cpu_placeholder(env: &LinuxHudEnv) -> String {
    match env.cpu_label.trim() {
        "" => "CPU".to_string(),
        _ => env.cpu_label.clone(),
    }
}

impl HudPanel {
    pub(super) fn is_steam(&self) -> bool {
        matches!(self.scope, HudPanelScope::PerGame { is_steam: true, .. })
    }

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
                let mut m = next.mangohud.clone();
                mirror_custom_presets(&mut next, &mut m);
                next.mangohud = m;
                if next.mangohud.palette == HudColorPalette::SyncIroriTheme {
                    next.cached_theme_colors = Some(theme_hud_colors(cx.theme()));
                }
                self.global = next.clone();
                backend(cx).settings.update_app(|a| a.hud = next);
            }
            HudPanelScope::PerGame { id, .. } => {
                if let Some(p) = self.game.custom_mangohud.as_mut() {
                    sync_global_too = mirror_custom_presets(&mut self.global, p);
                }
                if sync_global_too {
                    let mut m = self.global.mangohud.clone();
                    self.global.hydrate_profile(&mut m);
                    self.global.mangohud = m;
                    let g = self.global.clone();
                    backend(cx).settings.update_app(|a| a.hud = g);
                }
                let val = (self.game != GameHudSettings::default())
                    .then(|| serde_json::to_value(&self.game).ok())
                    .flatten();
                backend(cx).settings.set_game_value(id, "iroriGameHud", val);
            }
        }
        self.sync_scope_mangohud(
            &self.scope,
            &self.game,
            (fps_limit_update, no_display_update),
            cx,
        );
        if sync_global_too {
            self.sync_scope_mangohud(
                &HudPanelScope::Global,
                &GameHudSettings::default(),
                (None, None),
                cx,
            );
        }
    }

    pub(in crate::hud) fn sync_live_mangohud_config(&self, cx: &App) {
        self.sync_scope_mangohud(&self.scope, &self.game, (None, None), cx);
    }

    fn sync_scope_mangohud(
        &self,
        scope: &HudPanelScope,
        game: &GameHudSettings,
        (fps_limit_update, no_display_update): (Option<Option<u32>>, Option<bool>),
        cx: &App,
    ) {
        if self.backend == HudBackend::Rtss {
            match &self.scope {
                HudPanelScope::Global => {
                    backend(cx).schedule_global_mangohud_live(fps_limit_update, no_display_update);
                }
                HudPanelScope::PerGame { id, .. } => {
                    let profile = self.active_mangohud().clone();
                    backend(cx).schedule_game_mangohud_live(
                        id.clone(),
                        profile,
                        fps_limit_update,
                        no_display_update,
                    );
                }
            }
            return;
        }
        if self.backend != HudBackend::MangoHud {
            return;
        }
        let ResolvedHud::MangoHudProfile(profile) =
            resolve_hud_for_scope(scope, self.backend, &self.global, game, cx)
        else {
            return;
        };
        let ctx = mangohud_conf_ctx(&profile, &self.env, cx);
        backend(cx).schedule_live_mangohud_sync(LiveMangoHudSync {
            conf_name: hud_conf_name(scope, game),
            config_body: render_mangohud_conf(&profile, &ctx),
            presets_body: render_mangohud_presets(&profile),
            fps_limit_update,
            no_display_update,
        });
    }

    fn mutate_mangohud(&mut self, f: impl FnOnce(&mut MangoHudProfile)) {
        match &self.scope {
            HudPanelScope::Global => f(&mut self.global.mangohud),
            HudPanelScope::PerGame { .. } => {
                self.ensure_per_game_custom();
                if let Some(p) = self.game.custom_mangohud.as_mut() {
                    f(p);
                }
            }
        }
    }

    fn refresh_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_controls(window, cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }

    fn finish_mangohud_change(
        &mut self,
        prev: (Option<u32>, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = self.active_mangohud();
        self.persist_current_with_updates(
            (next.fps_limit != prev.0).then_some(next.fps_limit),
            (next.no_display != prev.1).then_some(next.no_display),
            cx,
        );
        self.refresh_ui(window, cx);
    }

    pub(super) fn edit_mangohud(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MangoHudProfile),
    ) {
        let prev = {
            let p = self.active_mangohud();
            (p.fps_limit, p.no_display)
        };
        self.mutate_mangohud(f);
        self.finish_mangohud_change(prev, window, cx);
    }

    pub(super) fn edit_mangohud_slider(
        &mut self,
        released: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MangoHudProfile),
    ) {
        self.mutate_mangohud(f);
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

    /// Whether a live HUD preview test or RTSS operation is active.
    pub(crate) fn has_active_work(&self, cx: &App) -> bool {
        self.preview.read(cx).has_active_work() || self.rtss.has_active_work()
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
            let (hex, pair) = color_wheel_args(slot, &self.active_mangohud().custom_colors);
            self.color_wheel.update(cx, |w, cx| {
                w.set_slot(slot, slot.label(), &hex, pair.as_deref(), window, cx);
            });
            cx.notify();
        } else if self.open_color_slot == Some(slot) {
            self.open_color_slot = None;
            cx.notify();
        }
    }

    pub(super) fn reset_custom_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_mangohud(window, cx, |p| p.custom_colors = ThemeHudColors::default());
    }

    pub(super) fn choose_log_output_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.hud.logging.folder_label")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let folder = dir.to_string_lossy().to_string();
                let _ = this.update_in(cx, |this, w, cx| {
                    this.edit_mangohud(w, cx, |p| p.log_output_folder = folder);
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
            let was_compact = p.hud_compact;
            p.hud_compact = false;
            p.hud_no_margin = false;
            if was_compact {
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
        set_input_if_changed(&self.color_inputs[slot as usize], clean.clone(), window, cx);
        self.edit_mangohud_slider(released, window, cx, |p| {
            slot.set(&mut p.custom_colors, clean)
        });
    }

    pub(super) fn edit_metal(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MetalHudSettings),
    ) {
        match &self.scope {
            HudPanelScope::Global => f(&mut self.global.metal),
            HudPanelScope::PerGame { .. } => {
                self.ensure_per_game_custom();
                if let Some(m) = self.game.custom_metal.as_mut() {
                    f(m);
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
        self.refresh_ui(window, cx);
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
        self.refresh_ui(window, cx);
    }

    pub(super) fn restore_game_from_global(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.scope, HudPanelScope::PerGame { .. }) {
            return;
        }
        let prev = {
            let p = self.active_mangohud();
            (p.fps_limit, p.no_display)
        };
        self.game.restore_from_global(&self.global);
        self.finish_mangohud_change(prev, window, cx);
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
        self.refresh_ui(window, cx);
    }

    pub(super) fn rebuild_gpu_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.syncing_controls = true;
        let sel = self.active_mangohud().gpu_selection.clone();
        let (items, key) = (
            build_gpu_options(&self.env, &sel),
            gpu_selection_key(&sel, &self.env),
        );
        self.gpu_select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            s.set_selected_value(&key, window, cx);
        });
        self.syncing_controls = false;
    }

    pub(super) fn sync_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gpu_ph = default_gpu_short_label(&self.active_mangohud().gpu_selection, &self.env.gpus);
        let cpu_ph = cpu_placeholder(&self.env);
        self.gpu_label_input
            .update(cx, |s, cx| s.set_placeholder(gpu_ph, window, cx));
        self.cpu_label_input
            .update(cx, |s, cx| s.set_placeholder(cpu_ph, window, cx));
    }

    pub(super) fn sync_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.syncing_controls = true;
        let p = self.active_mangohud().clone();

        for (rec, combo) in [
            (&self.shortcut, p.toggle_hud.clone()),
            (&self.quick_shortcut, p.toggle_hud.clone()),
            (&self.preset_shortcut, p.toggle_preset.clone()),
            (&self.logging_shortcut, p.toggle_logging.clone()),
        ] {
            rec.update(cx, |s, cx| s.set_combo(combo, cx));
        }
        let gpu_key = gpu_selection_key(&p.gpu_selection, &self.env);
        self.gpu_select
            .update(cx, |s, cx| s.set_selected_value(&gpu_key, window, cx));

        let (lo, hi) = p.effective_fps_color_thresholds();
        let (lo_s, hi_s) = (lo.to_string(), hi.to_string());
        for (input, val) in [
            (&self.gpu_label_input, p.gpu_label_override.as_str()),
            (&self.cpu_label_input, p.cpu_label_override.as_str()),
            (&self.fps_threshold_low_input, lo_s.as_str()),
            (&self.fps_threshold_high_input, hi_s.as_str()),
        ] {
            if !input.read(cx).focus_handle(cx).is_focused(window) {
                set_input_if_changed(input, val.to_string(), window, cx);
            }
        }
        for (slider, ((min, max, _, _), get, _)) in self.sliders.iter().zip(SLIDER_DEFS) {
            slider.update(cx, |s, cx| s.set_value(get(&p).clamp(min, max), window, cx));
        }
        for slot in COLOR_SLOTS {
            let input = &self.color_inputs[slot as usize];
            if !input.read(cx).focus_handle(cx).is_focused(window) {
                let hex = sanitize_hex6(slot.get(&p.custom_colors), slot.fallback());
                set_input_if_changed(input, hex, window, cx);
            }
        }
        if let Some(slot) = self.open_color_slot
            && !self.color_wheel.read(cx).is_dragging(cx)
        {
            let (hex, pair) = color_wheel_args(slot, &p.custom_colors);
            self.color_wheel.update(cx, |w, cx| {
                w.set_hex_if_slot(slot, &hex, pair.as_deref(), window, cx);
            });
        }
        self.syncing_controls = false;
    }

    pub(super) fn sync_preview_and_display(&mut self, cx: &mut Context<Self>) {
        let (profile, metal, env, backend) = (
            self.active_mangohud().clone(),
            self.active_metal().clone(),
            self.env.clone(),
            self.backend,
        );
        self.preview
            .update(cx, |p, cx| p.set_state(backend, profile, metal, env, cx));
        self.rebuild_display(cx);
    }

    pub(super) fn rebuild_display(&mut self, cx: &App) {
        let th = cx.theme();
        self.theme_stamp = (th.background, th.foreground, th.primary);
        self.display = build_cached_display(
            DisplayInputs {
                scope: &self.scope,
                hud_backend: self.backend,
                global: &self.global,
                game: &self.game,
                legacy_on: self.legacy_on,
                env: &self.env,
                extra_steam_args: &self.extra_steam_args,
            },
            cx,
        );
    }

    pub(super) fn retranslate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rebuild_gpu_options(window, cx);
        let slot_label = self.open_color_slot.map(ColorSlot::label);
        self.color_wheel
            .update(cx, |w, cx| w.refresh_labels(slot_label, cx));
        self.sync_placeholders(window, cx);
        self.sync_preview_and_display(cx);
        cx.notify();
    }
}

fn set_input_if_changed(input: &Entity<InputState>, val: String, w: &mut Window, cx: &mut App) {
    if input.read(cx).value().as_ref() != val {
        input.update(cx, |s, cx| s.set_value(val, w, cx));
    }
}

fn make_committed_input(
    placeholder: String,
    initial: String,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
    f: impl Fn(&mut HudPanel, &Entity<InputState>, &mut Window, &mut Context<HudPanel>) + 'static,
) -> Entity<InputState> {
    let input = cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder(placeholder);
        s.set_value(initial, window, cx);
        s
    });
    subs.push(cx.subscribe_in(
        &input,
        window,
        move |this, state, ev: &InputEvent, w, cx| {
            if !this.syncing_controls
                && matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. })
            {
                f(this, state, w, cx);
            }
        },
    ));
    input
}

pub(super) fn detect_env_and_plan() -> (LinuxHudEnv, Option<MangoHudInstallPlan>) {
    let env = detect_linux_hud_env_effective();
    let plan = (!env.has_vulkan_layer && env.mangohud_bin_path.is_none())
        .then(|| detect_install_plan().clone())
        .flatten();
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
            move |combo, w, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.edit_mangohud(w, cx, |p| set_field(p, combo.to_string()));
                });
            },
            window,
            cx,
        )
    })
}

pub(super) fn init_label_input(
    placeholder: String,
    profile: &MangoHudProfile,
    get: fn(&MangoHudProfile) -> &str,
    set: fn(&mut MangoHudProfile, String),
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<InputState> {
    make_committed_input(
        placeholder,
        get(profile).to_string(),
        subs,
        window,
        cx,
        move |this, state, w, cx| {
            let clean = sanitize_hud_label(state.read(cx).value().as_ref());
            set_input_if_changed(state, clean.clone(), w, cx);
            if clean != get(this.active_mangohud()) {
                this.edit_mangohud(w, cx, |p| set(p, clean));
            }
        },
    )
}

pub(super) fn init_fps_cap_input(
    scope: &HudPanelScope,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<InputState> {
    let initial = {
        let b = backend(cx);
        let gs = match scope {
            HudPanelScope::PerGame { id, .. } => b.settings.game(id),
            HudPanelScope::Global => b.settings.app().game.clone(),
        };
        if gs.enable_dxvk_fps_limit {
            irori_runtime::frame_limit::parse_fps(&gs.dxvk_fps_cap)
                .map(|v| v.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        }
    };
    make_committed_input(
        "FPS".into(),
        initial,
        subs,
        window,
        cx,
        |this, state, w, cx| {
            let raw = state.read(cx).value().trim().to_string();
            let next = if raw.is_empty() || raw == "0" {
                None
            } else {
                irori_runtime::frame_limit::parse_fps(&raw)
            };
            if next.is_some() || raw.is_empty() || raw == "0" {
                this.apply_rtss_fps_cap(next, w, cx);
            } else {
                let cur = this
                    .read_rtss_fps_cap(cx)
                    .0
                    .map(|v| v.to_string())
                    .unwrap_or_default();
                this.syncing_controls = true;
                state.update(cx, |s, cx| s.set_value(cur, w, cx));
                this.syncing_controls = false;
            }
        },
    )
}

pub(super) fn init_fps_threshold_input(
    default: u32,
    initial: u32,
    is_low: bool,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<InputState> {
    make_committed_input(
        default.to_string(),
        initial.to_string(),
        subs,
        window,
        cx,
        move |this, state, w, cx| {
            let (cur_low, cur_high) = this.active_mangohud().effective_fps_color_thresholds();
            let parsed = state.read(cx).value().trim().parse::<u32>().ok();
            let (next_low, next_high, display) = if is_low {
                let low = parsed
                    .map(|v| v.clamp(MIN_FPS_COLOR_THRESHOLD, MAX_FPS_COLOR_THRESHOLD - 1))
                    .unwrap_or(cur_low);
                (low, cur_high.max(low + 1), low.to_string())
            } else {
                let high = parsed
                    .map(|v| v.clamp(cur_low + 1, MAX_FPS_COLOR_THRESHOLD))
                    .unwrap_or(cur_high);
                (cur_low, high, high.to_string())
            };
            set_input_if_changed(state, display, w, cx);
            if (next_low, next_high) != (cur_low, cur_high) {
                this.edit_mangohud(w, cx, |p| p.set_fps_color_thresholds(next_low, next_high));
            }
        },
    )
}

pub(super) fn init_sliders(
    profile: &MangoHudProfile,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> [Entity<SliderState>; 4] {
    SLIDER_DEFS.map(|((min, max, step, scale), get, set)| {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(min)
                .max(max)
                .step(step)
                .default_value(get(profile).clamp(min, max))
        });
        subs.push(
            cx.subscribe_in(&slider, window, move |this, _, ev: &SliderEvent, w, cx| {
                if this.syncing_controls {
                    return;
                }
                let (v, released) = match ev {
                    SliderEvent::Change(v) => (v.start(), false),
                    SliderEvent::Release(v) => (v.start(), true),
                };
                let q = ((v.clamp(min, max) * scale).round()) / scale;
                if (q - get(this.active_mangohud())).abs() > 0.001 {
                    this.edit_mangohud_slider(released, w, cx, |p| set(p, q));
                }
            }),
        );
        slider
    })
}

pub(super) fn init_color_inputs(
    profile: &MangoHudProfile,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> [Entity<InputState>; 10] {
    COLOR_SLOTS.map(|slot| {
        let initial = sanitize_hex6(slot.get(&profile.custom_colors), slot.fallback());
        make_committed_input(
            slot.fallback().to_string(),
            initial,
            subs,
            window,
            cx,
            move |this, state, w, cx| {
                let hex = sanitize_hex6(state.read(cx).value().as_ref(), slot.fallback());
                set_input_if_changed(state, hex.clone(), w, cx);
                let cur = sanitize_hex6(
                    slot.get(&this.active_mangohud().custom_colors),
                    slot.fallback(),
                );
                if hex != cur {
                    this.edit_mangohud(w, cx, |p| slot.set(&mut p.custom_colors, hex.clone()));
                }
                if this.open_color_slot == Some(slot) {
                    let (_, pair) = color_wheel_args(slot, &this.active_mangohud().custom_colors);
                    this.color_wheel.update(cx, |wheel, cx| {
                        wheel.set_hex_if_slot(slot, &hex, pair.as_deref(), w, cx);
                    });
                }
            },
        )
    })
}

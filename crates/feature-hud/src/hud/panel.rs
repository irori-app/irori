//! Performance HUD settings panel (MangoHud on Linux, Metal HUD on macOS).
//!
//! Supports both Global application defaults and Per-Game overrides (including
//! native Linux OpenGL legacy wrapper visibility and Steam Launch Options
//! snippet generation).

use irori_services_media_tuning::MediaTuningServiceExt as _;
mod helpers;
mod missing_banner;
mod position_grid;
mod render;
mod rtss_banner;
mod sections;
mod sections_colors;
mod sections_fps_cap;
mod sections_layout;
mod sections_metrics;
mod sections_rtss;
mod sections_steam;
mod state;
mod studio;
#[cfg(test)]
mod tests;

use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::slider::SliderState;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window, div, rems,
};
use irori_core::hud::{
    DEFAULT_FPS_COLOR_HIGH, DEFAULT_FPS_COLOR_LOW, DEFAULT_TOGGLE_HUD, DEFAULT_TOGGLE_LOGGING,
    DEFAULT_TOGGLE_PRESET, sanitize_hex6,
};
use irori_core::{
    GameHudMode, GameHudSettings, GlobalHudMode, GlobalHudSettings, HudBackend, MangoHudProfile,
    MetalHudSettings, ThemeHudColors,
};
use irori_runtime::hud::hardware_linux::{
    LinuxHudEnv, cached_linux_hud_env_effective, default_gpu_short_label,
};
use irori_services::mangohud::install::{MangoHudInstallPlan, cached_install_plan};
use irori_ui::hooks::{HudPanelScope, OpenFpsCapCb};
use irori_ui::i18n::{LanguageStamp, t};
use irori_ui::models;
use irori_ui::settings_widgets::muted;

use crate::hud::color_wheel::HudColorWheel;
use crate::hud::preview::HudPreview;
use crate::hud::shortcut_recorder::ShortcutRecorder;

pub(super) use self::helpers::ColorSlot;
use self::helpers::{
    CachedDisplay, DisplayInputs, HudOption, build_cached_display, build_gpu_options,
    effective_global_mode, effective_mangohud_profile, effective_metal_settings, gpu_selection_key,
    legacy_hud_toggle, parse_gpu_selection_key, read_hud_settings,
};
use self::missing_banner::MangoHudInstallState;
use self::rtss_banner::{RtssPanelState, windows_env_to_hud_env};
pub(super) use self::state::mangohud_conf_ctx;
use self::state::{
    cpu_placeholder, detect_env_and_plan, init_color_inputs, init_fps_cap_input,
    init_fps_threshold_input, init_label_input, init_sliders, make_shortcut_recorder,
};

fn color_wheel_args(slot: ColorSlot, colors: &ThemeHudColors) -> (String, Option<String>) {
    let hex = sanitize_hex6(slot.get(colors), slot.fallback());
    let pair = match slot {
        ColorSlot::Background => Some(ColorSlot::Text),
        ColorSlot::Text => Some(ColorSlot::Background),
        _ => None,
    }
    .map(|other| sanitize_hex6(other.get(colors), other.fallback()));
    (hex, pair)
}

fn init_color_wheel(
    colors: &ThemeHudColors,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<HudColorWheel> {
    let slot = ColorSlot::Background;
    let (hex, pair) = color_wheel_args(slot, colors);
    let weak = cx.entity().downgrade();
    cx.new(|cx| {
        HudColorWheel::new(
            slot,
            slot.label(),
            &hex,
            pair.as_deref(),
            move |slot, hex, released, w, cx| {
                drop(weak.update(cx, |this, cx| {
                    this.edit_mangohud_color(slot, hex, released, w, cx);
                }));
            },
            window,
            cx,
        )
    })
}

/// Emitted when the user clicks the `FPS cap` shortcut chip inside per-game
/// [`HudPanel`], asking the host view to switch in-place to `Performance` and
/// highlight `Limit frame rate`.
#[derive(Debug, Clone, Copy)]
pub struct OpenFpsCap;

impl EventEmitter<OpenFpsCap> for HudPanel {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HudTab {
    #[default]
    Metrics,
    Layout,
    Appearance,
    Rtss,
}

/// Complete Performance HUD configuration panel for Global or Per-Game settings.
pub struct HudPanel {
    scope: HudPanelScope,
    backend: HudBackend,
    pinned_preview: bool,
    metric_search: Entity<InputState>,
    studio_options: bool,
    studio_zoom: bool,
    #[cfg(target_os = "linux")]
    next_manager: Option<Entity<irori_ui::next_hud::Panel>>,
    inline_slot: Option<ColorSlot>,
    undo_profile: Option<(Box<MangoHudProfile>, bool)>,
    preview_used: bool,
    inline_field: Option<&'static str>,
    customizing: bool,
    expanded_preview: bool,
    gamescope_metrics: Option<bool>,
    next_preview: bool,
    palette_open: bool,
    layout_open: bool,
    extra_controls: bool,
    color_guide: Option<gpui_kit::Task<()>>,
    fps_form: Option<irori_ui::hooks::tuning::FrameRateBinding>,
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
    rtss: RtssPanelState,
    /// Legacy `showMangohud` (Linux) or `showFps` (macOS) toggle, which
    /// counts as "On" while the global mode is Off.
    legacy_on: bool,
    display: CachedDisplay,
    language: LanguageStamp,
    theme_stamp: (Hsla, Hsla, Hsla),

    preview: Entity<HudPreview>,
    shortcut: Entity<ShortcutRecorder>,
    quick_shortcut: Entity<ShortcutRecorder>,
    preset_shortcut: Entity<ShortcutRecorder>,
    logging_shortcut: Entity<ShortcutRecorder>,
    gpu_select: Entity<SelectState<Vec<HudOption>>>,
    gpu_label_input: Entity<InputState>,
    cpu_label_input: Entity<InputState>,
    fps_cap_input: Entity<InputState>,
    fps_threshold_low_input: Entity<InputState>,
    fps_threshold_high_input: Entity<InputState>,
    /// Sliders ordered: `[round_corners, font_scale, background_alpha, alpha]`.
    sliders: [Entity<SliderState>; 4],
    color_inputs: [Entity<InputState>; 10],
    color_wheel: Entity<HudColorWheel>,
    open_color_slot: Option<ColorSlot>,
    slider_debounce: Option<Task<()>>,
    syncing_controls: bool,
    on_open_fps_cap: Option<OpenFpsCapCb>,
    _subscriptions: Vec<Subscription>,
}

impl HudPanel {
    fn make_preview(
        scope: &HudPanelScope,
        hud_backend: HudBackend,
        p: &MangoHudProfile,
        active_metal: MetalHudSettings,
        env: &LinuxHudEnv,
        cx: &mut Context<Self>,
    ) -> Entity<HudPreview> {
        let scene = match scope {
            HudPanelScope::PerGame { id, .. } => irori_ui::backend(cx).game(id),
            HudPanelScope::Global => irori_ui::backend(cx)
                .recent_games(false)
                .into_iter()
                .find(|g| g.hero_art().is_some() || g.wide_cover_art().is_some()),
        };
        cx.new(|cx| {
            let mut preview =
                HudPreview::new(hud_backend, p.clone(), active_metal, env.clone(), cx);
            preview.art = scene.and_then(|g| {
                g.hero_art()
                    .or_else(|| g.wide_cover_art())
                    .map(str::to_owned)
            });
            preview
        })
    }
    fn shortcut_recorders(
        p: &MangoHudProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Entity<ShortcutRecorder>; 4] {
        [
            (
                "hud-shortcut",
                DEFAULT_TOGGLE_HUD,
                p.toggle_hud.clone(),
                (|p, v| p.toggle_hud = v) as fn(&mut MangoHudProfile, String),
            ),
            (
                "hud-quick-shortcut",
                DEFAULT_TOGGLE_HUD,
                p.toggle_hud.clone(),
                |p, v| p.toggle_hud = v,
            ),
            (
                "hud-preset-shortcut",
                DEFAULT_TOGGLE_PRESET,
                p.toggle_preset.clone(),
                |p, v| p.toggle_preset = v,
            ),
            (
                "hud-logging-shortcut",
                DEFAULT_TOGGLE_LOGGING,
                p.toggle_logging.clone(),
                |p, v| p.toggle_logging = v,
            ),
        ]
        .map(|(id, def, cur, set)| make_shortcut_recorder(id, def, cur, set, window, cx))
    }
    fn gpu_selector(
        env: &LinuxHudEnv,
        p: &MangoHudProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SelectState<Vec<HudOption>>> {
        let gpu_items = build_gpu_options(env, &p.gpu_selection);
        let gpu_key = gpu_selection_key(&p.gpu_selection, env);
        cx.new(|cx| {
            let mut s = SelectState::new(gpu_items, None, window, cx);
            s.set_selected_value(&gpu_key, window, cx);
            s
        })
    }

    pub fn new(
        scope: HudPanelScope,
        backend_override: Option<HudBackend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hud_backend = backend_override.unwrap_or_else(HudBackend::current);
        let (global, game) = read_hud_settings(&scope, cx);
        let p = effective_mangohud_profile(&scope, &global, &game);
        let active_metal = effective_metal_settings(&scope, &global, &game);
        let cached_env = cached_environment(hud_backend, cx);
        let rtss = RtssPanelState::new(hud_backend, cx);
        let env_loaded = hud_backend != HudBackend::MangoHud || cached_env.is_some();
        let env = cached_env.unwrap_or_default();
        let missing_now = env_loaded && !env.has_vulkan_layer && env.mangohud_bin_path.is_none();
        let cached_plan = (hud_backend == HudBackend::MangoHud && missing_now)
            .then(|| cached_install_plan().cloned())
            .flatten();
        let plan_needed = hud_backend == HudBackend::MangoHud
            && (!env_loaded || (missing_now && cached_plan.is_none()));
        let mangohud_install_plan = cached_plan.flatten();

        let preview = Self::make_preview(&scope, hud_backend, &p, active_metal, &env, cx);
        let [shortcut, quick_shortcut, preset_shortcut, logging_shortcut] =
            Self::shortcut_recorders(&p, window, cx);
        let gpu_select = Self::gpu_selector(&env, &p, window, cx);
        let settings_model = models(cx).settings.clone();
        let metric_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.common.search_settings"))
        });
        let mut subscriptions = vec![
            cx.subscribe(
                &metric_search,
                |_, _, e: &gpui_kit::component::input::InputEvent, cx| {
                    if matches!(e, gpui_kit::component::input::InputEvent::Change) {
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &gpu_select,
                window,
                |this, _, event: &SelectEvent<Vec<HudOption>>, w, cx| {
                    if !this.syncing_controls
                        && let SelectEvent::Confirm(Some(key)) = event
                    {
                        let sel = parse_gpu_selection_key(key, &this.env);
                        if sel != this.active_mangohud().gpu_selection {
                            this.edit_mangohud(w, cx, |p| p.gpu_selection = sel);
                            this.sync_placeholders(w, cx);
                        }
                    }
                },
            ),
            cx.observe_in(&settings_model, window, |this, _, w, cx| {
                this.reload_from_settings(w, cx)
            }),
        ];

        subscriptions.extend(Self::preview_edits(&preview, window, cx));
        let gpu_label_input = init_label_input(
            default_gpu_short_label(&p.gpu_selection, &env.gpus),
            &p,
            |p| &p.gpu_label_override,
            |p, v| p.gpu_label_override = v,
            &mut subscriptions,
            window,
            cx,
        );
        let cpu_label_input = init_label_input(
            cpu_placeholder(&env),
            &p,
            |p| &p.cpu_label_override,
            |p, v| p.cpu_label_override = v,
            &mut subscriptions,
            window,
            cx,
        );
        let fps_cap_input = init_fps_cap_input(&scope, &mut subscriptions, window, cx);

        let (fps_low, fps_high) = p.effective_fps_color_thresholds();
        let fps_threshold_low_input = init_fps_threshold_input(
            DEFAULT_FPS_COLOR_LOW,
            fps_low,
            true,
            &mut subscriptions,
            window,
            cx,
        );
        let fps_threshold_high_input = init_fps_threshold_input(
            DEFAULT_FPS_COLOR_HIGH,
            fps_high,
            false,
            &mut subscriptions,
            window,
            cx,
        );

        let sliders = init_sliders(&p, &mut subscriptions, window, cx);
        let color_inputs = init_color_inputs(&p, &mut subscriptions, window, cx);

        let color_wheel = init_color_wheel(&p.custom_colors, window, cx);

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
            },
            cx,
        );
        let th = cx.theme();
        let panel = Self {
            scope,
            backend: hud_backend,
            pinned_preview: false,
            metric_search,
            studio_options: false,
            studio_zoom: false,
            inline_slot: None,
            inline_field: None,
            undo_profile: None,
            preview_used: false,
            #[cfg(target_os = "linux")]
            next_manager: None,
            customizing: false,
            expanded_preview: false,
            gamescope_metrics: None,
            next_preview: false,
            palette_open: false,
            layout_open: false,
            extra_controls: false,
            color_guide: None,
            fps_form: None,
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
            rtss,
            legacy_on,
            display,
            language: LanguageStamp::new(),
            theme_stamp: (th.background, th.foreground, th.primary),
            preview,
            shortcut,
            quick_shortcut,
            preset_shortcut,
            logging_shortcut,
            gpu_select,
            gpu_label_input,
            cpu_label_input,
            fps_cap_input,
            fps_threshold_low_input,
            fps_threshold_high_input,
            sliders,
            color_inputs,
            color_wheel,
            open_color_slot: None,
            slider_debounce: None,
            syncing_controls: false,
            on_open_fps_cap: None,
            _subscriptions: subscriptions,
        };

        if plan_needed {
            panel.spawn_mangohud_env_detection(env_loaded, window, cx);
        } else if hud_backend == HudBackend::MangoHud {
            panel.sync_live_mangohud_config(cx);
        }

        panel
    }

    fn spawn_mangohud_env_detection(
        &self,
        env_loaded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detect_task = irori_ui::state::run_infallible(cx, async {
            tokio::task::spawn_blocking(detect_env_and_plan)
                .await
                .unwrap_or_else(|_| detect_env_and_plan())
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some((env, plan)) = detect_task.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    let first_load = !this.env_loaded;
                    this.env = env;
                    this.env_loaded = true;
                    this.mangohud_install_plan = plan;
                    if first_load {
                        this.rebuild_gpu_options(w, cx);
                        this.sync_placeholders(w, cx);
                        this.sync_preview_and_display(cx);
                        this.sync_live_mangohud_config(cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        if env_loaded {
            self.sync_live_mangohud_config(cx);
        }
    }

    pub fn backend(&self) -> HudBackend {
        self.backend
    }

    pub fn with_pinned_preview(mut self, pinned: bool) -> Self {
        self.pinned_preview = pinned;
        self
    }

    pub fn with_open_fps_cap(mut self, cb: OpenFpsCapCb) -> Self {
        self.on_open_fps_cap = Some(cb);
        self
    }

    fn scope_notice(&self) -> Option<(&'static str, SharedString)> {
        matches!(
            self.scope,
            HudPanelScope::PerGame { ref id, .. } if id.runner == irori_core::Runner::Launchers
        )
        .then(|| {
            (
                "hud-launcher-restart-notice",
                t("settings.hud.launcher_restart_notice"),
            )
        })
    }

    fn show_opengl_compat(&self) -> bool {
        self.backend == HudBackend::MangoHud
            && matches!(
                self.scope,
                HudPanelScope::PerGame { ref id, is_steam: false, .. }
                    if id.runner != irori_core::Runner::Launchers
            )
    }

    fn is_editing_profile(&self) -> bool {
        match &self.scope {
            HudPanelScope::Global => self.effective_global_mode() == GlobalHudMode::IroriProfile,
            HudPanelScope::PerGame { .. } => match self.game.mode {
                GameHudMode::Custom => true,
                GameHudMode::Disabled | GameHudMode::MangoHudUserConfig => false,
                GameHudMode::InheritGlobal => {
                    self.effective_global_mode() == GlobalHudMode::IroriProfile
                }
            },
        }
    }

    pub(super) fn using_user_config(&self) -> bool {
        self.backend == HudBackend::MangoHud
            && match &self.scope {
                HudPanelScope::Global => {
                    self.effective_global_mode() == GlobalHudMode::MangoHudUserConfig
                }
                HudPanelScope::PerGame { .. } => {
                    self.game.mode == GameHudMode::MangoHudUserConfig
                        || (self.game.mode == GameHudMode::InheritGlobal
                            && self.effective_global_mode() == GlobalHudMode::MangoHudUserConfig)
                }
            }
    }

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
            HudPanelScope::PerGame { .. } if self.game.mode == GameHudMode::Custom => self
                .game
                .custom_mangohud
                .as_ref()
                .unwrap_or(&self.global.mangohud),
            _ => &self.global.mangohud,
        }
    }

    fn active_metal(&self) -> &MetalHudSettings {
        match &self.scope {
            HudPanelScope::PerGame { .. } if self.game.mode == GameHudMode::Custom => self
                .game
                .custom_metal
                .as_ref()
                .unwrap_or(&self.global.metal),
            _ => &self.global.metal,
        }
    }

    pub(crate) fn show_overview(&mut self, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.layout_open = false;
        self.customizing = false;
        self.expanded_preview = false;
        self.inline_slot = None;
        self.inline_field = None;
        self.open_color_slot = None;
        cx.notify();
    }
    pub(crate) fn bind_frame_rate(
        &mut self,
        form: irori_ui::hooks::tuning::FrameRateBinding,
        cx: &mut Context<Self>,
    ) {
        self.fps_form = Some(form.clone());
        #[cfg(target_os = "linux")]
        if self.game.use_next.unwrap_or(self.global.use_next)
            && irori_runtime::next_hud::supported()
            && self.next_manager.is_none()
        {
            self.next_manager = Some(cx.new(irori_ui::next_hud::Panel::compact));
        }
        // The per-game form can still be mutably borrowed while binding its HUD.
        let panel = cx.entity();
        cx.defer(move |cx| {
            panel.update(cx, |p, cx| {
                p.sync_preview_and_display(cx);
                cx.notify();
            })
        });
        let interactive = self.is_editing_profile();
        self.preview.update(cx, |p, cx| {
            p.studio = true;
            p.interactive = interactive;

            p.set_scene(crate::hud::preview::PreviewScene::Mixed, cx);
        });
        let weak = cx.entity().downgrade();
        self._subscriptions.extend(form.observe(
            std::rc::Rc::new(move |cx| {
                let Some(entity) = weak.upgrade() else { return };
                entity.update(cx, |panel, cx| {
                    #[cfg(target_os = "linux")]
                    let resized = panel.preview.read(cx).monitor_size
                        != irori_runtime::next_hud::display_size();
                    #[cfg(not(target_os = "linux"))]
                    let resized = false;
                    if resized
                        || panel.next_preview != panel.next_layout(cx)
                        || panel.preview.read(cx).profile.fps_limit != panel.preview_cap(cx)
                    {
                        panel.sync_preview_and_display(cx);
                    }
                    cx.notify()
                })
            }),
            cx,
        ));
    }

    pub(crate) fn set_tab_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        self.layout_open = self.fps_form.is_some() && id == "layout";
        if self.layout_open {
            self.close_inline(cx);
            self.palette_open = false;
            return;
        }
        if self.fps_form.is_some() && matches!(id, "appearance" | "colors") {
            self.close_inline(cx);
            self.palette_open = true;
            cx.notify();
            return;
        }
        self.palette_open = false;
        let next = match id {
            "layout" => HudTab::Layout,
            "appearance" | "colors" => HudTab::Appearance,
            "rtss"
                if self.backend == HudBackend::Rtss
                    && matches!(self.scope, HudPanelScope::Global) =>
            {
                HudTab::Rtss
            }
            _ => HudTab::Metrics,
        };
        if next != HudTab::Appearance {
            self.open_color_slot = None;
        }
        if !self.customizing || self.active_tab != next {
            self.customizing = true;
            self.active_tab = next;
            cx.notify();
        }
    }

    fn ensure_per_game_custom(&mut self) {
        if matches!(
            self.game.mode,
            GameHudMode::InheritGlobal | GameHudMode::MangoHudUserConfig
        ) {
            self.game.mode = GameHudMode::Custom;
            self.game.restore_from_global(&self.global);
        } else {
            self.game.ensure_custom_from(&self.global);
        }
    }

    #[cfg(test)]
    pub(crate) fn set_global_mode_for_test(
        &mut self,
        mode: GlobalHudMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_global_mode(mode, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn edit_mangohud_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MangoHudProfile),
    ) {
        self.edit_mangohud(window, cx, f);
    }
}

fn cached_environment(hud_backend: HudBackend, cx: &gpui_kit::App) -> Option<LinuxHudEnv> {
    match hud_backend {
        HudBackend::MangoHud => cached_linux_hud_env_effective(),
        HudBackend::Rtss => Some(windows_env_to_hud_env(
            &irori_ui::backend(cx).windows_hud_env(),
        )),
        _ => None,
    }
}

impl HudPanel {
    fn preview_edits(
        preview: &Entity<HudPreview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 3] {
        [
            cx.subscribe_in(
                preview,
                window,
                |this, _, pos: &irori_core::HudPosition, w, cx| {
                    this.preview_used = true;
                    this.edit_mangohud(w, cx, |p| p.position = *pos);
                },
            ),
            cx.subscribe_in(
                preview,
                window,
                |this, _, event: &super::preview::DirectEdit, w, cx| this.direct_edit(event, w, cx),
            ),
            cx.subscribe_in(
                preview,
                window,
                |this, _, action: &super::preview::EditLabel, w, cx| {
                    this.edit_label(action, w, cx);
                },
            ),
        ]
    }

    fn edit_label(
        &mut self,
        action: &super::preview::EditLabel,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::Focusable as _;
        if self.fps_form.is_some() {
            if !self.is_editing_profile() {
                return;
            }
            self.preview_used = true;
            self.stop_color_guide(cx);
            self.palette_open = false;
            self.layout_open = false;
            let slot = match action {
                super::preview::EditLabel::Gpu => ColorSlot::Gpu,
                super::preview::EditLabel::Cpu => ColorSlot::Cpu,
            };
            self.inline_slot = Some(slot);
            self.inline_field = None;
            self.on_color_popover_change(slot, true, w, cx);
        } else {
            self.customizing = true;
        }
        let field = match action {
            super::preview::EditLabel::Gpu => &self.gpu_label_input,
            super::preview::EditLabel::Cpu => &self.cpu_label_input,
        };
        field.focus_handle(cx).focus(w, cx);
        cx.notify();
    }
}

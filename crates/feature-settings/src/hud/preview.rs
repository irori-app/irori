//! Live Performance HUD preview card and safe `vkcube` Vulkan test launcher.
//!
//! All preview strings and parsed colors are precomputed into [`CachedPreview`]
//! whenever the profile, detected hardware, theme, or language changes so
//! `Render::render` allocates zero `String`s.

use std::path::PathBuf;
mod cache;
mod draw;

use std::process::Stdio;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Background, Context, ElementId, Hsla, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, linear_color_stop, linear_gradient, rems, rgb,
};
#[cfg(test)]
use irori_core::ThemeHudColors;
use irori_core::{
    HudBackend, HudColorPalette, HudPreset, MangoHudProfile, MetalHudSettings, Paths,
};
use irori_runtime::hud::hardware_linux::{
    LinuxHudEnv, default_gpu_short_label, default_gpu_vendor, resolve_pci_dev,
};
use irori_runtime::hud::mangohud_conf::{
    ConfRenderContext, render_mangohud_conf, render_mangohud_presets,
};
use irori_ui::backend;
use irori_ui::i18n::t;
use irori_ui::theme::theme_hud_colors;
use tokio::sync::oneshot;

use crate::i18n::LanguageStamp;
use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, group_panel, neutral_pill_tag,
};

/// Simulated backdrop scene behind the HUD preview card so background opacity
/// and text contrast can be evaluated against dark, mixed, and bright imagery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewScene {
    #[default]
    Dark,
    Mixed,
    Bright,
}

impl PreviewScene {
    fn background(self) -> Background {
        match self {
            Self::Dark => linear_gradient(
                180.0,
                linear_color_stop(rgb(0x0D111A), 0.0),
                linear_color_stop(rgb(0x182131), 1.0),
            ),
            Self::Mixed => linear_gradient(
                135.0,
                linear_color_stop(rgb(0x4F7AA8), 0.0),
                linear_color_stop(rgb(0x1E2430), 1.0),
            ),
            Self::Bright => linear_gradient(
                180.0,
                linear_color_stop(rgb(0xA6CCE8), 0.0),
                linear_color_stop(rgb(0xDCEAF5), 1.0),
            ),
        }
    }
}

use self::cache::{CachedPreview, build_cache, compute_cycle_display};
use self::draw::{align_mangohud, align_metal};

struct PreviewLabels {
    title: SharedString,
    hidden_badge: SharedString,
    test_vulkan: SharedString,
    close_vulkan: SharedString,
    test_failed: SharedString,
    metal_subtitle: SharedString,
    empty: SharedString,
    scene_dark: SharedString,
    scene_mixed: SharedString,
    scene_bright: SharedString,
    preset_minimal: SharedString,
    preset_horizontal: SharedString,
    preset_balanced: SharedString,
    preset_full: SharedString,
    preset_custom: SharedString,
    preset_custom_horizontal: SharedString,
}

impl PreviewLabels {
    fn load() -> Self {
        Self {
            title: t("settings.hud.preview.title"),
            hidden_badge: t("settings.hud.preview.hidden_badge"),
            test_vulkan: t("settings.hud.preview.test_vulkan"),
            close_vulkan: t("settings.hud.preview.close_vulkan"),
            test_failed: t("settings.hud.preview.test_failed"),
            metal_subtitle: t("settings.hud.preview.metal_subtitle"),
            empty: t("settings.hud.preview.empty"),
            scene_dark: t("settings.hud.preview.scene.dark"),
            scene_mixed: t("settings.hud.preview.scene.mixed"),
            scene_bright: t("settings.hud.preview.scene.bright"),
            preset_minimal: t("settings.hud.preset.minimal_fps"),
            preset_horizontal: t("settings.hud.preset.horizontal_compact"),
            preset_balanced: t("settings.hud.preset.balanced_gaming"),
            preset_full: t("settings.hud.preset.full_diagnostics"),
            preset_custom: t("settings.hud.preset.custom"),
            preset_custom_horizontal: t("settings.hud.preset.custom_horizontal"),
        }
    }

    fn preset_name(&self, preset: HudPreset) -> &SharedString {
        match preset {
            HudPreset::MinimalFps => &self.preset_minimal,
            HudPreset::HorizontalCompact => &self.preset_horizontal,
            HudPreset::BalancedGaming => &self.preset_balanced,
            HudPreset::FullDiagnostics => &self.preset_full,
            HudPreset::Custom => &self.preset_custom,
            HudPreset::CustomHorizontal => &self.preset_custom_horizontal,
        }
    }
}

struct RunningPreview {
    kill_tx: oneshot::Sender<()>,
    done_rx: oneshot::Receiver<()>,
}

/// Live stylized preview of the configured MangoHud or Metal Performance HUD.
pub struct HudPreview {
    backend: HudBackend,
    profile: MangoHudProfile,
    metal: MetalHudSettings,
    env: LinuxHudEnv,
    scene: PreviewScene,
    inspect_preset: Option<HudPreset>,
    inspecting_badge: Option<SharedString>,
    cache: CachedPreview,
    labels: PreviewLabels,
    language: LanguageStamp,
    theme_stamp: (Hsla, Hsla, Hsla),
    running: Option<RunningPreview>,
    starting: bool,
    active_run_id: u64,
}

impl Drop for HudPreview {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
            // Dropping or sending on `kill_tx` wakes the background Tokio task
            // so it immediately kills and reaps the `vkcube` child process.
            let _ = running.kill_tx.send(());
        }
    }
}

impl HudPreview {
    pub fn new(
        backend: HudBackend,
        profile: MangoHudProfile,
        metal: MetalHudSettings,
        env: LinuxHudEnv,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = cx.theme();
        let theme_stamp = (theme.background, theme.foreground, theme.primary);
        let theme_colors = theme_hud_colors(theme);
        let labels = PreviewLabels::load();
        let cache = build_cache(&profile, &metal, &env, &theme_colors);
        let (_, inspecting_badge) = compute_cycle_display(&profile, None, &labels);
        Self {
            backend,
            profile,
            metal,
            env,
            scene: PreviewScene::Dark,
            inspect_preset: None,
            inspecting_badge,
            cache,
            labels,
            language: LanguageStamp::new(),
            theme_stamp,
            running: None,
            starting: false,
            active_run_id: 0,
        }
    }

    /// Update the previewed HUD configuration and recompute cached lines.
    pub fn set_state(
        &mut self,
        backend: HudBackend,
        profile: MangoHudProfile,
        metal: MetalHudSettings,
        env: LinuxHudEnv,
        cx: &mut Context<Self>,
    ) {
        self.backend = backend;
        self.profile = profile;
        self.metal = metal;
        self.env = env;
        self.inspect_preset = None;
        self.rebuild_cache(cx);
        self.sync_live_vkcube_if_running(cx);
        cx.notify();
    }

    /// Change the simulated backdrop scene behind the preview card.
    pub fn set_scene(&mut self, scene: PreviewScene, cx: &mut Context<Self>) {
        if self.scene == scene {
            return;
        }
        self.scene = scene;
        cx.notify();
    }

    /// Step the preview through the configured in-game preset cycle without
    /// altering the user's saved starting preset.
    pub fn step_cycle(&mut self, delta: isize, cx: &mut Context<Self>) {
        let cycle = self.profile.preset_cycle();
        if cycle.len() <= 1 {
            return;
        }
        let current = self.inspect_preset.unwrap_or(self.profile.preset);
        let cur_ix = cycle.iter().position(|&p| p == current).unwrap_or(0);
        let next_ix = (cur_ix as isize + delta).rem_euclid(cycle.len() as isize) as usize;
        let target = cycle[next_ix];
        self.inspect_preset = (target != self.profile.preset).then_some(target);
        self.rebuild_cache(cx);
        cx.notify();
    }

    /// Whether a live `vkcube` preview process is starting or running.
    pub fn has_active_work(&self) -> bool {
        self.running.is_some() || self.starting
    }

    /// Rewrite `<data>/mangohud/preview_presets.conf` and `preview.conf` in
    /// place whenever a `vkcube` test window is already open so edits apply
    /// live via MangoHud `inotify`.
    pub fn sync_live_vkcube_if_running(&self, cx: &Context<Self>) {
        if self.running.is_none() || self.backend != HudBackend::MangoHud {
            return;
        }
        let paths = Paths::get();
        let conf_path: PathBuf = paths.mangohud_config_file("preview");
        let presets_path: PathBuf = paths.mangohud_presets_file("preview");
        let (conf_body, presets_body) = self.render_preview_files(cx);
        backend(cx).spawn(async move {
            if let Err(err) =
                irori_runtime::hud::write_config_live(&presets_path, &presets_body).await
            {
                tracing::warn!("updating live vkcube preview presets: {err:#}");
                return;
            }
            if let Err(err) = irori_runtime::hud::write_config_live(&conf_path, &conf_body).await {
                tracing::warn!("updating live vkcube preview config: {err:#}");
            }
        });
    }

    fn render_preview_files(&self, cx: &Context<Self>) -> (String, String) {
        let theme_colors = theme_hud_colors(cx.theme());
        let ctx = ConfRenderContext {
            detected_gpu_label: default_gpu_short_label(
                &self.profile.gpu_selection,
                &self.env.gpus,
            ),
            detected_cpu_label: self.env.cpu_label.clone(),
            gpu_vendor: default_gpu_vendor(&self.profile.gpu_selection, &self.env.gpus),
            cpu_vendor: self.env.cpu_vendor,
            pci_dev: resolve_pci_dev(&self.profile.gpu_selection, &self.env.gpus),
            theme_colors: Some(theme_colors),
        };
        (
            render_mangohud_conf(&self.profile, &ctx),
            render_mangohud_presets(&self.profile),
        )
    }

    fn rebuild_cache(&mut self, cx: &Context<Self>) {
        let theme = cx.theme();
        self.theme_stamp = (theme.background, theme.foreground, theme.primary);
        let theme_colors = theme_hud_colors(theme);
        let effective = match self.inspect_preset {
            Some(target) if target != self.profile.preset => {
                let mut cloned = self.profile.clone();
                cloned.apply_preset(target);
                cloned
            }
            _ => self.profile.clone(),
        };
        let (_, inspecting_badge) =
            compute_cycle_display(&self.profile, self.inspect_preset, &self.labels);
        self.inspecting_badge = inspecting_badge;
        self.cache = build_cache(&effective, &self.metal, &self.env, &theme_colors);
    }

    /// Close the open `vkcube` window. The background task still reaps the
    /// child with `child.wait()` after killing it.
    fn close_vkcube_test(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = self.running.take() {
            let _ = running.kill_tx.send(());
        }
        self.starting = false;
        cx.notify();
    }

    fn launch_vkcube_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(vkcube_path) = self.env.vkcube_bin_path.clone() else {
            return;
        };
        let prev = self.running.take();
        let (kill_tx, kill_rx) = oneshot::channel::<()>();
        let (done_tx, done_rx) = oneshot::channel::<()>();
        let (started_tx, started_rx) = oneshot::channel::<Result<(), String>>();
        let (exited_tx, exited_rx) = oneshot::channel::<()>();

        self.active_run_id = self.active_run_id.wrapping_add(1);
        let run_id = self.active_run_id;
        self.running = Some(RunningPreview { kill_tx, done_rx });
        self.starting = true;
        cx.notify();

        let paths = Paths::get();
        let conf_path: PathBuf = paths.mangohud_config_file("preview");
        let presets_path: PathBuf = paths.mangohud_presets_file("preview");
        let (conf_body, presets_body) = self.render_preview_files(cx);

        backend(cx).spawn(async move {
            if let Some(prev_run) = prev {
                let _ = prev_run.kill_tx.send(());
                let _ = prev_run.done_rx.await;
            }
            if let Err(err) =
                irori_runtime::hud::write_config_live(&presets_path, &presets_body).await
            {
                let _ = started_tx.send(Err(err.to_string()));
                let _ = done_tx.send(());
                let _ = exited_tx.send(());
                return;
            }
            if let Err(err) = irori_runtime::hud::write_config_live(&conf_path, &conf_body).await {
                let _ = started_tx.send(Err(err.to_string()));
                let _ = done_tx.send(());
                let _ = exited_tx.send(());
                return;
            }
            let mut cmd = tokio::process::Command::new(&vkcube_path);
            cmd.env("MANGOHUD", "1")
                .env("MANGOHUD_CONFIGFILE", &conf_path)
                .env("MANGOHUD_PRESETSFILE", &presets_path)
                .env_remove("MANGOHUD_CONFIG")
                .env_remove("DISABLE_MANGOHUD")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let mut child = match cmd.spawn() {
                Ok(child) => child,
                Err(err) => {
                    let _ = started_tx.send(Err(err.to_string()));
                    let _ = done_tx.send(());
                    let _ = exited_tx.send(());
                    return;
                }
            };
            let _ = started_tx.send(Ok(()));
            tokio::select! {
                _ = child.wait() => {}
                _ = kill_rx => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                }
            }
            let _ = done_tx.send(());
            let _ = exited_tx.send(());
        });

        let failed_title = self.labels.test_failed.clone();
        cx.spawn_in(window, async move |this, cx| {
            let start_result = started_rx.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.active_run_id != run_id {
                    return;
                }
                this.starting = false;
                if let Ok(Err(err)) = start_result {
                    this.running = None;
                    window.push_notification(
                        Notification::error(SharedString::from(err)).title(failed_title),
                        cx,
                    );
                }
                cx.notify();
            });
            let _ = exited_rx.await;
            let _ = this.update(cx, |this, cx| {
                if this.active_run_id == run_id {
                    this.running = None;
                    this.starting = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for HudPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            self.labels = PreviewLabels::load();
            let (_, inspecting_badge) =
                compute_cycle_display(&self.profile, self.inspect_preset, &self.labels);
            self.inspecting_badge = inspecting_badge;
        }
        let theme = cx.theme();
        let current_stamp = (theme.background, theme.foreground, theme.primary);
        if self.backend == HudBackend::MangoHud
            && self.profile.palette == HudColorPalette::SyncIroriTheme
            && current_stamp != self.theme_stamp
        {
            self.rebuild_cache(cx);
        }

        let theme = cx.theme();
        let muted_fg = theme.muted_foreground;
        let stage_border = gpui_kit::hsla(0., 0., 1., 0.08);
        let is_mangohud = self.backend == HudBackend::MangoHud;
        let can_test_vkcube = is_mangohud && self.env.vkcube_bin_path.is_some();
        let is_running = self.running.is_some();

        let scene_group = capsule_choice(
            [
                (
                    "hud-scene-dark",
                    PreviewScene::Dark,
                    self.labels.scene_dark.clone(),
                ),
                (
                    "hud-scene-mixed",
                    PreviewScene::Mixed,
                    self.labels.scene_mixed.clone(),
                ),
                (
                    "hud-scene-bright",
                    PreviewScene::Bright,
                    self.labels.scene_bright.clone(),
                ),
            ]
            .into_iter()
            .map(|(id, scene, label)| SegmentedOption {
                id: ElementId::Name(id.into()),
                debug_id: id.into(),
                label,
                tooltip: None,
                selected: self.scene == scene,
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.set_scene(scene, cx);
                })),
            }),
            false,
            cx,
        );

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .justify_between()
            .items_center()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .flex_shrink_0()
                            .child(self.labels.title.clone()),
                    )
                    .when(is_mangohud && self.cache.no_display, |row| {
                        row.child(neutral_pill_tag(self.labels.hidden_badge.clone(), cx))
                    })
                    .when_some(
                        is_mangohud.then(|| self.inspecting_badge.clone()).flatten(),
                        |row, badge| row.child(neutral_pill_tag(badge, cx)),
                    )
                    .when(self.backend == HudBackend::MetalHud, |row| {
                        row.child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .text_color(muted_fg)
                                .truncate()
                                .child(self.labels.metal_subtitle.clone()),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(scene_group)
                    .when(can_test_vkcube, |row| {
                        row.child(
                            Button::new("hud-test-vkcube")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(if is_running {
                                    IconName::X
                                } else {
                                    IconName::Play
                                })
                                .loading(self.starting)
                                .disabled(self.starting)
                                .label(if is_running {
                                    self.labels.close_vulkan.clone()
                                } else {
                                    self.labels.test_vulkan.clone()
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.running.is_some() {
                                        this.close_vkcube_test(cx);
                                    } else {
                                        this.launch_vkcube_test(window, cx);
                                    }
                                })),
                        )
                    }),
            );

        // The stage hugs the HUD card; the minimum keeps corner and center
        // positions readable when only a line or two is enabled.
        let mut stage = v_flex()
            .w_full()
            .min_h(rems(7.))
            .rounded(theme.radius)
            .bg(self.scene.background())
            .border_1()
            .border_color(stage_border)
            .overflow_hidden();

        stage = match self.backend {
            HudBackend::MangoHud if self.cache.is_empty => {
                stage.p_3().justify_center().items_center().child(
                    div()
                        .text_sm()
                        .text_color(gpui_kit::hsla(0., 0., 1., 0.6))
                        .child(self.labels.empty.clone()),
                )
            }
            HudBackend::MangoHud => {
                let padded = if self.cache.hud_no_margin {
                    stage.p_0()
                } else {
                    stage.p_3()
                };
                align_mangohud(padded, self.cache.position).child(self.render_mangohud_card(cx))
            }
            HudBackend::MetalHud => align_metal(stage.p_3(), self.cache.metal_alignment)
                .child(self.render_metal_card(cx)),
            HudBackend::Unsupported => stage,
        };

        group_panel(cx).p_4().gap_3().child(header).child(stage)
    }
}

#[cfg(test)]
mod tests;

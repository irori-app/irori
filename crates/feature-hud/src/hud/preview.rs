//! Live Performance HUD preview card and safe `vkcube` Vulkan test launcher.

mod cache;
mod draw;
use gpui_kit::prelude::FluentBuilder as _;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    Background, Context, Div, ElementId, Hsla, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div, linear_color_stop, linear_gradient, rems, rgb,
};
use irori_core::Paths;
use irori_runtime::hud::hardware_linux::LinuxHudEnv;
use irori_runtime::hud::mangohud_conf::{render_mangohud_conf, render_mangohud_presets};
#[cfg(test)]
use irori_settings_schema::ThemeHudColors;
use irori_settings_schema::{
    HudBackend, HudColorPalette, HudPreset, MangoHudProfile, MetalHudSettings,
};
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, Pill};
use irori_ui::i18n::{LanguageStamp, t};
use irori_ui::settings_widgets::{SegmentedOption, capsule_choice, group_panel};
use irori_ui::theme::{UiColors, theme_hud_colors};
use tokio::sync::oneshot;

use self::cache::{CachedPreview, build_cache, inspecting_badge};
use self::draw::{align_mangohud, align_metal};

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
        let (angle, start, end) = match self {
            Self::Dark => (180.0, 0x0D111A, 0x182131),
            Self::Mixed => (135.0, 0x4F7AA8, 0x1E2430),
            Self::Bright => (180.0, 0xA6CCE8, 0xDCEAF5),
        };
        linear_gradient(
            angle,
            linear_color_stop(rgb(start), 0.0),
            linear_color_stop(rgb(end), 1.0),
        )
    }
}

pub(in crate::hud) fn preset_name(preset: HudPreset) -> SharedString {
    t(match preset {
        HudPreset::MinimalFps => "settings.hud.preset.minimal_fps",
        HudPreset::HorizontalCompact => "settings.hud.preset.horizontal_compact",
        HudPreset::BalancedGaming => "settings.hud.preset.balanced_gaming",
        HudPreset::FullDiagnostics => "settings.hud.preset.full_diagnostics",
        HudPreset::Custom => "settings.hud.preset.custom",
        HudPreset::CustomHorizontal => "settings.hud.preset.custom_horizontal",
    })
}

async fn spawn_vkcube(
    vkcube_path: PathBuf,
    conf_path: PathBuf,
    presets_path: PathBuf,
    conf_body: String,
    presets_body: String,
) -> Result<tokio::process::Child, String> {
    irori_services_media_tuning::spawn_vkcube_preview(
        &vkcube_path,
        &conf_path,
        &presets_path,
        &conf_body,
        &presets_body,
    )
    .await
}

struct RunningPreview {
    kill_tx: oneshot::Sender<()>,
    done_rx: oneshot::Receiver<()>,
}

#[derive(Clone)]
struct MoveHud(gpui_kit::EntityId);
#[derive(Clone)]
struct ResizeHud(
    gpui_kit::EntityId,
    std::cell::OnceCell<gpui_kit::Point<gpui_kit::Pixels>>,
    f32,
);
#[derive(Clone)]
struct MoveReading(gpui_kit::EntityId, u8, usize);
pub(super) enum DirectEdit {
    Move(u8, u8),
    Color(u8),
    Value(Option<&'static str>),
    Scale(f32),
}
impl gpui_kit::EventEmitter<DirectEdit> for HudPreview {}
#[derive(Clone, Copy)]
pub(super) enum EditLabel {
    Gpu,
    Cpu,
}
impl gpui_kit::EventEmitter<EditLabel> for HudPreview {}
impl gpui_kit::EventEmitter<irori_settings_schema::HudPosition> for HudPreview {}

fn snap_position(x: f32, y: f32) -> irori_settings_schema::HudPosition {
    use irori_settings_schema::HudPosition::*;
    match (x, y) {
        (_, y) if y < 0.33 => {
            if x < 0.33 {
                TopLeft
            } else if x > 0.67 {
                TopRight
            } else {
                TopCenter
            }
        }
        (_, y) if y > 0.67 => {
            if x < 0.33 {
                BottomLeft
            } else if x > 0.67 {
                BottomRight
            } else {
                BottomCenter
            }
        }
        (x, _) if x < 0.5 => MiddleLeft,
        _ => MiddleRight,
    }
}

#[test]
fn preview_snaps_to_all_supported_positions() {
    let points = [0.1, 0.5, 0.9];
    for pos in irori_settings_schema::HudPosition::ALL {
        assert!(
            points
                .iter()
                .any(|x| points.iter().any(|y| snap_position(*x, *y) == pos))
        );
    }
}

/// Live stylized preview of the configured MangoHud or Metal Performance HUD.
pub struct HudPreview {
    backend: HudBackend,
    pub(super) profile: MangoHudProfile,
    metal: MetalHudSettings,
    env: LinuxHudEnv,
    pub(super) art: Option<String>,
    pub(super) studio: bool,
    pub(super) interactive: bool,
    pub(super) use_next: bool,
    #[cfg(target_os = "linux")]
    next_updates: Option<std::sync::mpsc::Sender<irori_runtime::next_hud::CubeCommand>>,
    scene: PreviewScene,
    inspect_preset: Option<HudPreset>,
    pub(super) inspect_palette: Option<HudColorPalette>,
    pub(super) guide_colors: bool,
    order_flash: Option<gpui_kit::Task<()>>,
    inspecting_badge: Option<SharedString>,
    cache: CachedPreview,
    language: LanguageStamp,
    theme_stamp: (Hsla, Hsla, Hsla),
    running: Option<RunningPreview>,
    starting: bool,
    stage_width: f32,
    pub(super) monitor_size: (u32, u32),
    active_run_id: u64,
}

impl Drop for HudPreview {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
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
        let th = cx.theme();
        let cache = build_cache(backend, &profile, &metal, &env, &theme_hud_colors(th));
        Self {
            inspecting_badge: inspecting_badge(&profile, None),
            theme_stamp: (th.background, th.foreground, th.primary),
            backend,
            profile,
            metal,
            env,
            art: None,
            studio: false,
            interactive: false,
            use_next: false,
            #[cfg(target_os = "linux")]
            next_updates: None,
            scene: PreviewScene::Dark,
            inspect_preset: None,
            inspect_palette: None,
            guide_colors: false,
            order_flash: None,
            cache,
            language: LanguageStamp::new(),
            running: None,
            starting: false,
            stage_width: 0.,
            monitor_size: (1920, 1080),
            active_run_id: 0,
        }
    }

    pub fn set_state(
        &mut self,
        backend: HudBackend,
        profile: MangoHudProfile,
        metal: MetalHudSettings,
        env: LinuxHudEnv,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "linux")]
        {
            self.monitor_size = irori_runtime::next_hud::display_size();
        }
        self.backend = backend;
        self.profile = profile;
        self.metal = metal;
        self.env = env;
        self.inspect_preset = None;
        self.inspect_palette = None;
        self.guide_colors = false;
        self.rebuild_cache(cx);
        self.sync_live_vkcube_if_running(cx);
        cx.notify();
    }

    pub fn set_scene(&mut self, scene: PreviewScene, cx: &mut Context<Self>) {
        if self.scene != scene {
            self.scene = scene;
            cx.notify();
        }
    }

    pub(super) fn flash_order(&mut self, cx: &mut Context<Self>) {
        self.order_flash = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            if let Some(v) = this.upgrade() {
                v.update(cx, |p, cx| {
                    p.order_flash = None;
                    cx.notify()
                });
            }
        }));
        cx.notify();
    }
    pub(super) fn try_palette(&mut self, palette: Option<HudColorPalette>, cx: &mut Context<Self>) {
        if self.inspect_palette != palette {
            self.inspect_palette = palette;
            self.rebuild_cache(cx);
            cx.notify();
        }
    }
    pub(super) fn inspect(&mut self, preset: Option<HudPreset>, cx: &mut Context<Self>) {
        if self.inspect_preset != preset {
            self.inspect_preset = preset;
            self.rebuild_cache(cx);
            cx.notify();
        }
    }

    pub fn step_cycle(&mut self, delta: isize, cx: &mut Context<Self>) {
        let cycle = self.profile.preset_cycle();
        if cycle.len() <= 1 {
            return;
        }
        let cur = self.inspect_preset.unwrap_or(self.profile.preset);
        let cur_ix = cycle.iter().position(|&p| p == cur).unwrap_or(0);
        let next_ix = (cur_ix as isize + delta).rem_euclid(cycle.len() as isize) as usize;
        let target = cycle[next_ix];
        self.inspect_preset = (target != self.profile.preset).then_some(target);
        self.rebuild_cache(cx);
        cx.notify();
    }

    pub fn has_active_work(&self) -> bool {
        self.cube_running() || self.starting
    }

    pub(super) fn bar_overflow(&self) -> bool {
        self.use_next && self.cache.bar_overflow
    }

    fn cube_running(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.next_updates.is_some() {
            return true;
        }
        self.running.is_some()
    }

    pub fn sync_live_vkcube_if_running(&self, cx: &Context<Self>) {
        #[cfg(target_os = "linux")]
        if self.use_next
            && let Some(sender) = &self.next_updates
        {
            let config = irori_runtime::next_hud::config_with_theme(
                &self.profile,
                self.profile.fps_limit,
                Some(&theme_hud_colors(cx.theme())),
            );
            if sender
                .send(irori_runtime::next_hud::CubeCommand::Profile(
                    config,
                    self.profile.toggle_hud.clone(),
                ))
                .is_err()
            {
                return;
            }
        }
        if self.running.is_none() || self.backend != HudBackend::MangoHud {
            return;
        }
        let (config_body, presets_body) = self.render_preview_files(cx);
        backend(cx).schedule_live_mangohud_sync(irori_services::mangohud::LiveMangoHudSync {
            conf_name: "preview".into(),
            config_body,
            presets_body,
            fps_limit_update: None,
            no_display_update: None,
        });
    }

    fn render_preview_files(&self, cx: &Context<Self>) -> (String, String) {
        let ctx = super::panel::mangohud_conf_ctx(&self.profile, &self.env, cx);
        (
            render_mangohud_conf(&self.profile, &ctx),
            render_mangohud_presets(&self.profile),
        )
    }

    fn rebuild_cache(&mut self, cx: &Context<Self>) {
        let th = cx.theme();
        self.theme_stamp = (th.background, th.foreground, th.primary);
        let theme_colors = theme_hud_colors(th);
        let mut effective = match self.inspect_preset {
            Some(target) if target != self.profile.preset => {
                let mut cloned = self.profile.clone();
                cloned.apply_preset(target);
                cloned
            }
            _ => self.profile.clone(),
        };
        if let Some(palette) = self.inspect_palette {
            effective.palette = palette;
        }
        self.inspecting_badge = inspecting_badge(&self.profile, self.inspect_preset);
        self.cache = build_cache(
            self.backend,
            &effective,
            &self.metal,
            &self.env,
            &theme_colors,
        );
        #[cfg(target_os = "linux")]
        if self.use_next {
            self.cache.apply_next(&effective, &self.env, &theme_colors);
        }
    }

    fn close_vkcube_test(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if self.next_updates.take().is_some() {
            self.starting = true; // Wait for the private session to release its lock.
            cx.notify();
            return;
        }
        if let Some(running) = self.running.take() {
            let _ = running.kill_tx.send(());
        }
        self.starting = false;
        cx.notify();
    }

    fn launch_vkcube_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if self.use_next {
            let config = irori_runtime::next_hud::config_with_theme(
                &self.profile,
                self.profile.fps_limit,
                Some(&theme_hud_colors(cx.theme())),
            );
            let (tx, rx) = std::sync::mpsc::channel();
            self.next_updates = Some(tx);
            self.sync_live_vkcube_if_running(cx);
            cx.notify();
            let task = irori_ui::run(cx, irori_runtime::next_hud::live_test(config, rx));
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                this.update_in(cx, |this, win, cx| {
                    this.next_updates = None;
                    this.starting = false;
                    if let Err(err) = result {
                        win.push_notification(
                            Notification::error(format!("{err:#}")).title("MangoHud Next"),
                            cx,
                        );
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
            return;
        }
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
        let (conf_path, presets_path) = (
            paths.mangohud_config_file("preview"),
            paths.mangohud_presets_file("preview"),
        );
        let (conf_body, presets_body) = self.render_preview_files(cx);

        backend(cx).spawn(async move {
            if let Some(prev_run) = prev {
                let _ = prev_run.kill_tx.send(());
                let _ = prev_run.done_rx.await;
            }
            match spawn_vkcube(
                vkcube_path,
                conf_path,
                presets_path,
                conf_body,
                presets_body,
            )
            .await
            {
                Ok(mut child) => {
                    let _ = started_tx.send(Ok(()));
                    tokio::select! {
                        _ = child.wait() => {}
                        _ = kill_rx => {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                        }
                    }
                }
                Err(err) => {
                    let _ = started_tx.send(Err(err));
                }
            }
            let _ = done_tx.send(());
            let _ = exited_tx.send(());
        });

        let failed_title = t("settings.hud.preview.test_failed");
        cx.spawn_in(window, async move |this, cx| {
            let start_result = started_rx.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if this.active_run_id != run_id {
                    return;
                }
                this.starting = false;
                if let Ok(Err(err)) = start_result {
                    this.running = None;
                    w.push_notification(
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

    fn cube_button(&self, cx: &mut Context<Self>) -> Option<CapsuleBtn> {
        let is_mangohud = self.backend == HudBackend::MangoHud;
        let is_running = self.cube_running();
        (is_mangohud && self.env.vkcube_bin_path.is_some()).then(|| {
            let (icon, key) = if is_running {
                (IconName::X, "settings.hud.preview.close_vulkan")
            } else {
                (IconName::Play, "settings.hud.preview.test_vulkan")
            };
            CapsuleBtn {
                icon: Some(icon),
                loading: self.starting,
                disabled: self.starting,
                on_click: Some(Box::new(cx.listener(|this, _, w, cx| {
                    if this.cube_running() {
                        this.close_vkcube_test(cx);
                    } else {
                        this.launch_vkcube_test(w, cx);
                    }
                }))),
                ..CapsuleBtn::outline("hud-test-vkcube", t(key))
            }
        })
    }
    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let is_rich = self.backend.uses_rich_profile();
        let scenes = [
            (
                "hud-scene-dark",
                PreviewScene::Dark,
                "settings.hud.preview.scene.dark",
            ),
            (
                "hud-scene-mixed",
                PreviewScene::Mixed,
                "settings.hud.preview.scene.mixed",
            ),
            (
                "hud-scene-bright",
                PreviewScene::Bright,
                "settings.hud.preview.scene.bright",
            ),
        ];
        let scene_group = capsule_choice(
            scenes.map(|(id, scene, key)| SegmentedOption {
                id: ElementId::Name(id.into()),
                debug_id: id.into(),
                label: t(key),
                tooltip: None,
                selected: self.scene == scene,
                on_click: Box::new(cx.listener(move |this, _, _, cx| this.set_scene(scene, cx))),
            }),
            false,
            cx,
        );

        let title = div()
            .text_sm()
            .font_medium()
            .flex_shrink_0()
            .child(t("settings.hud.preview.title"));
        let hidden_pill = (is_rich && self.cache.no_display)
            .then(|| Pill::neutral(t("settings.hud.preview.hidden_badge")));
        let inspect_pill = is_rich
            .then(|| self.inspecting_badge.clone())
            .flatten()
            .map(Pill::neutral);
        let metal_sub = (self.backend == HudBackend::MetalHud).then(|| {
            div()
                .min_w_0()
                .text_xs()
                .text_color(c.muted)
                .truncate()
                .child(t("settings.hud.preview.metal_subtitle"))
        });
        let left = h_flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .min_w_0()
            .child(title)
            .children(hidden_pill)
            .children(inspect_pill)
            .children(metal_sub);

        let vkcube_btn = self.cube_button(cx);
        let right = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .child(scene_group)
            .children(vkcube_btn);

        h_flex()
            .w_full()
            .flex_wrap()
            .justify_between()
            .items_center()
            .gap_2()
            .child(left)
            .child(right)
    }
}

impl Render for HudPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            self.inspecting_badge = inspecting_badge(&self.profile, self.inspect_preset);
        }
        let c = UiColors::of(cx);
        if self.backend.uses_rich_profile()
            && self.profile.palette == HudColorPalette::SyncIroriTheme
            && (c.bg, c.fg, c.primary) != self.theme_stamp
        {
            self.rebuild_cache(cx);
        }

        use gpui_kit::{
            AppContext as _, DragMoveEvent, Empty, InteractiveElement as _, ObjectFit,
            StatefulInteractiveElement as _, StyledImage as _,
        };
        let art = self
            .art
            .as_deref()
            .and_then(|url| irori_ui::components::art_img_cover(url, 1120, 630, false, cx));
        let stage_radius = rems(1.1);
        let mut stage = v_flex()
            .relative()
            .w_full()
            .min_h(rems(14.))
            .rounded(stage_radius)
            .bg(self.scene.background())
            .border_1()
            .border_color(gpui_kit::hsla(0., 0., 1., 0.08))
            .overflow_hidden();

        if let Some(img) = art {
            let opacity = match self.scene {
                PreviewScene::Dark => 0.47,
                PreviewScene::Mixed => 0.94,
                PreviewScene::Bright => 0.58,
            };
            stage = stage.child(
                div().absolute().inset_0().opacity(opacity).child(
                    img.size_full()
                        .rounded(stage_radius)
                        .object_fit(ObjectFit::Cover),
                ),
            );
        }
        let stage = match self.backend {
            HudBackend::MangoHud | HudBackend::Rtss if self.cache.is_empty => {
                stage.p_3().justify_center().items_center().child(
                    div()
                        .text_sm()
                        .text_color(gpui_kit::hsla(0., 0., 1., 0.6))
                        .child(t("settings.hud.preview.empty")),
                )
            }
            HudBackend::MangoHud | HudBackend::Rtss => {
                let padded = if self.cache.hud_no_margin {
                    stage.p_0()
                } else {
                    stage.p_3()
                };
                let card = self.render_mangohud_card(cx);
                if self.backend == HudBackend::MangoHud {
                    let id = cx.entity_id();
                    align_mangohud(padded, self.cache.position)
                        .on_drag_move(cx.listener(|_, event: &DragMoveEvent<ResizeHud>, _, cx| {
                            let ResizeHud(owner, origin, scale) = event.drag(cx);
                            if *owner == cx.entity_id() {
                                let delta = event.event.position
                                    - *origin.get_or_init(|| event.event.position);
                                cx.emit(DirectEdit::Scale(
                                    (*scale + (delta.x + delta.y) / gpui_kit::px(360.))
                                        .clamp(0.68, 1.55),
                                ));
                            }
                        }))
                        .on_drag_move(cx.listener(|this, event: &DragMoveEvent<MoveHud>, _, cx| {
                            let bounds = event.bounds;
                            let pos = event.event.position;
                            if this.use_next
                                || event.drag(cx).0 != cx.entity_id()
                                || !bounds.contains(&pos)
                            {
                                return;
                            }
                            let next = snap_position(
                                (pos.x - bounds.origin.x) / bounds.size.width,
                                (pos.y - bounds.origin.y) / bounds.size.height,
                            );
                            if next != this.cache.position {
                                cx.emit(next);
                            }
                        }))
                        .child(
                            div()
                                .id("hud-preview-drag")
                                .max_w(gpui_kit::relative(1.0))
                                .when(self.interactive, |v| {
                                    v.on_click(cx.listener(|this, _, _, cx| {
                                        if !this.use_next {
                                            cx.emit(DirectEdit::Color(7))
                                        }
                                    }))
                                })
                                .relative()
                                .cursor_grab()
                                .child(card)
                                .when(self.interactive, |d| {
                                    let scale = self.cache.font_scale;
                                    d.child(
                                        div()
                                            .absolute()
                                            .bottom_0()
                                            .right_0()
                                            .size_3()
                                            .id("resize-hud")
                                            .cursor_pointer()
                                            .border_b_2()
                                            .border_r_2()
                                            .border_color(c.primary)
                                            .on_drag(
                                                ResizeHud(id, Default::default(), scale),
                                                |_, _, _, cx| {
                                                    cx.stop_propagation();
                                                    cx.new(|_| Empty)
                                                },
                                            ),
                                    )
                                })
                                .on_drag(MoveHud(id), |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.new(|_| Empty)
                                }),
                        )
                } else {
                    align_mangohud(padded, self.cache.position).child(card)
                }
            }
            HudBackend::MetalHud => align_metal(stage.p_3(), self.cache.metal_alignment)
                .child(self.render_metal_card(cx)),
            HudBackend::Unsupported => stage,
        };

        if self.studio {
            return self.studio_stage(stage, cx);
        }
        group_panel(cx)
            .p_4()
            .gap_3()
            .child(self.render_header(cx))
            .child(stage)
    }
}

#[cfg(test)]
mod tests;

mod stage;

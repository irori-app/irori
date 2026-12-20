//! Live Performance HUD preview card and safe `vkcube` Vulkan test launcher.

mod cache;
mod draw;

use std::path::PathBuf;
use std::process::Stdio;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    Background, Context, Div, ElementId, Hsla, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div, linear_color_stop, linear_gradient, rems, rgb,
};
#[cfg(test)]
use irori_core::ThemeHudColors;
use irori_core::{
    HudBackend, HudColorPalette, HudPreset, MangoHudProfile, MetalHudSettings, Paths,
};
use irori_runtime::hud::hardware_linux::LinuxHudEnv;
use irori_runtime::hud::mangohud_conf::{render_mangohud_conf, render_mangohud_presets};
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, Pill};
use irori_ui::i18n::t;
use irori_ui::theme::{UiColors, theme_hud_colors};
use tokio::sync::oneshot;

use crate::i18n::LanguageStamp;
use crate::widgets::{SegmentedOption, capsule_choice, group_panel};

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
    irori_runtime::hud::write_config_live(&presets_path, &presets_body)
        .await
        .map_err(|e| e.to_string())?;
    irori_runtime::hud::write_config_live(&conf_path, &conf_body)
        .await
        .map_err(|e| e.to_string())?;
    tokio::process::Command::new(&vkcube_path)
        .env("MANGOHUD", "1")
        .env("MANGOHUD_CONFIGFILE", &conf_path)
        .env("MANGOHUD_PRESETSFILE", &presets_path)
        .env_remove("MANGOHUD_CONFIG")
        .env_remove("DISABLE_MANGOHUD")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())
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
    language: LanguageStamp,
    theme_stamp: (Hsla, Hsla, Hsla),
    running: Option<RunningPreview>,
    starting: bool,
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
            scene: PreviewScene::Dark,
            inspect_preset: None,
            cache,
            language: LanguageStamp::new(),
            running: None,
            starting: false,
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
        self.backend = backend;
        self.profile = profile;
        self.metal = metal;
        self.env = env;
        self.inspect_preset = None;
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
        self.running.is_some() || self.starting
    }

    pub fn sync_live_vkcube_if_running(&self, cx: &Context<Self>) {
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
        let effective = match self.inspect_preset {
            Some(target) if target != self.profile.preset => {
                let mut cloned = self.profile.clone();
                cloned.apply_preset(target);
                cloned
            }
            _ => self.profile.clone(),
        };
        self.inspecting_badge = inspecting_badge(&self.profile, self.inspect_preset);
        self.cache = build_cache(
            self.backend,
            &effective,
            &self.metal,
            &self.env,
            &theme_colors,
        );
    }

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

    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let is_rich = self.backend.uses_rich_profile();
        let is_mangohud = self.backend == HudBackend::MangoHud;
        let is_running = self.running.is_some();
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

        let vkcube_btn = (is_mangohud && self.env.vkcube_bin_path.is_some()).then(|| {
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
                    if this.running.is_some() {
                        this.close_vkcube_test(cx);
                    } else {
                        this.launch_vkcube_test(w, cx);
                    }
                }))),
                ..CapsuleBtn::outline("hud-test-vkcube", t(key))
            }
        });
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

        let stage = v_flex()
            .w_full()
            .min_h(rems(7.))
            .rounded(cx.theme().radius)
            .bg(self.scene.background())
            .border_1()
            .border_color(gpui_kit::hsla(0., 0., 1., 0.08))
            .overflow_hidden();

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
                align_mangohud(padded, self.cache.position).child(self.render_mangohud_card(cx))
            }
            HudBackend::MetalHud => align_metal(stage.p_3(), self.cache.metal_alignment)
                .child(self.render_metal_card(cx)),
            HudBackend::Unsupported => stage,
        };

        group_panel(cx)
            .p_4()
            .gap_3()
            .child(self.render_header(cx))
            .child(stage)
    }
}

#[cfg(test)]
mod tests;

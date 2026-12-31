//! In-game preview controls. Session visibility is independent of the saved game profile.
//! Only generation changes go through the existing confirmed restart path.
use super::OverlayDrawerView;
use super::rows::{DrawerRowSpec, RowAccessory};
use super::state::{DrawerItem, DrawerPane, DrawerRow, SectionHeader};
use super::studio::{Control, Engine, Page};
use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, App, Context, IntoElement, ParentElement as _, Styled as _, Window};
use irori_settings_schema::{HudBackend, LSFG_MODEL_4_0};
use irori_ui::i18n::t;
use irori_ui_bigpicture::row_helpers::bp_muted_xs;
use irori_ui_bigpicture::{
    Colors,
    performance::{self, LSFG_MODELS, QuickChoice, SAMPLE_RATES},
};
use irori_ui_dialogs::perf::{
    PerfSnapshot,
    perf_domain::{
        FrameGenMethod, HudMetricId, MAKO_TARGET_FPS, PerfBoolId, active_frame_gen_method,
        find_bool_spec, find_hud_metric_spec, step_bg_alpha, step_flow_scale, step_slice,
        step_str_slice,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickSetting {
    Preview,
    Simulate,
    Opacity,
    Graph,
    TextColor,
    Sample,
    Model,
    Flow,
    Performance,
    Adaptive,
    Target,
}
use QuickSetting::*;

impl DrawerRowSpec {
    pub(super) fn choices(
        id: &'static str,
        icon: IconName,
        label: gpui_kit::SharedString,
        choice: QuickChoice,
    ) -> Self {
        Self {
            accessory: RowAccessory::Choices(choice),
            ..Self::plain(id, icon, label)
        }
    }

    fn percentage(id: &'static str, label: gpui_kit::SharedString, percent: u32) -> Self {
        Self {
            accessory: RowAccessory::Level {
                percent,
                muted: false,
            },
            ..Self::plain(id, IconName::SlidersHorizontal, label)
        }
    }
}

impl OverlayDrawerView {
    pub(super) fn hud_items(&self, cx: &App) -> Vec<DrawerItem> {
        let mut items = vec![
            DrawerItem::plain(DrawerRow::PerfHudToggle),
            DrawerItem::plain(DrawerRow::PerfHudPreset),
            DrawerItem::plain(DrawerRow::PerfHudPosition),
        ];
        if self.perf_snapshot(cx).hud_enabled && HudBackend::current().uses_rich_profile() {
            items.extend([Control::Open(Page::Metrics).item(), Control::Size.item()]);
            if cfg!(target_os = "linux") {
                items.push(DrawerItem::plain(DrawerRow::Quick(Opacity)));
            }
            items.push(DrawerItem::plain(DrawerRow::Quick(TextColor)));
            items.push(DrawerItem::plain(DrawerRow::Quick(Graph)));
            items.push(Control::Open(Page::Appearance).item());
        } else {
            items.push(DrawerItem::plain(DrawerRow::PerfHudOrientation));
        }
        items.extend([
            DrawerItem::plain(DrawerRow::PerfFpsLimit),
            DrawerItem::plain(DrawerRow::Quick(Preview)),
        ]);
        items
    }

    pub(super) fn generator_items(&self) -> Vec<DrawerItem> {
        let gs = &self.game_settings;
        let mut items = vec![DrawerItem::plain(DrawerRow::FgMethod)];
        let method = active_frame_gen_method(&gs.lsfg, &gs.afmf, gs.smooth_motion);
        if matches!(method, FrameGenMethod::Mako | FrameGenMethod::LsfgVk) {
            items.push(Control::Generation(Engine::Quality).item());
            if method == FrameGenMethod::Mako {
                items.push(DrawerItem::plain(DrawerRow::Quick(Adaptive)));
            }
            if method == FrameGenMethod::Mako && gs.lsfg.adaptive_mode {
                if !gs.lsfg.adaptive_target_refresh_rate {
                    items.push(DrawerItem::plain(DrawerRow::Quick(Target)));
                }
            } else {
                items.push(DrawerItem::plain(DrawerRow::FgLsfgMultiplier));
            }
            if method == FrameGenMethod::LsfgVk {
                items.push(DrawerItem::plain(DrawerRow::Quick(Model)));
            }
            items.push(DrawerItem::plain(DrawerRow::Quick(Flow)));
            if method == FrameGenMethod::LsfgVk && gs.lsfg.normalized_lsfg_model() != LSFG_MODEL_4_0
            {
                items.push(DrawerItem::plain(DrawerRow::Quick(Performance)));
            }
        }
        if matches!(
            method,
            FrameGenMethod::Mako | FrameGenMethod::LsfgVk | FrameGenMethod::Afmf
        ) {
            items.push(Control::Open(Page::Advanced).item());
        }
        if method != FrameGenMethod::Off {
            items.push(DrawerItem::headed(
                SectionHeader::Simulation,
                DrawerRow::Quick(Sample),
            ));
        } else {
            items.push(DrawerItem::headed(
                SectionHeader::Simulation,
                DrawerRow::Quick(Simulate),
            ));
            if self.simulate_off {
                items.push(DrawerItem::plain(DrawerRow::Quick(Sample)));
            }
        }
        items
    }

    pub(super) fn quick_spec(&self, setting: QuickSetting, cx: &App) -> DrawerRowSpec {
        use IconName as I;
        let f = &self.game_settings.lsfg;
        match setting {
            Simulate => DrawerRowSpec::toggle(
                "ov-fg-simulate",
                I::Monitor,
                t("bigpicture.perf.simulate"),
                self.simulate_off,
            ),
            Preview => DrawerRowSpec::toggle(
                "ov-hud-preview",
                I::Monitor,
                t("bigpicture.perf.preview"),
                self.show_hud_preview(),
            ),
            Graph => DrawerRowSpec::toggle(
                "ov-hud-graph",
                I::ChartColumn,
                t("bigpicture.perf.metric.frametime_graph"),
                self.perf_snapshot(cx).hud_profile.frame_timing,
            ),
            Opacity => DrawerRowSpec::percentage(
                "ov-hud-alpha",
                t("bigpicture.perf.opacity"),
                (self.perf_snapshot(cx).hud_profile.background_alpha * 100.).round() as u32,
            ),
            TextColor => DrawerRowSpec::choices(
                "ov-hud-ink",
                I::Palette,
                t("bigpicture.perf.text_color"),
                QuickChoice::Ink(performance::text_color(
                    &self.perf_snapshot(cx).hud_profile,
                    cx,
                )),
            ),
            Sample => DrawerRowSpec::choices(
                "ov-sample-fps",
                I::Gauge,
                t("bigpicture.perf.sample_fps"),
                QuickChoice::Base(self.sample_fps),
            ),
            Model => DrawerRowSpec::choices(
                "ov-lsfg-model",
                I::Layers,
                t("bigpicture.perf.lsfg_model"),
                QuickChoice::Model(f.normalized_lsfg_model()),
            ),
            Flow => DrawerRowSpec::percentage(
                "ov-lsfg-flow",
                t("bigpicture.perf.flow_scale"),
                u32::from(step_flow_scale(f.flow_scale, 0)),
            ),
            Adaptive => DrawerRowSpec::toggle(
                "ov-mako-adaptive",
                I::ChartColumn,
                t("bigpicture.perf.adaptive"),
                f.adaptive_mode,
            ),
            Performance => DrawerRowSpec::toggle(
                "ov-lsfg-performance",
                I::Gauge,
                t("bigpicture.perf.perf_mode"),
                f.performance_mode,
            ),
            Target => DrawerRowSpec::stepper(
                "ov-mako-target",
                I::Gauge,
                t("bigpicture.perf.target_fps"),
                format!("{} FPS", f.target_fps).into(),
            ),
        }
    }

    pub(super) fn edit_quick(
        &mut self,
        setting: QuickSetting,
        step: isize,
        snap: &PerfSnapshot,
        cx: &mut Context<Self>,
    ) {
        match setting {
            Simulate => {
                self.simulate_off = !self.simulate_off;
                cx.notify();
            }
            Preview => {
                self.hud_preview = Some(!self.show_hud_preview());
                cx.notify();
            }
            Sample => {
                self.sample_fps = step_slice(&SAMPLE_RATES, self.sample_fps, step);
                cx.notify();
            }
            Opacity if snap.hud_enabled => self.mutate_drawer_hud(
                None,
                false,
                move |p| p.background_alpha = step_bg_alpha(p.background_alpha, step),
                cx,
            ),
            TextColor if snap.hud_enabled => {
                let edit = performance::edit_text_color(&snap.hud_profile, step, cx);
                self.mutate_drawer_hud(None, false, edit, cx);
            }
            Graph if snap.hud_enabled => {
                if let Some(spec) = find_hud_metric_spec(HudMetricId::FrametimeGraph) {
                    self.mutate_drawer_hud(None, false, spec.toggle, cx);
                }
            }
            Opacity | TextColor | Graph => {}
            Flow => {
                let current = snap.lsfg.flow_scale;
                let next = step_flow_scale(current, step);
                if next != step_flow_scale(current, 0) {
                    self.mutate_drawer_game_perf(false, move |g| g.lsfg.flow_scale = next, cx);
                }
            }
            Model => self.mutate_drawer_game_perf(
                false,
                move |g| {
                    g.lsfg.lsfg_model =
                        step_str_slice(&LSFG_MODELS, g.lsfg.normalized_lsfg_model(), step).into()
                },
                cx,
            ),
            Adaptive | Performance => {
                let id = if setting == Adaptive {
                    PerfBoolId::MakoAdaptive
                } else {
                    PerfBoolId::LsfgPerfMode
                };
                if let Some(spec) = find_bool_spec(id) {
                    self.mutate_drawer_game_perf(false, spec.toggle, cx);
                }
            }
            Target => self.mutate_drawer_game_perf(
                false,
                move |g| g.lsfg.target_fps = step_slice(&MAKO_TARGET_FPS, g.lsfg.target_fps, step),
                cx,
            ),
        }
    }

    pub(super) fn quick_preview(
        &self,
        pane: DrawerPane,
        compact: bool,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match pane {
            DrawerPane::HudFps if self.show_hud_preview() => {
                let snap = self.perf_snapshot(cx);
                let height = if compact { 7.0 } else { 10.0 };
                Some(
                    v_flex()
                        .flex_shrink_0()
                        .gap_1()
                        .child(bp_muted_xs(t("bigpicture.perf.preview"), c))
                        .child(performance::render_hud_preview_stage(
                            &snap,
                            c,
                            Some(&self.game_id),
                            height,
                            cx,
                        ))
                        .into_any_element(),
                )
            }
            DrawerPane::FrameGen
                if self.simulate_off
                    || self.game_settings.lsfg.enabled
                    || self.game_settings.afmf.enabled
                    || self.game_settings.smooth_motion =>
            {
                Some(performance::cadence_preview(
                    &self.perf_snapshot(cx),
                    self.sample_fps,
                    performance::display_hz(window, cx),
                    c,
                ))
            }
            _ => None,
        }
    }
}

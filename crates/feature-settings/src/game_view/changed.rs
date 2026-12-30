//! Rendering for `GameSection::Changed`: shows regular form overrides plus
//! readable summary rows with 1-click Open and Reset actions for overrides
//! managed by dedicated panels (`iroriGameHud`, `iroriLsfg`, `iroriSmoothMotion`,
//! `iroriVkBasalt`, `iroriOptiscaler`, `iroriEngine*`, etc.) so `Changed` is
//! never blank or cryptic when `overridden_count() > 0`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_settings_schema::{FrameGenLayer, GameHudMode, GameSettings};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::{GameSection, GameSettingsView};
use crate::widgets::{CAPSULE_RADIUS, RowState, disclosure_row, field_row, group_panel};

struct PanelOverrideInfo {
    label: SharedString,
    summary: SharedString,
    target: Option<GameSection>,
}

fn on_off(on: bool) -> SharedString {
    t(if on {
        "settings.common.on"
    } else {
        "settings.framegen.method.none"
    })
}

fn or_default(s: &str) -> SharedString {
    if s.trim().is_empty() {
        t("settings.preview.default")
    } else {
        s.to_string().into()
    }
}

fn info(
    label: SharedString,
    summary: SharedString,
    target: Option<GameSection>,
) -> PanelOverrideInfo {
    PanelOverrideInfo {
        label,
        summary,
        target,
    }
}

fn optiscaler_summary(o: &irori_settings_schema::OptiscalerDefaults) -> SharedString {
    let mut parts: Vec<String> = Vec::new();
    match o.low_latency_output.trim().to_ascii_lowercase().as_str() {
        "antilagvk" | "anti_lag_vk" | "5" => parts.push("Anti-Lag Vk".into()),
        "antilag2" | "anti_lag_2" | "3" => parts.push("Anti-Lag 2".into()),
        "latencyflex" | "lfx" | "2" => parts.push("LatencyFlex".into()),
        "xell" | "4" => parts.push("XeLL".into()),
        _ if o.force_latency_flex => parts.push("LatencyFlex".into()),
        _ => {}
    }
    if o.force_reflex == 1 {
        parts.push(format!("Reflex: {}", t("settings.gamescope.off")));
    } else if o.force_reflex == 2 {
        parts.push(format!("Reflex: {}", t("settings.common.on")));
    }
    match o.fsr4_gpu_mode {
        1 => parts.push("FSR 4 FP8".into()),
        2 | 3 => parts.push("FSR 4 INT8".into()),
        4 => parts.push("FSR 4 Lite".into()),
        _ if o.force_fsr4_i8 => parts.push("FSR 4 INT8".into()),
        _ => {}
    }
    if o.force_mlfg_rdna3 {
        parts.push("MLFG RDNA 3".into());
    }
    if parts.is_empty() {
        t("settings.game.changed.custom_panel")
    } else {
        parts.join(", ").into()
    }
}

fn describe_override(
    key: &str,
    settings: &GameSettings,
    defaults: Option<&GameSettings>,
) -> PanelOverrideInfo {
    let mut out = match key {
        "iroriLsfg" => {
            let lsfg = &settings.lsfg;
            let summary: SharedString = match lsfg.active_layer() {
                Some(FrameGenLayer::Mako) if lsfg.adaptive_mode => format!(
                    "MAKO · {} ({} FPS)",
                    t("settings.framegen.mako.mode_adaptive"),
                    lsfg.target_fps
                )
                .into(),
                Some(FrameGenLayer::Mako) => {
                    format!("MAKO · {}×", lsfg.multiplier.clamp(2, 5)).into()
                }
                Some(FrameGenLayer::LsfgVk) => {
                    format!("LSFG-VK · {}×", lsfg.multiplier.clamp(2, 20)).into()
                }
                None => t("settings.framegen.method.none"),
            };
            info(
                t("settings.framegen.title"),
                summary,
                Some(GameSection::FrameGen),
            )
        }
        "iroriAfmf" => {
            let a = &settings.afmf;
            let summary: SharedString = if !a.enabled {
                t("settings.framegen.method.none")
            } else {
                let mut parts: Vec<String> = Vec::new();
                match a.performance_mode.trim().to_ascii_lowercase().as_str() {
                    "quality" => parts.push(t("settings.framegen.afmf.mode_quality").to_string()),
                    "performance" => {
                        parts.push(t("settings.framegen.afmf.mode_performance").to_string())
                    }
                    _ => {}
                }
                if a.gamescope_compat {
                    parts.push("Gamescope".into());
                }
                if parts.is_empty() {
                    t("settings.common.on")
                } else {
                    parts.join(", ").into()
                }
            };
            info(
                SharedString::new_static("AFMF (afmf-linux)"),
                summary,
                Some(GameSection::FrameGen),
            )
        }
        "iroriSmoothMotion" => info(
            SharedString::new_static("NVIDIA Smooth Motion"),
            on_off(settings.smooth_motion),
            Some(GameSection::FrameGen),
        ),
        "iroriSmoothMotionGraphicsQueue" => info(
            t("settings.framegen.smooth_motion.graphics_queue"),
            on_off(settings.smooth_motion_graphics_queue),
            Some(GameSection::FrameGen),
        ),
        "iroriVkBasalt" => {
            let v = &settings.vkbasalt;
            let summary: SharedString = if !v.enabled {
                t("settings.framegen.method.none")
            } else {
                let mut parts: Vec<String> = [
                    ("CAS", v.cas),
                    ("FXAA", v.fxaa),
                    ("SMAA", v.smaa),
                    ("DLS", v.dls),
                ]
                .into_iter()
                .filter(|(_, pct)| *pct > 0)
                .map(|(name, pct)| format!("{name} {pct}%"))
                .collect();
                if !v.effects.is_empty() {
                    let k = if v.effects.len() == 1 {
                        "settings.game.changed.vkbasalt_fx_one"
                    } else {
                        "settings.game.changed.vkbasalt_fx_other"
                    };
                    parts.push(t_args(k, &[("count", &v.effects.len().to_string())]).to_string());
                }
                if parts.is_empty() {
                    t("settings.common.on")
                } else {
                    parts.join(", ").into()
                }
            };
            info(
                SharedString::new_static("vkBasalt"),
                summary,
                Some(GameSection::ShadersHdr),
            )
        }
        "showFps" if cfg!(target_os = "linux") => info(
            t("settings.field.show_fps.label"),
            on_off(settings.show_fps),
            Some(GameSection::PerformanceHud),
        ),
        "iroriGameHud" => info(
            t("settings.page.performance_hud"),
            match settings.game_hud.mode {
                GameHudMode::InheritGlobal => t("settings.hud.mode.inherit_global"),
                GameHudMode::Disabled => t("settings.hud.mode.disabled"),
                GameHudMode::Custom => t("settings.hud.mode.custom"),
                GameHudMode::MangoHudUserConfig => t("settings.hud.mode.user_config"),
            },
            Some(GameSection::PerformanceHud),
        ),
        "iroriOptiscaler" => info(
            SharedString::new_static("OptiScaler"),
            optiscaler_summary(&settings.optiscaler),
            Some(GameSection::OptiScaler),
        ),
        "iroriReplay" => info(
            t("settings.game.section.clips"),
            on_off(settings.replay.enabled),
            Some(GameSection::Replay),
        ),
        "iroriEngine" => info(
            t("settings.game.changed.emulator"),
            or_default(&settings.engine),
            None,
        ),
        "iroriEngineVersion" => info(
            t("settings.game.changed.emulator_version"),
            or_default(&settings.engine_version),
            None,
        ),
        "iroriEngineOptions" => info(
            t("settings.game.changed.emulator_options"),
            match settings.engine_options.len() {
                0 => t("settings.preview.default"),
                1 => t("settings.game.overridden_one"),
                n => t_args(
                    "settings.game.overridden_other",
                    &[("count", &n.to_string())],
                ),
            },
            None,
        ),
        "iroriEngineOwnSettings" => info(
            t("settings.game.changed.emulator_own_settings"),
            on_off(settings.engine_own_settings),
            None,
        ),
        "iroriExoUseNativeScript" => info(
            t("settings.game.changed.exo_native_script"),
            on_off(settings.exo_use_native_script),
            None,
        ),
        other => {
            let label = crate::registry::FIELDS
                .iter()
                .find(|f| f.override_key() == other || f.path == other)
                .map(|f| f.label_text())
                .unwrap_or_else(|| SharedString::from(other.to_string()));
            info(label, t("settings.game.changed.custom_panel"), None)
        }
    };
    if let Some(defaults) = defaults
        && (out.summary == t("settings.framegen.method.none")
            || out.summary == t("settings.hud.mode.disabled"))
    {
        let def = describe_override(key, defaults, None).summary;
        if def != out.summary {
            let hint = t_args(
                "settings.game.changed.default_val",
                &[("value", def.as_ref())],
            );
            out.summary = format!("{} · {hint}", out.summary).into();
        }
    }
    out
}

impl GameSettingsView {
    pub(super) fn render_changed(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let form = self.form.read(cx);
        let has_form_rows = form.visible_count() > 0 || form.has_undo(cx);
        let wide = has_form_rows && form.changed_wide(window);
        let unmatched = form.unmatched_overridden_keys(cx);
        if unmatched.is_empty() {
            return self.form.clone().into_any_element();
        }
        let settings = backend(cx).settings.game(&self.id);
        let app = backend(cx).settings.app();
        let defaults = crate::store_sandbox::game_defaults_for(&app, self.id.runner.clone());
        let valid_sections = self.sections(cx);
        let hairline = irori_ui::surface::hairline_color(cx);

        let panel_count = unmatched.len();
        let expanded = form.changed_expanded("panels", panel_count);
        let panel_header = disclosure_row(
            "changed-toggle-panels",
            Some(IconName::Layers),
            t("settings.game.changed.panels_heading"),
            Some(panel_count.to_string().into()),
            expanded,
            cx,
            cx.listener(move |this, _, _, cx| {
                this.form
                    .update(cx, |f, cx| f.set_changed_expanded("panels", !expanded, cx));
            }),
        );
        let panel_card = unmatched
            .into_iter()
            .take(if expanded { panel_count } else { 0 })
            .fold(group_panel(cx).child(panel_header), |card, key| {
                let info = describe_override(&key, &settings, Some(&defaults));
                let row = RowState {
                    label: info.label,
                    help: info.summary,
                    hide_overridden_pill: true,
                    ..Default::default()
                };
                let open_target = info.target.filter(|sec| valid_sections.contains(sec));
                let key_reset = key.clone();
                let open_btn = open_target.map(|sec| {
                    Button::new(ElementId::Name(format!("changed-open-{key}").into()))
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.game.changed.open_panel"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open(sec, window, cx);
                        }))
                });
                let reset_btn = Button::new(ElementId::Name(format!("changed-reset-{key}").into()))
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RotateCcw)
                    .label(t("settings.game.reset_all.confirm"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        backend(cx)
                            .settings
                            .set_game_value(&this.id, &key_reset, None);
                        cx.notify();
                    }));
                let control = h_flex()
                    .gap_2()
                    .items_center()
                    .children(open_btn)
                    .child(reset_btn)
                    .into_any_element();
                card.child(
                    div()
                        .border_t_1()
                        .border_color(hairline)
                        .child(field_row(row, control, cx)),
                )
            });

        v_flex()
            .w_full()
            .max_w(if wide { rems(84.) } else { rems(60.) })
            .gap_4()
            .when(has_form_rows, |col| col.child(self.form.clone()))
            .child(panel_card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;

//! Rendering for `GameSection::Changed`: shows regular form overrides plus
//! readable summary rows with 1-click Open and Reset actions for overrides
//! managed by dedicated panels (`iroriGameHud`, `iroriLsfg`, `iroriSmoothMotion`,
//! `iroriVkBasalt`, `iroriOptiscaler`, `iroriEngine*`, etc.) so `Changed` is
//! never blank or cryptic when `overridden_count() > 0`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_core::{FrameGenLayer, GameHudMode, GameSettings};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::icon_halo;

use super::{GameSection, GameSettingsView};
use crate::widgets::{CAPSULE_RADIUS, RowState, field_row, group_panel, neutral_pill_tag};

struct PanelOverrideInfo {
    label: SharedString,
    summary: SharedString,
    target: Option<(GameSection, Option<&'static str>)>,
}

fn describe_override(key: &str, settings: &GameSettings) -> PanelOverrideInfo {
    match key {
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
            PanelOverrideInfo {
                label: t("settings.framegen.title"),
                summary,
                target: Some((GameSection::UpscalingFrameGen, Some("frame-gen"))),
            }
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
            PanelOverrideInfo {
                label: SharedString::new_static("AFMF (afmf-linux)"),
                summary,
                target: Some((GameSection::UpscalingFrameGen, Some("frame-gen"))),
            }
        }
        "iroriSmoothMotion" => PanelOverrideInfo {
            label: SharedString::new_static("NVIDIA Smooth Motion"),
            summary: if settings.smooth_motion {
                t("settings.common.on")
            } else {
                t("settings.framegen.method.none")
            },
            target: Some((GameSection::UpscalingFrameGen, Some("frame-gen"))),
        },
        "iroriSmoothMotionGraphicsQueue" => PanelOverrideInfo {
            label: t("settings.framegen.smooth_motion.graphics_queue"),
            summary: if settings.smooth_motion_graphics_queue {
                t("settings.common.on")
            } else {
                t("settings.framegen.method.none")
            },
            target: Some((GameSection::UpscalingFrameGen, Some("frame-gen"))),
        },
        "iroriVkBasalt" => {
            let v = &settings.vkbasalt;
            let summary: SharedString = if !v.enabled {
                t("settings.framegen.method.none")
            } else {
                let mut parts: Vec<String> = Vec::new();
                if v.cas > 0 {
                    parts.push(format!("CAS {}%", v.cas));
                }
                if v.fxaa > 0 {
                    parts.push(format!("FXAA {}%", v.fxaa));
                }
                if v.smaa > 0 {
                    parts.push(format!("SMAA {}%", v.smaa));
                }
                if v.dls > 0 {
                    parts.push(format!("DLS {}%", v.dls));
                }
                match v.effects.len() {
                    0 => {}
                    1 => parts.push(
                        t_args("settings.game.changed.vkbasalt_fx_one", &[("count", "1")])
                            .to_string(),
                    ),
                    n => parts.push(
                        t_args(
                            "settings.game.changed.vkbasalt_fx_other",
                            &[("count", &n.to_string())],
                        )
                        .to_string(),
                    ),
                }
                if parts.is_empty() {
                    t("settings.common.on")
                } else {
                    parts.join(", ").into()
                }
            };
            PanelOverrideInfo {
                label: SharedString::new_static("vkBasalt"),
                summary,
                target: Some((GameSection::ShadersHdr, None)),
            }
        }
        "iroriGameHud" => {
            let summary = match settings.game_hud.mode {
                GameHudMode::InheritGlobal => t("settings.hud.mode.inherit_global"),
                GameHudMode::Disabled => t("settings.hud.mode.disabled"),
                GameHudMode::Custom => t("settings.hud.mode.custom"),
            };
            PanelOverrideInfo {
                label: t("settings.page.performance_hud"),
                summary,
                target: Some((GameSection::PerformanceHud, None)),
            }
        }
        "iroriOptiscaler" => {
            let o = &settings.optiscaler;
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
            let summary = if parts.is_empty() {
                t("settings.game.changed.custom_panel")
            } else {
                parts.join(", ").into()
            };
            PanelOverrideInfo {
                label: SharedString::new_static("OptiScaler"),
                summary,
                target: Some((GameSection::UpscalingFrameGen, Some("optiscaler"))),
            }
        }
        "iroriReplay" => PanelOverrideInfo {
            label: t("settings.game.section.clips"),
            summary: if settings.replay.enabled {
                t("settings.common.on")
            } else {
                t("settings.framegen.method.none")
            },
            target: Some((GameSection::Replay, None)),
        },
        "iroriEngine" => PanelOverrideInfo {
            label: t("settings.game.changed.emulator"),
            summary: if settings.engine.trim().is_empty() {
                t("settings.preview.default")
            } else {
                settings.engine.clone().into()
            },
            target: None,
        },
        "iroriEngineVersion" => PanelOverrideInfo {
            label: t("settings.game.changed.emulator_version"),
            summary: if settings.engine_version.trim().is_empty() {
                t("settings.preview.default")
            } else {
                settings.engine_version.clone().into()
            },
            target: None,
        },
        "iroriEngineOptions" => {
            let count = settings.engine_options.len();
            PanelOverrideInfo {
                label: t("settings.game.changed.emulator_options"),
                summary: match count {
                    0 => t("settings.preview.default"),
                    1 => t("settings.game.overridden_one"),
                    n => t_args(
                        "settings.game.overridden_other",
                        &[("count", &n.to_string())],
                    ),
                },
                target: None,
            }
        }
        "iroriEngineOwnSettings" => PanelOverrideInfo {
            label: t("settings.game.changed.emulator_own_settings"),
            summary: if settings.engine_own_settings {
                t("settings.common.on")
            } else {
                t("settings.framegen.method.none")
            },
            target: None,
        },
        "iroriExoUseNativeScript" => PanelOverrideInfo {
            label: t("settings.game.changed.exo_native_script"),
            summary: if settings.exo_use_native_script {
                t("settings.common.on")
            } else {
                t("settings.framegen.method.none")
            },
            target: None,
        },
        other => {
            let label = crate::registry::FIELDS
                .iter()
                .find(|f| f.override_key() == other || f.path == other)
                .map(|f| f.label_text())
                .unwrap_or_else(|| SharedString::from(other.to_string()));
            PanelOverrideInfo {
                label,
                summary: t("settings.game.changed.custom_panel"),
                target: None,
            }
        }
    }
}

impl GameSettingsView {
    pub(super) fn render_changed(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let form = self.form.read(cx);
        let has_form_rows = form.visible_count() > 0;
        let two_cols = has_form_rows && form.changed_uses_two_columns(window);
        let unmatched = form.unmatched_overridden_keys();
        if unmatched.is_empty() {
            return self.form.clone().into_any_element();
        }
        let settings = backend(cx).settings.game(&self.id);
        let valid_sections = self.sections(cx);
        let hairline = irori_ui::surface::hairline_color(cx);

        let panel_count = unmatched.len();
        let panel_header = h_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_2p5()
            .items_center()
            .child(icon_halo(
                IconName::Layers,
                cx.theme().primary,
                rems(1.85),
                cx,
            ))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(t("settings.game.changed.panels_heading")),
            )
            .child(neutral_pill_tag(panel_count.to_string(), cx));

        let panel_card =
            unmatched
                .into_iter()
                .fold(group_panel(cx).child(panel_header), |card, key| {
                    let info = describe_override(&key, &settings);
                    let row = RowState {
                        label: info.label,
                        help: info.summary,
                        hide_overridden_pill: true,
                        ..Default::default()
                    };
                    let open_target = info.target.filter(|(sec, _)| valid_sections.contains(sec));
                    let key_reset = key.clone();
                    let open_btn = open_target.map(|(sec, subtab)| {
                        Button::new(ElementId::Name(format!("changed-open-{key}").into()))
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.game.changed.open_panel"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_with_subtab(sec, subtab, window, cx);
                            }))
                    });
                    let reset_btn =
                        Button::new(ElementId::Name(format!("changed-reset-{key}").into()))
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
            .max_w(if two_cols { rems(84.) } else { rems(60.) })
            .gap_4()
            .when(has_form_rows, |col| col.child(self.form.clone()))
            .child(panel_card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_panel_overrides_with_readable_summaries() {
        crate::i18n::register();
        let mut s = GameSettings::default();
        s.lsfg.enabled = true;
        s.lsfg.layer = irori_core::LAYER_MAKO.into();
        s.lsfg.multiplier = 3;
        let lsfg = describe_override("iroriLsfg", &s);
        assert!(lsfg.summary.contains("MAKO"), "{}", lsfg.summary);
        assert!(lsfg.summary.contains("3×"), "{}", lsfg.summary);
        assert_eq!(
            lsfg.target,
            Some((GameSection::UpscalingFrameGen, Some("frame-gen")))
        );

        s.vkbasalt.enabled = true;
        s.vkbasalt.cas = 40;
        s.vkbasalt.effects = vec!["clarity.fx".into()];
        let vk = describe_override("iroriVkBasalt", &s);
        assert!(vk.summary.contains("CAS 40%"), "{}", vk.summary);
        assert!(!vk.summary.contains("{count}"), "{}", vk.summary);
        assert!(vk.summary.contains('1'), "{}", vk.summary);
        assert_eq!(vk.target, Some((GameSection::ShadersHdr, None)));

        s.afmf.enabled = true;
        s.afmf.gamescope_compat = true;
        let afmf = describe_override("iroriAfmf", &s);
        assert!(afmf.summary.contains("Gamescope"), "{}", afmf.summary);
        assert_eq!(
            afmf.target,
            Some((GameSection::UpscalingFrameGen, Some("frame-gen")))
        );

        s.engine = "retroarch".into();
        let emu = describe_override("iroriEngine", &s);
        assert_eq!(emu.summary.as_ref(), "retroarch");
        assert_eq!(emu.target, None);

        s.engine_options
            .insert("retroarch".into(), serde_json::Map::new());
        let emu_opts = describe_override("iroriEngineOptions", &s);
        assert_eq!(emu_opts.summary, t("settings.game.overridden_one"));
    }
}

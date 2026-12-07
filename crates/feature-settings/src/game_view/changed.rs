//! Rendering for `GameSection::Changed`: shows regular form overrides plus
//! readable summary rows with 1-click Open and Reset actions for overrides
//! managed by dedicated panels (`iroriGameHud`, `iroriLsfg`, `iroriSmoothMotion`,
//! `iroriVkBasalt`, `iroriOptiscaler`, etc.) so `Changed` is never blank when
//! `overridden_count() > 0`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_core::{FrameGenLayer, GameHudMode, GameSettings};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::{GameSection, GameSettingsView};
use crate::widgets::{CAPSULE_RADIUS, RowState, field_row, group_heading, group_panel};

struct PanelOverrideInfo {
    label: SharedString,
    summary: SharedString,
    target: Option<(GameSection, Option<usize>)>,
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
                target: Some((GameSection::Optiscaler, Some(1))),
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
                target: Some((GameSection::Optiscaler, Some(1))),
            }
        }
        "iroriSmoothMotion" => PanelOverrideInfo {
            label: SharedString::new_static("NVIDIA Smooth Motion"),
            summary: if settings.smooth_motion {
                t("settings.common.on")
            } else {
                t("settings.framegen.method.none")
            },
            target: Some((GameSection::Optiscaler, Some(1))),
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
                if !v.effects.is_empty() {
                    parts.push(
                        t_args(
                            "settings.game.changed.vkbasalt_fx",
                            &[("count", &v.effects.len().to_string())],
                        )
                        .to_string(),
                    );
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
                target: Some((GameSection::Reshade, Some(1))),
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
            if o.force_reflex == 1 {
                parts.push(format!(
                    "{}: {}",
                    t("settings.optiscaler.reflex.label"),
                    t("settings.optiscaler.reflex.disable")
                ));
            } else if o.force_reflex == 2 {
                parts.push(format!(
                    "{}: {}",
                    t("settings.optiscaler.reflex.label"),
                    t("settings.optiscaler.reflex.enable")
                ));
            }
            if o.force_latency_flex {
                parts.push("LatencyFlex".into());
            }
            if o.force_fsr4_i8 {
                parts.push("FSR 4 INT8".into());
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
                target: Some((GameSection::Optiscaler, Some(0))),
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
    pub(super) fn render_changed(&self, cx: &mut Context<Self>) -> AnyElement {
        let form = self.form.read(cx);
        let has_form_rows = form.visible_count() > 0;
        let unmatched = form.unmatched_overridden_keys();
        if unmatched.is_empty() {
            return self.form.clone().into_any_element();
        }
        let settings = backend(cx).settings.game(&self.id);
        let valid_sections = self.sections(cx);
        let border = cx.theme().border;

        let panel_card =
            unmatched
                .into_iter()
                .enumerate()
                .fold(group_panel(cx), |card, (ix, key)| {
                    let info = describe_override(&key, &settings);
                    let row = RowState {
                        label: info.label,
                        help: info.summary,
                        ..Default::default()
                    };
                    let open_target = info.target.filter(|(sec, _)| valid_sections.contains(sec));
                    let key_reset = key.clone();
                    let open_btn = open_target.map(|(sec, subtab)| {
                        Button::new(ElementId::Name(format!("changed-open-{key}").into()))
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.game.changed.open_panel"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(tab) = subtab {
                                    match sec {
                                        GameSection::Optiscaler => this.upscaling_tab = tab,
                                        GameSection::Reshade => this.postfx_tab = tab,
                                        _ => {}
                                    }
                                }
                                this.open(sec, window, cx);
                            }))
                    });
                    let reset_btn =
                        Button::new(ElementId::Name(format!("changed-reset-{key}").into()))
                            .ghost()
                            .small()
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
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(field_row(row, control, cx)),
                    )
                });

        v_flex()
            .w_full()
            .gap_3()
            .when(has_form_rows, |col| col.child(self.form.clone()))
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(group_heading(t("settings.game.changed.panels_heading"), cx))
                    .child(panel_card),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_panel_overrides_with_readable_summaries() {
        let mut s = GameSettings::default();
        s.lsfg.enabled = true;
        s.lsfg.layer = irori_core::LAYER_MAKO.into();
        s.lsfg.multiplier = 3;
        let lsfg = describe_override("iroriLsfg", &s);
        assert!(lsfg.summary.contains("MAKO"), "{}", lsfg.summary);
        assert!(lsfg.summary.contains("3×"), "{}", lsfg.summary);
        assert_eq!(lsfg.target, Some((GameSection::Optiscaler, Some(1))));

        s.vkbasalt.enabled = true;
        s.vkbasalt.cas = 40;
        let vk = describe_override("iroriVkBasalt", &s);
        assert!(vk.summary.contains("CAS 40%"), "{}", vk.summary);
        assert_eq!(vk.target, Some((GameSection::Reshade, Some(1))));

        s.afmf.enabled = true;
        s.afmf.gamescope_compat = true;
        let afmf = describe_override("iroriAfmf", &s);
        assert!(afmf.summary.contains("Gamescope"), "{}", afmf.summary);
        assert_eq!(afmf.target, Some((GameSection::Optiscaler, Some(1))));
    }
}

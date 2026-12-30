//! Custom `.fx` shader section, active execution pipeline strip, virtualized
//! `.fx` list, and collapsible shared shader packs for `VkBasaltPanel`.

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
    rems, uniform_list,
};
use irori_settings_schema::VkBasaltSettings;
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, PillTone};
use irori_ui::i18n::{t, t_args};

use super::VkBasaltPanel;
use crate::graphics_mods::{
    CapsuleBtnExt as _, ShaderPacksSpec, dyn_btn, dyn_id, shader_packs_disclosure, tonal_strip,
};
use irori_ui::settings_widgets::{SegmentedOption, capsule_choice, capsule_input_shell};

const FX_ROW_REM: f32 = 2.0;
const MAX_VISIBLE_FX_ROWS: usize = 7;

pub(super) struct PipelineItem {
    pub(super) name: String,
    pub(super) builtin: bool,
}

pub(super) fn pipeline_items(
    settings: &VkBasaltSettings,
    available_fx: &[String],
) -> Vec<PipelineItem> {
    let mut chain: Vec<PipelineItem> = settings
        .ordered_builtins()
        .into_iter()
        .filter(|&(_, v)| v > 0)
        .map(|(name, _)| PipelineItem {
            name: name.into(),
            builtin: true,
        })
        .collect();
    for name in &settings.effects {
        let trimmed = name.trim();
        if available_fx.iter().any(|fx| fx == trimmed)
            && !chain.iter().any(|c| c.name.eq_ignore_ascii_case(trimmed))
        {
            chain.push(PipelineItem {
                name: trimmed.to_string(),
                builtin: false,
            });
        }
    }
    chain
}

impl VkBasaltPanel {
    fn render_pipeline_strip(
        &self,
        pipeline: &[PipelineItem],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if pipeline.is_empty() {
            return None;
        }
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();

        let mut row = tonal_strip(cx)
            .justify_start()
            .gap_1p5()
            .bg(c.secondary.opacity(0.28))
            .border_t_1()
            .border_color(c.hairline)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .mr_1()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(c.muted)
                            .child(t("settings.postfx.vkbasalt.pipeline")),
                    )
                    .child(irori_ui::tooltip::info_tip(
                        "vkb-pipeline-tip",
                        t("settings.postfx.vkbasalt.pipeline_help"),
                        cx,
                    )),
            );

        for (ix, item) in pipeline.iter().enumerate() {
            if ix > 0 {
                row = row.child(div().text_xs().text_color(c.muted).child("→"));
            }
            if item.builtin {
                row = row.child(Pill::neutral(item.name.clone().into()).mono());
                continue;
            }
            let mv = |id: String,
                      label: &'static str,
                      peer: &PipelineItem,
                      cx: &mut Context<Self>| {
                let name = item.name.clone();
                let other = peer.name.clone();
                dyn_btn(id, CapsuleBtnVariant::Ghost, label)
                    .xs()
                    .on_click_fn(cx.listener(move |this, _, _, cx| {
                        this.update_settings(cx, |s| swap_effects(&mut s.effects, &name, &other));
                    }))
            };
            let up = ix
                .checked_sub(1)
                .and_then(|i| pipeline.get(i))
                .filter(|p| !p.builtin)
                .map(|peer| mv(format!("vkb-fx-up-{ix}"), "←", peer, cx));
            let down = pipeline
                .get(ix + 1)
                .map(|peer| mv(format!("vkb-fx-down-{ix}"), "→", peer, cx));
            let rm_name = item.name.clone();
            let rm = CapsuleBtn::new(dyn_id(format!("vkb-fx-rm-{ix}")), CapsuleBtnVariant::Ghost)
                .xs()
                .with_icon(IconName::Close)
                .on_click_fn(cx.listener(move |this, _, _, cx| {
                    let n = rm_name.clone();
                    this.update_settings(cx, |s| s.effects.retain(|e| e.trim() != n));
                }));
            row = row.child(
                h_flex()
                    .items_center()
                    .gap_0p5()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .border_1()
                    .border_color(c.primary.opacity(0.55))
                    .bg(c.primary.opacity(0.12))
                    .child(
                        div()
                            .text_xs()
                            .font_family(mono.clone())
                            .min_w_0()
                            .truncate()
                            .child(item.name.clone()),
                    )
                    .children(up)
                    .children(down)
                    .child(rm),
            );
        }
        Some(row.into_any_element())
    }

    fn render_fx_list(
        &self,
        total_fx: usize,
        filtered_fx: Vec<String>,
        active_effects: Vec<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        if total_fx == 0 || filtered_fx.is_empty() {
            let msg = if total_fx == 0 {
                t("settings.postfx.vkbasalt.fx_empty_short")
            } else {
                t_args("settings.common.no_match", &[("query", self.query.trim())])
            };
            return div()
                .px_4()
                .when(total_fx == 0, |d| d.pb_3())
                .when(total_fx > 0, |d| {
                    d.py_3().border_t_1().border_color(c.hairline)
                })
                .text_xs()
                .text_color(c.muted)
                .child(msg)
                .into_any_element();
        }
        let mono = cx.theme().mono_font_family.clone();
        let count = filtered_fx.len();
        let list_h = rems(FX_ROW_REM * count.min(MAX_VISIBLE_FX_ROWS) as f32);
        let list = uniform_list(
            "vkbasalt-fx-list",
            count,
            cx.processor(move |_, range: Range<usize>, _, cx| {
                range
                    .filter_map(|ix| {
                        let name = filtered_fx.get(ix)?.clone();
                        let on = active_effects.iter().any(|e| e.trim() == name);
                        let effect_name = name.clone();
                        Some(
                            h_flex()
                                .w_full()
                                .h(rems(FX_ROW_REM))
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_4()
                                .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(if on { c.fg } else { c.muted })
                                        .when(on, |d| d.font_semibold())
                                        .child(format!("{name}.fx")),
                                )
                                .child(
                                    Switch::new(dyn_id(format!("vkb-fx-{ix}")))
                                        .small()
                                        .checked(on)
                                        .on_change(cx.listener(
                                            move |this, checked: &bool, _, cx| {
                                                let (n, on) = (effect_name.clone(), *checked);
                                                this.update_settings(cx, |s| {
                                                    s.effects.retain(|e| e.trim() != n);
                                                    if on {
                                                        s.effects.push(n);
                                                    }
                                                });
                                            },
                                        )),
                                ),
                        )
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.fx_scroll)
        .w_full()
        .h(list_h);

        div()
            .relative()
            .w_full()
            .h(list_h)
            .overflow_hidden()
            .border_t_1()
            .border_color(c.hairline)
            .child(list)
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&self.fx_scroll)
                        .id("vkbasalt-fx-scrollbar")
                        .viewport_from_layout(),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_fx_section(
        &self,
        settings: &VkBasaltSettings,
        pipeline: &[PipelineItem],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let available_fx: Vec<String> = self
            .status
            .as_ref()
            .map(|s| s.fx_effects.clone())
            .unwrap_or_default();
        let total_fx = available_fx.len();
        let active_fx_count = pipeline.iter().filter(|item| !item.builtin).count();
        let effective_active_only = self.active_only && active_fx_count > 0;
        let query = self.query.trim().to_ascii_lowercase();
        let filtered_fx: Vec<String> = available_fx
            .iter()
            .filter(|n| query.is_empty() || n.to_ascii_lowercase().contains(&query))
            .filter(|n| !effective_active_only || settings.effects.iter().any(|e| e.trim() == *n))
            .cloned()
            .collect();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .pt_3()
            .pb_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child(t("settings.postfx.vkbasalt.fx_custom_title")),
                    )
                    .child(irori_ui::tooltip::info_tip(
                        "vkb-fx-custom-tip",
                        t("settings.postfx.vkbasalt.fx_custom_help"),
                        cx,
                    )),
            )
            .when(active_fx_count > 0, |row| {
                row.child(Pill::tonal(
                    format!("{active_fx_count}/{total_fx}").into(),
                    PillTone::Primary,
                ))
            });

        let toolbar = (total_fx > 0).then(|| {
            let opt = |id: &'static str,
                       label: SharedString,
                       active: bool,
                       cx: &mut Context<Self>| SegmentedOption {
                id: id.into(),
                debug_id: id.into(),
                label,
                tooltip: None,
                selected: effective_active_only == active,
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.active_only = active;
                    this.fx_scroll
                        .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
                    cx.notify();
                })),
            };
            let filter_pill = (active_fx_count > 0).then(|| {
                let active_label = t_args(
                    "settings.postfx.vkbasalt.active_filter_count",
                    &[("count", &active_fx_count.to_string())],
                );
                let opts = [
                    opt("vkb-filter-all", t("settings.common.all"), false, cx),
                    opt("vkb-filter-active", active_label, true, cx),
                ];
                capsule_choice(opts, false, cx)
            });
            h_flex()
                .w_full()
                .items_center()
                .flex_wrap()
                .gap_2()
                .px_4()
                .pb_2p5()
                .child(
                    capsule_input_shell(cx).flex_1().min_w_0().child(
                        Input::new(&self.search)
                            .appearance(false)
                            .small()
                            .cleanable(true),
                    ),
                )
                .children(filter_pill)
        });

        let installed_packs = self
            .status
            .as_ref()
            .map(|s| s.installed_packs.as_slice())
            .unwrap_or(&[]);
        let packs = shader_packs_disclosure(
            ShaderPacksSpec {
                id_prefix: "vkb",
                title: t("settings.postfx.packs.shared_title"),
                tip_key: "vkb-packs-tip",
                tip_text: t("settings.postfx.packs.shared_help"),
                installed_packs,
                busy_pack: self.installing_pack,
                disabled: false,
                open: self.packs_open || total_fx == 0,
                open_shaders_dir: None,
            },
            |this, cx| {
                this.packs_open = !this.packs_open;
                cx.notify();
            },
            Self::run_pack_op,
            cx,
        );

        v_flex()
            .w_full()
            .child(header)
            .children(toolbar)
            .children(self.render_pipeline_strip(pipeline, cx))
            .child(self.render_fx_list(total_fx, filtered_fx, settings.effects.clone(), cx))
            .child(packs)
            .into_any_element()
    }
}

// Swap adjacent visible effects, skipping unavailable packs without
// deleting their saved positions.
fn swap_effects(effects: &mut [String], first: &str, second: &str) {
    let index = |name: &str| effects.iter().position(|e| e.trim() == name);
    if let (Some(a), Some(b)) = (index(first), index(second)) {
        effects.swap(a, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reordering_an_effect_skips_unavailable_packs() {
        let mut effects = vec!["A".into(), "missing".into(), "B".into()];
        swap_effects(&mut effects, "B", "A");
        assert_eq!(effects, ["B", "missing", "A"]);
    }
}

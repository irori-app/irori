//! Custom `.fx` shader section, active execution pipeline strip, virtualized
//! `.fx` list, and collapsible shared shader packs for `VkBasaltPanel`.

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div, rems, uniform_list,
};
use irori_core::VkBasaltSettings;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::VkBasaltPanel;
use crate::graphics_mods::shader_packs_disclosure;
use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, info_tip_icon,
    semantic_pill_tag,
};

/// Row height for virtualized `.fx` shader entries.
const FX_ROW_REM: f32 = 2.0;
/// Maximum `.fx` rows visible at once before scrolling.
const MAX_VISIBLE_FX_ROWS: usize = 7;

pub(super) struct PipelineItem {
    pub(super) name: String,
    pub(super) builtin: bool,
}

pub(super) fn pipeline_items(
    settings: &VkBasaltSettings,
    available_fx: &[String],
) -> Vec<PipelineItem> {
    let mut chain = Vec::new();
    if settings.smaa > 0 {
        chain.push(PipelineItem {
            name: "smaa".into(),
            builtin: true,
        });
    }
    if settings.fxaa > 0 {
        chain.push(PipelineItem {
            name: "fxaa".into(),
            builtin: true,
        });
    }
    if settings.cas > 0 {
        chain.push(PipelineItem {
            name: "cas".into(),
            builtin: true,
        });
    }
    if settings.dls > 0 {
        chain.push(PipelineItem {
            name: "dls".into(),
            builtin: true,
        });
    }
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
        settings: &VkBasaltSettings,
        pipeline: &[PipelineItem],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if pipeline.is_empty() {
            return None;
        }
        let (muted_fg, primary, secondary, mono) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.primary,
                th.secondary,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let fx_len = settings.effects.len();

        let mut row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .px_4()
            .py_2p5()
            .bg(secondary.opacity(0.28))
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .mr_1()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .child(t("settings.postfx.vkbasalt.pipeline")),
                    )
                    .child(info_tip_icon(
                        "vkb-pipeline-tip",
                        t("settings.postfx.vkbasalt.pipeline_help"),
                        cx,
                    )),
            );

        for (ix, item) in pipeline.iter().enumerate() {
            if ix > 0 {
                row = row.child(div().text_xs().text_color(muted_fg).child("→"));
            }
            if item.builtin {
                row = row.child(
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .border_1()
                        .border_color(border)
                        .text_xs()
                        .font_family(mono.clone())
                        .child(item.name.clone()),
                );
            } else {
                let fx_pos = settings.effects.iter().position(|e| e == &item.name);
                let name_up = item.name.clone();
                let name_down = item.name.clone();
                let name_rm = item.name.clone();
                let chip = h_flex()
                    .items_center()
                    .gap_0p5()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .border_1()
                    .border_color(primary.opacity(0.55))
                    .bg(primary.opacity(0.12))
                    .child(
                        div()
                            .text_xs()
                            .font_family(mono.clone())
                            .child(item.name.clone()),
                    )
                    .when(fx_pos.is_some_and(|p| p > 0), |c| {
                        c.child(
                            Button::new(ElementId::Name(format!("vkb-fx-up-{ix}").into()))
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label("←")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_effect(&name_up, -1, cx);
                                })),
                        )
                    })
                    .when(fx_pos.is_some_and(|p| p + 1 < fx_len), |c| {
                        c.child(
                            Button::new(ElementId::Name(format!("vkb-fx-down-{ix}").into()))
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label("→")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_effect(&name_down, 1, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(ElementId::Name(format!("vkb-fx-rm-{ix}").into()))
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Close)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let n = name_rm.clone();
                                this.update_settings(cx, |s| s.effects.retain(|e| e != &n));
                            })),
                    );
                row = row.child(chip);
            }
        }
        Some(row.into_any_element())
    }

    pub(super) fn render_fx_section(
        &self,
        settings: &VkBasaltSettings,
        pipeline: &[PipelineItem],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted_fg, fg, primary, mono) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.foreground,
                th.primary,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);

        let available_fx: Vec<String> = self
            .status
            .as_ref()
            .map(|s| s.fx_effects.clone())
            .unwrap_or_default();
        let total_fx = available_fx.len();
        let active_fx_count = settings
            .effects
            .iter()
            .filter(|e| available_fx.iter().any(|fx| fx == *e))
            .count();
        let effective_active_only = self.active_only && active_fx_count > 0;

        let query = self.query.trim().to_ascii_lowercase();
        let filtered_fx: Vec<String> = available_fx
            .iter()
            .filter(|n| query.is_empty() || n.to_ascii_lowercase().contains(&query))
            .filter(|n| !effective_active_only || settings.effects.iter().any(|e| e == *n))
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
                    .child(info_tip_icon(
                        "vkb-fx-custom-tip",
                        t("settings.postfx.vkbasalt.fx_custom_help"),
                        cx,
                    )),
            )
            .when(active_fx_count > 0, |row| {
                let count: SharedString = format!("{active_fx_count}/{total_fx}").into();
                row.child(semantic_pill_tag(count, primary, cx))
            });

        let toolbar = (total_fx > 0).then(|| {
            let active_label = t_args(
                "settings.postfx.vkbasalt.active_filter_count",
                &[("count", &active_fx_count.to_string())],
            );
            let filter_pill = (active_fx_count > 0).then(|| {
                capsule_choice(
                    [
                        SegmentedOption {
                            id: "vkb-filter-all".into(),
                            debug_id: "vkb-filter-all".into(),
                            label: t("settings.common.all"),
                            tooltip: None,
                            selected: !effective_active_only,
                            on_click: Box::new(cx.listener(|this, _, _, cx| {
                                this.active_only = false;
                                this.fx_scroll
                                    .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
                                cx.notify();
                            })),
                        },
                        SegmentedOption {
                            id: "vkb-filter-active".into(),
                            debug_id: "vkb-filter-active".into(),
                            label: active_label,
                            tooltip: None,
                            selected: effective_active_only,
                            on_click: Box::new(cx.listener(|this, _, _, cx| {
                                this.active_only = true;
                                this.fx_scroll
                                    .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
                                cx.notify();
                            })),
                        },
                    ],
                    false,
                    cx,
                )
            });
            h_flex()
                .w_full()
                .items_center()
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

        let list_body: AnyElement = if total_fx == 0 {
            div()
                .px_4()
                .pb_3()
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.postfx.vkbasalt.fx_empty_short"))
                .into_any_element()
        } else if filtered_fx.is_empty() {
            div()
                .px_4()
                .py_3()
                .border_t_1()
                .border_color(border)
                .text_xs()
                .text_color(muted_fg)
                .child(t_args(
                    "settings.common.no_match",
                    &[("query", self.query.trim())],
                ))
                .into_any_element()
        } else {
            let count = filtered_fx.len();
            let visible = count.min(MAX_VISIBLE_FX_ROWS);
            let list_h = rems(FX_ROW_REM * visible as f32);
            let active_effects = settings.effects.clone();
            let list = uniform_list(
                "vkbasalt-fx-list",
                count,
                cx.processor(move |_this, range: Range<usize>, _window, cx| {
                    range
                        .filter_map(|ix| {
                            let name = filtered_fx.get(ix)?.clone();
                            let on = active_effects.iter().any(|e| e == &name);
                            let effect_name = name.clone();
                            Some(
                                h_flex()
                                    .w_full()
                                    .h(rems(FX_ROW_REM))
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .px_4()
                                    .when(ix > 0, |r| r.border_t_1().border_color(border))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .text_color(if on { fg } else { muted_fg })
                                            .when(on, |d| d.font_semibold())
                                            .child(format!("{name}.fx")),
                                    )
                                    .child(
                                        Switch::new(ElementId::Name(format!("vkb-fx-{ix}").into()))
                                            .small()
                                            .checked(on)
                                            .on_change(cx.listener(
                                                move |this, checked: &bool, _, cx| {
                                                    let n = effect_name.clone();
                                                    let checked = *checked;
                                                    this.update_settings(cx, |s| {
                                                        s.effects.retain(|e| e != &n);
                                                        if checked {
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
                .border_color(border)
                .child(list)
                .child(
                    div().absolute().inset_0().child(
                        Scrollbar::vertical(&self.fx_scroll)
                            .id("vkbasalt-fx-scrollbar")
                            .viewport_from_layout(),
                    ),
                )
                .into_any_element()
        };

        let installed_packs = self
            .status
            .as_ref()
            .map(|s| s.installed_packs.as_slice())
            .unwrap_or(&[]);
        let entity_toggle = cx.entity();
        let entity_install = cx.entity();
        let entity_uninstall = cx.entity();
        let packs = shader_packs_disclosure(
            "vkb",
            t("settings.postfx.packs.shared_title"),
            "vkb-packs-tip",
            t("settings.postfx.packs.shared_help"),
            installed_packs,
            self.installing_pack,
            false,
            self.packs_open || total_fx == 0,
            None,
            move |_, cx| {
                entity_toggle.update(cx, |this, cx| {
                    this.packs_open = !this.packs_open;
                    cx.notify();
                });
            },
            move |pack_id, window, cx| {
                entity_install.update(cx, |this, cx| this.install_pack(pack_id, window, cx));
            },
            move |pack_id, window, cx| {
                entity_uninstall.update(cx, |this, cx| this.uninstall_pack(pack_id, window, cx));
            },
            cx,
        );

        v_flex()
            .w_full()
            .child(header)
            .children(toolbar)
            .children(self.render_pipeline_strip(settings, pipeline, cx))
            .child(list_body)
            .child(packs)
            .into_any_element()
    }
}

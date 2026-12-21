//! What a collection holds, before it is installed: its notes, the optional
//! mods to pick and the size to download.

use std::sync::Arc;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, Window, div, rems,
};
use irori_services::CollectionPreview;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::surface_box;

use super::{CollectionsDialog, Stage};
use crate::load::Load;
use crate::mods::{btn_ghost, btn_primary, muted_sm, muted_xs};

/// Height of one optional mod's row, in rems.
const ROW_REMS: f32 = 2.6;
/// Rows of optional mods shown before the list scrolls.
const VISIBLE_ROWS: usize = 7;

impl CollectionsDialog {
    pub(super) fn render_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Stage::Preview { load, .. } = &self.stage else {
            return div().into_any_element();
        };
        let back = btn_ghost("coll-back", t("game.mods.coll_back"))
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        let preview = match load {
            Load::Idle | Load::Loading => {
                return v_flex()
                    .gap_3()
                    .child(back)
                    .child(muted_sm(t("game.mods.coll_reading"), cx))
                    .into_any_element();
            }
            Load::Failed(e) => {
                let danger = irori_ui::theme::UiColors::of(cx).danger;
                return v_flex()
                    .gap_3()
                    .child(back)
                    .child(div().text_sm().text_color(danger).child(e.clone()))
                    .into_any_element();
            }
            Load::Ready(p) => p.clone(),
        };
        let plan = &preview.plan;
        let optional_total = plan.mods.len() - plan.required();
        let bytes = plan.download_bytes(|m| !m.optional) + self.optional_bytes(&preview);
        let summary = t_args(
            "game.mods.coll_summary",
            &[
                ("required", &plan.required().to_string()),
                ("optional", &optional_total.to_string()),
                ("size", &irori_core::util::format_bytes(bytes)),
            ],
        );
        let notes = (!plan.instructions.trim().is_empty()).then(|| {
            let text: String = plan.instructions.chars().take(1500).collect();
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .child(t("game.mods.coll_notes")),
                )
                .child(max_h_scroll(
                    "coll-notes",
                    rems(7.),
                    div().w_full().text_xs().child(text),
                ))
        });
        let version_warning = preview
            .installed_version
            .as_ref()
            .filter(|v| {
                !plan.game_versions.is_empty()
                    && !irori_mods::pe_version::matches_any(v, &plan.game_versions)
            })
            .map(|installed| {
                let c = irori_ui::theme::UiColors::of(cx);
                div().text_sm().text_color(c.danger).child(t_args(
                    "game.mods.coll_version_warning",
                    &[
                        ("wanted", &plan.game_versions.join(", ")),
                        ("installed", installed),
                    ],
                ))
            });
        let optional_list =
            (optional_total > 0).then(|| self.render_optional(&preview, window, cx));
        v_flex()
            .gap_3()
            .child(back)
            .child(
                v_flex()
                    .gap_0p5()
                    .child(div().text_lg().font_semibold().child(plan.name.clone()))
                    .child(muted_xs(
                        t_args(
                            "game.mods.coll_by",
                            &[
                                ("author", &plan.author),
                                ("revision", &preview.revision.number.to_string()),
                            ],
                        ),
                        cx,
                    )),
            )
            .child(div().text_sm().child(summary))
            .children(version_warning)
            .children(notes)
            .children(optional_list)
            .child(
                h_flex().justify_end().child(
                    btn_primary("coll-install", t("game.mods.coll_install"))
                        .on_click(cx.listener(|this, _, w, cx| this.start(w, cx))),
                ),
            )
            .into_any_element()
    }

    /// Download size of the optional mods the user picked.
    fn optional_bytes(&self, preview: &Arc<CollectionPreview>) -> u64 {
        let Stage::Preview { optional, .. } = &self.stage else {
            return 0;
        };
        preview
            .plan
            .download_bytes(|m| m.optional && optional.contains(&m.index))
    }

    fn render_optional(
        &mut self,
        preview: &Arc<CollectionPreview>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<usize> = preview
            .plan
            .mods
            .iter()
            .enumerate()
            .filter(|(_, m)| m.optional)
            .map(|(pos, _)| pos)
            .collect();
        self.size_rows(rows.len(), ROW_REMS, window);
        let count = rows.len();
        let preview = preview.clone();
        let list = v_virtual_list(
            cx.entity(),
            "coll-optional",
            self.sizes.clone(),
            move |this, range, _, cx| {
                let Stage::Preview { optional, .. } = &this.stage else {
                    return Vec::new();
                };
                range
                    .filter_map(|ix| {
                        let m = preview.plan.mods.get(*rows.get(ix)?)?;
                        let index = m.index;
                        let checked = optional.contains(&index);
                        let label = if m.version.is_empty() {
                            m.name.clone()
                        } else {
                            format!("{} ({})", m.name, m.version)
                        };
                        Some(
                            h_flex()
                                .h(rems(ROW_REMS))
                                .px_2()
                                .items_center()
                                .child(
                                    Checkbox::new(("coll-opt", index))
                                        .label(label)
                                        .checked(checked)
                                        .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                            this.pick_optional(index, *v, cx)
                                        })),
                                )
                                .when(m.size_bytes > 0, |r| {
                                    r.child(Pill::neutral(
                                        irori_core::util::format_bytes(m.size_bytes).into(),
                                    ))
                                })
                                .into_any_element(),
                        )
                    })
                    .collect()
            },
        )
        .size_full();
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .child(t("game.mods.coll_optional")),
            )
            .child(
                surface_box(cx)
                    .id("coll-optional-box")
                    .w_full()
                    .h(rems(ROW_REMS * count.min(VISIBLE_ROWS) as f32))
                    .overflow_hidden()
                    .child(list),
            )
            .into_any_element()
    }

    fn pick_optional(&mut self, index: usize, on: bool, cx: &mut Context<Self>) {
        if let Stage::Preview { optional, .. } = &mut self.stage {
            if on {
                optional.insert(index);
            } else {
                optional.remove(&index);
            }
        }
        cx.notify();
    }
}

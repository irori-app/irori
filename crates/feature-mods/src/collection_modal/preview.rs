//! Preview stage of [`CollectionModal`]: required & optional mods with
//! already-installed pills, author notes, PE game-version warning, and
//! dedicated clean profile toggle.

use std::sync::Arc;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{StyledExt as _, WindowExt as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, Window, div, px, rems,
};
use irori_services_mods::{CollectionPreview, pe_version_matches_any};

use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{max_h_scroll, visible_size};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::{
    CollectionModal, LoadState, Stage, btn_ghost, btn_outline, btn_primary, muted_sm, muted_xs,
    row_height_rems,
};

const ROW_REMS: f32 = 2.5;

impl CollectionModal {
    pub(super) fn render_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Stage::Preview {
            load,
            dedicated_profile,
            allow_back,
            ..
        } = &self.stage
        else {
            return div().into_any_element();
        };
        let dedicated_profile = *dedicated_profile;
        let allow_back = *allow_back;
        let back = allow_back.then(|| {
            btn_ghost("coll-back", t("ui.collections.back"))
                .on_click(cx.listener(|this, _, _, cx| this.back(cx)))
        });
        let preview = match load {
            LoadState::Idle | LoadState::Loading => {
                return v_flex()
                    .gap_3()
                    .children(back)
                    .child(muted_sm(t("ui.collections.reading"), cx))
                    .into_any_element();
            }
            LoadState::Failed(e) => {
                let danger = UiColors::of(cx).danger;
                return v_flex()
                    .gap_3()
                    .children(back)
                    .child(div().text_sm().text_color(danger).child(e.clone()))
                    .into_any_element();
            }
            LoadState::Ready(p) => p.clone(),
        };

        let plan = &preview.plan;
        let optional_total = plan.mods.len().saturating_sub(plan.required());
        let bytes = plan.download_bytes(|m| !m.optional) + self.optional_bytes(&preview);
        let summary = t_args(
            "ui.collections.summary",
            &[
                ("required", &plan.required().to_string()),
                ("optional", &optional_total.to_string()),
                ("size", &irori_core::util::format_bytes(bytes)),
            ],
        );

        let version_warning = preview
            .installed_version
            .as_ref()
            .filter(|v| {
                !plan.game_versions.is_empty() && !pe_version_matches_any(v, &plan.game_versions)
            })
            .map(|installed| {
                let c = UiColors::of(cx);
                div().text_xs().text_color(c.danger).child(t_args(
                    "ui.collections.version_warning",
                    &[
                        ("wanted", &plan.game_versions.join(", ")),
                        ("installed", installed),
                    ],
                ))
            });

        let has_notes = !plan.instructions.trim().is_empty();
        let notes = has_notes.then(|| {
            let text: String = plan.instructions.chars().take(1200).collect();
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .child(t("ui.collections.notes")),
                )
                .child(max_h_scroll(
                    "coll-notes",
                    rems(5.),
                    div().w_full().text_xs().child(text),
                ))
        });

        let profile_label = t_args(
            "ui.collections.dedicated_profile",
            &[("name", plan.name.as_str())],
        );
        let profile_row = Checkbox::new("coll-dedicated-profile")
            .label(profile_label)
            .checked(dedicated_profile)
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                if let Stage::Preview {
                    dedicated_profile, ..
                } = &mut this.stage
                {
                    *dedicated_profile = *on;
                    cx.notify();
                }
            }));

        let list_max_h = preview_list_height(
            window,
            version_warning.is_some(),
            has_notes,
            plan.mods.len(),
        );
        let mods_list = self.render_preview_mods(&preview, list_max_h, window, cx);

        v_flex()
            .gap_2p5()
            .children(back)
            .child(
                v_flex()
                    .gap_0p5()
                    .child(div().text_lg().font_semibold().child(plan.name.clone()))
                    .child(muted_xs(
                        t_args(
                            "ui.collections.by",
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
            .child(profile_row)
            .child(mods_list)
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        btn_outline("coll-preview-cancel", t("ui.collections.cancel"))
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                    )
                    .child(
                        btn_primary("coll-install", t("ui.collections.install"))
                            .on_click(cx.listener(|this, _, w, cx| this.start(w, cx))),
                    ),
            )
            .into_any_element()
    }

    fn optional_bytes(&self, preview: &Arc<CollectionPreview>) -> u64 {
        let Stage::Preview { optional, .. } = &self.stage else {
            return 0;
        };
        preview
            .plan
            .download_bytes(|m| m.optional && optional.contains(&m.index))
    }

    fn render_preview_mods(
        &mut self,
        preview: &Arc<CollectionPreview>,
        list_h: gpui_kit::Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = preview.plan.mods.len();
        self.size_rows(count, ROW_REMS, window);
        let preview = preview.clone();
        let c = UiColors::of(cx);
        let list = v_virtual_list(
            cx.entity(),
            "coll-preview-mods",
            self.sizes.clone(),
            move |this, range, _, cx| {
                let Stage::Preview { optional, .. } = &this.stage else {
                    return Vec::new();
                };
                range
                    .filter_map(|pos| {
                        let m = preview.plan.mods.get(pos)?;
                        let index = m.index;
                        let installed = preview.already_installed.contains(&index);
                        let label = if m.version.is_empty() {
                            m.name.clone()
                        } else {
                            format!("{} ({})", m.name, m.version)
                        };
                        let leading: AnyElement = if m.optional {
                            Checkbox::new(("coll-opt", index))
                                .label(label)
                                .checked(optional.contains(&index))
                                .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                    this.pick_optional(index, *v, cx);
                                }))
                                .into_any_element()
                        } else {
                            h_flex()
                                .gap_2()
                                .items_center()
                                .min_w_0()
                                .child(Pill::tonal(
                                    t("ui.collections.required_badge"),
                                    PillTone::Info,
                                ))
                                .child(div().truncate().text_sm().child(label))
                                .into_any_element()
                        };
                        Some(
                            h_flex()
                                .h(row_height_rems(ROW_REMS))
                                .px_2()
                                .gap_2()
                                .items_center()
                                .when(pos > 0, |r| r.border_t_1().border_color(c.hairline))
                                .child(div().flex_1().min_w_0().child(leading))
                                .when(installed, |r| {
                                    r.child(Pill::tonal(
                                        t("ui.collections.state_present"),
                                        PillTone::Success,
                                    ))
                                })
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
        surface_box(cx)
            .id("coll-preview-box")
            .w_full()
            .h(list_h)
            .overflow_hidden()
            .child(list)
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

/// Dynamic viewport-bounded list height so 960x600, 1280x800, and 2560x1080
/// never clip the modal footer buttons.
fn preview_list_height(
    window: &Window,
    has_warning: bool,
    has_notes: bool,
    row_count: usize,
) -> gpui_kit::Pixels {
    let vis_h: f32 = visible_size(window).height.into();
    let rem_px: f32 = window.rem_size().into();
    let mut reserved = 310.0;
    if has_warning {
        reserved += 44.0;
    }
    if has_notes {
        reserved += 108.0;
    }
    let max_h = (vis_h - reserved).clamp(96.0, 260.0);
    let natural = (row_count.max(1) as f32) * ROW_REMS * rem_px;
    px(natural.min(max_h))
}

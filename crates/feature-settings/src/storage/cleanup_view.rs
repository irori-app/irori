//! Cleanup tab and per-category expandable rows for `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_services::storage::{Cleanup, CleanupKind, StorageReport};
use irori_ui::UiColors;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, Pill, PillTone, SectionCard, divided_stack, status_banner,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible, max_h_scroll};
use irori_ui::{backend, models};

use crate::widgets::{SegmentedOption, capsule_choice, info_tip_icon, plain_tooltip};

use super::model::*;
use super::{INITIAL_LISTED_ITEMS, StoragePanel};

impl StoragePanel {
    pub(super) fn render_cleanup_tab(
        &self,
        report: &StorageReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mut active: Vec<&Cleanup> = report
            .cleanups
            .iter()
            .filter(|cl| !cl.items.is_empty())
            .collect();
        irori_core::util::sort_by_key(&mut active, |cl| kind_meta(cl.kind).priority);
        let empty: Vec<&Cleanup> = report
            .cleanups
            .iter()
            .filter(|cl| cl.items.is_empty())
            .collect();
        let art_cache_active = active.iter().any(|cl| cl.kind == CleanupKind::ArtCache);
        let (chosen_bytes, chosen_count, total_offered) = self.cleanup_totals(report);
        let optional_bytes = total_offered.saturating_sub(chosen_bytes);
        let all_clear = active.is_empty();
        let (summary_title, summary_desc) = if all_clear {
            (
                t("settings.storage.cleanup.all_clear_title"),
                t("settings.storage.cleanup.all_clear_desc"),
            )
        } else if chosen_bytes > 0 {
            let chosen_str = items_text(chosen_count, chosen_bytes);
            let desc = if optional_bytes > 0 {
                t_args(
                    "settings.storage.cleanup.ready_desc_with_optional",
                    &[
                        ("chosen", &chosen_str),
                        ("optional", &format_bytes(optional_bytes)),
                    ],
                )
            } else {
                t_args(
                    "settings.storage.cleanup.ready_desc",
                    &[("chosen", &chosen_str)],
                )
            };
            (
                t_args(
                    "settings.storage.cleanup.ready_title",
                    &[("size", &format_bytes(chosen_bytes))],
                ),
                desc,
            )
        } else {
            (
                t_args(
                    "settings.storage.cleanup.optional_title",
                    &[("size", &format_bytes(total_offered))],
                ),
                t("settings.storage.cleanup.optional_desc"),
            )
        };
        let summary_card = h_flex()
            .w_full()
            .p_4()
            .gap_4()
            .justify_between()
            .items_center()
            .flex_wrap()
            .rounded(cx.theme().radius_lg)
            .bg(if all_clear {
                c.success.opacity(0.08)
            } else if chosen_bytes > 0 {
                c.primary.opacity(0.08)
            } else {
                c.secondary
            })
            .border_1()
            .border_color(if all_clear {
                c.success.opacity(0.32)
            } else if chosen_bytes > 0 {
                c.primary.opacity(0.35)
            } else {
                c.hairline
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .gap_0p5()
                    .child(div().text_base().font_semibold().child(summary_title))
                    .child(div().text_xs().text_color(c.muted).child(summary_desc)),
            )
            .when(!all_clear, |row| {
                let mut btn = CapsuleBtn::primary(
                    "storage-clean-all-selected",
                    if chosen_bytes > 0 {
                        t_args(
                            "settings.storage.cleanup.clean_selected",
                            &[("size", &format_bytes(chosen_bytes))],
                        )
                    } else {
                        t("settings.storage.cleanup.nothing_selected")
                    },
                );
                btn.size = Size::Medium;
                btn.icon = Some(IconName::BrushCleaning);
                btn.loading = self.cleaning && self.cleaning_kind.is_none();
                btn.disabled = chosen_bytes == 0 || self.cleaning;
                btn.on_click = Some(Box::new(
                    cx.listener(|this, _, w, cx| this.confirm_all_selected(w, cx)),
                ));
                row.child(btn)
            });

        let active_rows: Vec<AnyElement> = active
            .iter()
            .map(|cl| self.render_cleanup(cl, cx))
            .collect();
        let standalone_art_limit = (!art_cache_active).then(|| {
            card_box(cx)
                .child(div().px_4().py_3().child(self.render_art_cache_limit(cx)))
                .into_any_element()
        });
        let already_clean =
            (!all_clear && !empty.is_empty()).then(|| self.render_already_clean_line(&empty, cx));

        v_flex()
            .id("storage-tab-cleanup")
            .debug_selector(|| "storage-tab-cleanup".into())
            .w_full()
            .gap_3()
            .child(summary_card)
            .when(!active_rows.is_empty(), |v| {
                v.child(SectionCard::new().rows(active_rows))
            })
            .children(standalone_art_limit)
            .children(already_clean)
            .into_any_element()
    }

    fn render_art_cache_limit(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let current = models(cx).settings.read(cx).app.art_cache_limit;
        let options = ART_CACHE_LIMIT_OPTIONS
            .into_iter()
            .map(|limit_mb| SegmentedOption {
                id: ElementId::Name(format!("storage-art-limit-{limit_mb}").into()),
                debug_id: format!("storage-art-limit-{limit_mb}"),
                label: art_cache_limit_text(limit_mb),
                tooltip: None,
                selected: current == limit_mb,
                on_click: Box::new(cx.listener(move |_, _, _, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.art_cache_limit = limit_mb);
                    cx.notify();
                })),
            });
        h_flex()
            .w_full()
            .gap_x_3()
            .gap_y_1p5()
            .items_center()
            .flex_wrap()
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(c.fg)
                            .child(t("settings.field.art_cache_limit.label")),
                    )
                    .child(info_tip_icon(
                        "storage-art-cache-limit",
                        t("settings.field.art_cache_limit.tip"),
                        cx,
                    )),
            )
            .child(capsule_choice(options, false, cx))
            .into_any_element()
    }

    fn render_cleanup(&self, cleanup: &Cleanup, cx: &mut Context<Self>) -> AnyElement {
        let kind = cleanup.kind;
        let meta = kind_meta(kind);
        let kid = meta.id;
        let c = UiColors::of(cx);
        let primary_fg = legible(c.primary, &[c.secondary, c.bg], TEXT_CONTRAST, cx);
        let chosen = self.selection.items(cleanup);
        let chosen_bytes: u64 = chosen.iter().map(|i| i.bytes).sum();
        let total_items = cleanup.items.len();
        let all_chosen = chosen.len() == total_items;
        let check_saves = is_check_saves(kind);
        let expanded = self.expanded.contains(&kind);
        let cleaning = self.cleaning && self.cleaning_kind == Some(kind);
        let focused = self.highlighted_cleanup == Some(kind);
        let (safety_label, safety_tone) = meta.safety;
        let status_line: SharedString = if !chosen.is_empty() && !all_chosen {
            t_args(
                "settings.storage.chosen_partial",
                &[
                    ("selected", &chosen.len().to_string()),
                    ("total", &total_items.to_string()),
                    ("size", &format_bytes(chosen_bytes)),
                ],
            )
        } else {
            count_items_text(total_items)
        };
        let mut show_btn = CapsuleBtn::new(
            ElementId::Name(format!("storage-show-{kid}").into()),
            CapsuleBtnVariant::Ghost,
        );
        show_btn.icon = Some(if expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        });
        show_btn.label = Some(if expanded {
            t("settings.storage.hide_items")
        } else {
            t_args(
                "settings.storage.show_items_count",
                &[("count", &total_items.to_string())],
            )
        });
        show_btn.on_click = Some(Box::new(cx.listener(move |this, _, _, cx| {
            if !this.expanded.remove(&kind) {
                this.expanded.insert(kind);
            }
            cx.notify();
        })));

        let header = h_flex()
            .w_full()
            .gap_3()
            .items_start()
            .when(!check_saves, |row| {
                row.child(
                    div().pt_1p5().flex_shrink_0().child(
                        Checkbox::new(ElementId::Name(format!("storage-cat-check-{kid}").into()))
                            .checked(!chosen.is_empty())
                            .accessibility_label(meta.title.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(cl) = this.report.as_ref().and_then(|r| r.cleanup(kind))
                                {
                                    let select_all =
                                        this.selection.items(cl).len() < cl.items.len();
                                    this.selection.set_all(cl, select_all);
                                }
                                cx.notify();
                            })),
                    ),
                )
            })
            .child(
                h_flex()
                    .w_8()
                    .h_8()
                    .mt_0p5()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(if chosen_bytes > 0 {
                        c.primary.opacity(0.14)
                    } else {
                        c.muted_bg.opacity(0.75)
                    })
                    .child(
                        Icon::new(meta.icon)
                            .small()
                            .text_color(if chosen_bytes > 0 {
                                primary_fg
                            } else {
                                c.muted
                            }),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(div().text_sm().font_semibold().child(meta.title))
                            .child(Pill::tonal(safety_label, safety_tone)),
                    )
                    .child(div().text_xs().text_color(c.muted).child(meta.description))
                    .child(div().text_xs().text_color(c.muted).child(status_line))
                    .when(kind == CleanupKind::ArtCache, |col| {
                        col.child(div().mt_1p5().child(self.render_art_cache_limit(cx)))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(if chosen_bytes > 0 { c.fg } else { c.muted })
                            .child(format_bytes(cleanup.bytes())),
                    )
                    .child(show_btn)
                    .when(!chosen.is_empty(), |row| {
                        let mut clean_btn = CapsuleBtn::new(
                            ElementId::Name(format!("storage-clean-{kid}").into()),
                            CapsuleBtnVariant::Outline,
                        );
                        clean_btn.icon = Some(IconName::BrushCleaning);
                        clean_btn.label = Some(t("settings.storage.clean_up"));
                        clean_btn.loading = cleaning;
                        clean_btn.disabled = self.cleaning;
                        clean_btn.on_click = Some(Box::new(
                            cx.listener(move |this, _, w, cx| this.confirm(kind, w, cx)),
                        ));
                        row.child(clean_btn)
                    }),
            );

        let list = expanded.then(|| {
            let show_all = self.expanded_all.contains(&kind) || total_items <= INITIAL_LISTED_ITEMS;
            let visible_count = if show_all {
                total_items
            } else {
                total_items.min(INITIAL_LISTED_ITEMS)
            };
            let items: Vec<AnyElement> = cleanup
                .items
                .iter()
                .take(visible_count)
                .enumerate()
                .map(|(ix, item)| {
                    let path = item.path.clone();
                    let path_tip: SharedString = item.path.display().to_string().into();
                    h_flex()
                        .id(ElementId::Name(
                            format!("storage-item-row-{kid}-{ix}").into(),
                        ))
                        .w_full()
                        .gap_3()
                        .py_1p5()
                        .items_center()
                        .tooltip(move |w, cx| plain_tooltip(path_tip.clone(), w, cx))
                        .child(
                            div().flex_1().min_w_0().child(
                                Checkbox::new(ElementId::Name(
                                    format!("storage-item-{kid}-{ix}").into(),
                                ))
                                .checked(self.selection.is_chosen(kind, &item.path))
                                .label(item_label(item))
                                .on_click(cx.listener(
                                    move |this, checked: &bool, _, cx| {
                                        this.selection.set(kind, path.clone(), *checked);
                                        cx.notify();
                                    },
                                )),
                            ),
                        )
                        .when(item.reloads_library(kind), |h| {
                            h.child(Pill::tonal(
                                t("settings.storage.cleanup.tag_reloads_library"),
                                PillTone::Info,
                            ))
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .font_medium()
                                .text_color(c.muted)
                                .child(format_bytes(item.bytes)),
                        )
                        .into_any_element()
                })
                .collect();
            let stacked = divided_stack(items, cx);
            let list_rows: AnyElement = if show_all && total_items > INITIAL_LISTED_ITEMS {
                max_h_scroll(
                    ElementId::Name(format!("storage-items-scroll-{kid}").into()),
                    rems(18.),
                    div().w_full().child(stacked),
                )
                .into_any_element()
            } else {
                stacked
            };
            let list_header = if !check_saves && total_items > 1 {
                Some(
                    div()
                        .pb_1p5()
                        .border_b_1()
                        .border_color(c.hairline)
                        .child(
                            Checkbox::new(ElementId::Name(format!("storage-all-{kid}").into()))
                                .checked(all_chosen)
                                .label(t("settings.storage.choose_all"))
                                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                    if let Some(cl) =
                                        this.report.as_ref().and_then(|r| r.cleanup(kind))
                                    {
                                        this.selection.set_all(cl, *checked);
                                    }
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                )
            } else if check_saves && !chosen.is_empty() {
                let mut clear = CapsuleBtn::new(
                    ElementId::Name(format!("storage-clear-sel-{kid}").into()),
                    CapsuleBtnVariant::Ghost,
                );
                clear.size = Size::XSmall;
                clear.label = Some(t("settings.storage.clear_selection"));
                clear.on_click = Some(Box::new(cx.listener(move |this, _, _, cx| {
                    if let Some(cl) = this.report.as_ref().and_then(|r| r.cleanup(kind)) {
                        this.selection.set_all(cl, false);
                    }
                    cx.notify();
                })));
                Some(
                    h_flex()
                        .pb_1p5()
                        .border_b_1()
                        .border_color(c.hairline)
                        .justify_end()
                        .child(clear)
                        .into_any_element(),
                )
            } else {
                None
            };
            let expand_footer = (total_items > INITIAL_LISTED_ITEMS).then(|| {
                let mut btn = CapsuleBtn::new(
                    ElementId::Name(format!("storage-expand-all-{kid}").into()),
                    CapsuleBtnVariant::Ghost,
                );
                btn.size = Size::XSmall;
                btn.icon = Some(if show_all {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                });
                btn.label = Some(if show_all {
                    t("settings.storage.show_fewer")
                } else {
                    t_args(
                        "settings.storage.show_all_items",
                        &[("count", &total_items.to_string())],
                    )
                });
                btn.on_click = Some(Box::new(cx.listener(move |this, _, _, cx| {
                    if !this.expanded_all.remove(&kind) {
                        this.expanded_all.insert(kind);
                    }
                    cx.notify();
                })));
                div()
                    .pt_1p5()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(btn)
            });
            v_flex()
                .mt_1()
                .px_3()
                .py_2()
                .rounded(cx.theme().radius)
                .bg(c.bg.opacity(0.45))
                .border_1()
                .border_color(c.hairline)
                .children(list_header)
                .child(list_rows)
                .children(expand_footer)
        });

        let warning = (expanded || !chosen.is_empty())
            .then_some(meta.warning)
            .flatten()
            .map(|text| {
                status_banner(
                    ElementId::Name(format!("storage-warning-{kid}").into()),
                    IconName::TriangleAlert,
                    PillTone::Warning,
                    text,
                    None,
                    cx,
                )
            });

        v_flex()
            .id(ElementId::Name(format!("storage-row-{kid}").into()))
            .debug_selector(move || format!("storage-row-{kid}"))
            .w_full()
            .gap_2()
            .px_4()
            .py_3p5()
            .when(focused, |v| {
                v.bg(c.primary.opacity(0.06))
                    .border_l_2()
                    .border_color(c.primary)
            })
            .child(header)
            .children(warning)
            .children(list)
            .into_any_element()
    }

    fn render_already_clean_line(&self, empty: &[&Cleanup], cx: &Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let names = empty
            .iter()
            .map(|cl| kind_meta(cl.kind).title.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let text = if empty.len() == 1 {
            t_args(
                "settings.storage.cleanup.already_clean_line_one",
                &[("names", &names)],
            )
        } else {
            t_args(
                "settings.storage.cleanup.already_clean_line_other",
                &[("count", &empty.len().to_string()), ("names", &names)],
            )
        };
        h_flex()
            .w_full()
            .px_1()
            .gap_2()
            .items_center()
            .child(
                Icon::new(IconName::CircleCheck)
                    .xsmall()
                    .flex_shrink_0()
                    .text_color(c.success_fg),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(c.muted)
                    .child(text),
            )
            .into_any_element()
    }
}

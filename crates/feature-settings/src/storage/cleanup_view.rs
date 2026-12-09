//! Cleanup tab and per-category expandable cards for `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_services::storage::{Cleanup, CleanupKind, StorageReport};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, caption};
use irori_ui::{Route, models, navigate};

use super::model::*;
use super::{LISTED_ITEMS, StoragePanel};

impl StoragePanel {
    pub(super) fn render_cleanup_tab(
        &self,
        report: &StorageReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::of(cx);
        let mut active: Vec<&Cleanup> = report
            .cleanups
            .iter()
            .filter(|c| !c.items.is_empty())
            .collect();
        irori_core::util::sort_by_key(&mut active, |c| kind_priority(c.kind));
        let empty: Vec<&Cleanup> = report
            .cleanups
            .iter()
            .filter(|c| c.items.is_empty())
            .collect();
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
            .rounded(p.radius_lg)
            .bg(if all_clear {
                p.success.opacity(0.08)
            } else if chosen_bytes > 0 {
                p.primary.opacity(0.08)
            } else {
                p.secondary
            })
            .border_1()
            .border_color(if all_clear {
                p.success.opacity(0.32)
            } else if chosen_bytes > 0 {
                p.primary.opacity(0.35)
            } else {
                p.border
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .gap_0p5()
                    .child(div().text_base().font_semibold().child(summary_title))
                    .child(div().text_xs().text_color(p.muted_fg).child(summary_desc)),
            )
            .child(
                Button::new("storage-clean-all-selected")
                    .primary()
                    .icon(IconName::BrushCleaning)
                    .label(if chosen_bytes > 0 {
                        t_args(
                            "settings.storage.cleanup.clean_selected",
                            &[("size", &format_bytes(chosen_bytes))],
                        )
                    } else {
                        t("settings.storage.cleanup.nothing_selected")
                    })
                    .loading(self.cleaning && self.cleaning_kind.is_none())
                    .disabled(chosen_bytes == 0 || self.cleaning)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.confirm_all_selected(window, cx)),
                    ),
            );
        let active_rows: Vec<AnyElement> = active
            .iter()
            .enumerate()
            .map(|(ix, c)| {
                let row = self.render_cleanup(c, cx);
                div()
                    .when(ix > 0, |d| d.border_t_1().border_color(p.border))
                    .child(row)
                    .into_any_element()
            })
            .collect();
        let already_clean = (!empty.is_empty()).then(|| self.render_already_clean(&empty, cx));
        v_flex()
            .id("storage-tab-cleanup")
            .debug_selector(|| "storage-tab-cleanup".into())
            .w_full()
            .gap_3()
            .child(summary_card)
            .when(!active_rows.is_empty(), |v| {
                v.child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(caption(
                            t_args(
                                "settings.storage.cleanup.section_ready",
                                &[("count", &active.len().to_string())],
                            ),
                            cx,
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.muted_fg)
                                .child(format_bytes(total_offered)),
                        ),
                )
                .child(card_box(p).children(active_rows))
            })
            .children(already_clean)
            .into_any_element()
    }

    fn render_cleanup(&self, cleanup: &Cleanup, cx: &mut Context<Self>) -> AnyElement {
        let kind = cleanup.kind;
        let p = Palette::of(cx);
        let chosen = self.selection.items(cleanup);
        let chosen_bytes: u64 = chosen.iter().map(|i| i.bytes).sum();
        let expanded = self.expanded.contains(&kind);
        let cleaning = self.cleaning && self.cleaning_kind == Some(kind);
        let focused = self.highlighted_cleanup == Some(kind);
        let (safety_key, safety_tone) = kind_safety_badge(kind);
        let summary = t_args(
            "settings.storage.chosen",
            &[
                ("chosen", &items_text(chosen.len(), chosen_bytes)),
                ("offered", &format_bytes(cleanup.bytes())),
            ],
        );
        let art_limit_row = (kind == CleanupKind::ArtCache).then(|| {
            let limit = models(cx).settings.read(cx).app.art_cache_limit;
            h_flex()
                .mt_1p5()
                .px_2p5()
                .py_1p5()
                .gap_3()
                .justify_between()
                .items_center()
                .flex_wrap()
                .rounded(p.radius)
                .bg(p.bg.opacity(0.65))
                .border_1()
                .border_color(p.border)
                .child(div().text_xs().text_color(p.muted_fg).child(t_args(
                    "settings.storage.cleanup.art_limit_label",
                    &[("limit", &art_cache_limit_text(limit))],
                )))
                .child(
                    Button::new("storage-open-art-limit")
                        .ghost()
                        .xsmall()
                        .label(t("settings.storage.cleanup.change_in_advanced"))
                        .on_click(|_, _, cx| navigate(Route::Settings("advanced".into()), cx)),
                )
        });
        let header = h_flex()
            .w_full()
            .gap_3()
            .items_start()
            .child(
                h_flex()
                    .w_8()
                    .h_8()
                    .mt_0p5()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(p.radius)
                    .bg(if chosen_bytes > 0 {
                        p.primary.opacity(0.13)
                    } else {
                        p.bg
                    })
                    .border_1()
                    .border_color(if chosen_bytes > 0 {
                        p.primary.opacity(0.32)
                    } else {
                        p.border
                    })
                    .child(
                        Icon::new(kind_icon(kind))
                            .small()
                            .text_color(if chosen_bytes > 0 {
                                p.primary
                            } else {
                                p.muted_fg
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
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(kind_text(kind, "title")),
                            )
                            .child(pill_badge(t(safety_key), safety_tone, p))
                            .when(kind == CleanupKind::ArtCache, |h| {
                                h.child(pill_badge(
                                    t("settings.storage.cleanup.tag_reloads_library"),
                                    PillTone::Muted,
                                    p,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted_fg)
                            .child(kind_text(kind, "description")),
                    )
                    .child(div().text_xs().text_color(p.muted_fg).child(summary))
                    .children(art_limit_row),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        Button::new(ElementId::Name(
                            format!("storage-show-{}", kind_id(kind)).into(),
                        ))
                        .ghost()
                        .small()
                        .icon(if expanded {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .label(t(if expanded {
                            "settings.storage.hide_items"
                        } else {
                            "settings.storage.show_items"
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.expanded.remove(&kind) {
                                this.expanded.insert(kind);
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        Button::new(ElementId::Name(
                            format!("storage-clean-{}", kind_id(kind)).into(),
                        ))
                        .when(chosen_bytes > 0, |b| b.primary())
                        .when(chosen_bytes == 0, |b| b.outline())
                        .small()
                        .icon(IconName::BrushCleaning)
                        .label(t("settings.storage.clean_up"))
                        .loading(cleaning)
                        .disabled(chosen.is_empty() || self.cleaning)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.confirm(kind, window, cx)),
                        ),
                    ),
            );
        let list = expanded.then(|| {
            let all = chosen.len() == cleanup.items.len();
            let items = cleanup
                .items
                .iter()
                .take(LISTED_ITEMS)
                .enumerate()
                .map(|(ix, item)| {
                    let path = item.path.clone();
                    let reloads = item.reloads_library(kind);
                    h_flex()
                        .w_full()
                        .gap_3()
                        .px_2p5()
                        .py_1p5()
                        .rounded(p.radius)
                        .bg(p.secondary)
                        .border_1()
                        .border_color(p.border)
                        .items_center()
                        .child(
                            Checkbox::new(ElementId::Name(
                                format!("storage-item-{}-{ix}", kind_id(kind)).into(),
                            ))
                            .checked(self.selection.is_chosen(kind, &item.path))
                            .label(item_label(item))
                            .on_click(cx.listener(
                                move |this, checked: &bool, _, cx| {
                                    this.selection.set(kind, path.clone(), *checked);
                                    cx.notify();
                                },
                            )),
                        )
                        .when(reloads, |h| {
                            h.child(pill_badge(
                                t("settings.storage.cleanup.tag_reloads_library"),
                                PillTone::Info,
                                p,
                            ))
                        })
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .font_medium()
                                .text_color(p.muted_fg)
                                .child(format_bytes(item.bytes)),
                        )
                });
            let more = cleanup.items.len().saturating_sub(LISTED_ITEMS);
            v_flex()
                .gap_2()
                .mt_2()
                .p_3()
                .rounded(p.radius)
                .bg(p.bg.opacity(0.55))
                .border_1()
                .border_color(p.border)
                .when(cleanup.items.len() > 1, |v| {
                    v.child(
                        Checkbox::new(ElementId::Name(
                            format!("storage-all-{}", kind_id(kind)).into(),
                        ))
                        .checked(all)
                        .label(t("settings.storage.choose_all"))
                        .on_click(cx.listener(
                            move |this, checked: &bool, _, cx| {
                                if let Some(c) = this.report.as_ref().and_then(|r| r.cleanup(kind))
                                {
                                    this.selection.set_all(c, *checked);
                                }
                                cx.notify();
                            },
                        )),
                    )
                })
                .children(items)
                .when(more > 0, |v| {
                    v.child(div().text_xs().text_color(p.muted_fg).child(t_args(
                        "settings.storage.and_more",
                        &[("count", &more.to_string())],
                    )))
                })
        });
        let warning = matches!(
            kind,
            CleanupKind::OrphanPrefixes | CleanupKind::StrayFolders | CleanupKind::SteamLeftovers
        )
        .then(|| {
            Alert::warning(
                ElementId::Name(format!("storage-warning-{}", kind_id(kind)).into()),
                kind_text(kind, "warning"),
            )
        });
        v_flex()
            .id(ElementId::Name(
                format!("storage-row-{}", kind_id(kind)).into(),
            ))
            .debug_selector(move || format!("storage-row-{}", kind_id(kind)))
            .w_full()
            .gap_2()
            .px_4()
            .py_3p5()
            .when(focused, |v| {
                v.bg(p.primary.opacity(0.06))
                    .border_l_2()
                    .border_color(p.primary)
            })
            .child(header)
            .children(warning)
            .children(list)
            .into_any_element()
    }

    fn render_already_clean(&self, empty: &[&Cleanup], cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(cx);
        let label = count_text(
            empty.len(),
            "settings.storage.cleanup.already_clean_one",
            "settings.storage.cleanup.already_clean_other",
        );
        let header = h_flex()
            .id("storage-already-clean-toggle")
            .w_full()
            .px_4()
            .py_3()
            .justify_between()
            .items_center()
            .gap_2()
            .keyboard_focusable(cx)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.already_clean_open = !this.already_clean_open;
                cx.notify();
            }))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .small()
                            .text_color(p.success),
                    )
                    .child(div().text_sm().text_color(p.muted_fg).child(label)),
            )
            .child(
                Icon::new(if self.already_clean_open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .small()
                .text_color(p.muted_fg),
            );
        let body = self.already_clean_open.then(|| {
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_2()
                .p_3()
                .border_t_1()
                .border_color(p.border)
                .bg(p.bg.opacity(0.35))
                .children(empty.iter().map(|c| {
                    h_flex()
                        .flex_1()
                        .min_w(rems(18.))
                        .gap_2()
                        .items_start()
                        .p_2p5()
                        .rounded(p.radius)
                        .bg(p.secondary)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            Icon::new(kind_icon(c.kind))
                                .small()
                                .text_color(p.muted_fg)
                                .mt_0p5()
                                .flex_shrink_0(),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .child(kind_text(c.kind, "title")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.muted_fg)
                                        .child(kind_text(c.kind, "description")),
                                ),
                        )
                }))
        });
        card_box(p).child(header).children(body).into_any_element()
    }
}

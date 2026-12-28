//! Bulk selection dock, confirmation modal, progress banner, and dismissible
//! failure report UI for `Stores > Mods`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
    relative, rems,
};
use irori_core::GameId;
use irori_ui::components::{
    CAPSULE_RADIUS, CapsuleBtn, CapsuleBtnVariant, ModalShell, Pill, PillTone, clamped_modal_width,
    modal_title_with_icon,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{elevation_shadow, hairline_strong, icon_halo, surface_inset};
use irori_ui::theme::UiColors;

use crate::common::{cap_btn_xs, cap_icon_btn, row_between};

use super::super::bulk::{BulkPlan, ConfirmKind};
use super::super::selection::SkipReason;
use super::super::{ModStoreSection, ui};

const MODAL_PREVIEW_LIMIT: usize = 6;
const FAILURE_BANNER_NAMES_LIMIT: usize = 3;

pub(super) fn skip_reason_label(reason: SkipReason) -> SharedString {
    match reason {
        SkipReason::UpToDate => t("manage.mod_store.bulk.skip_up_to_date"),
        SkipReason::NexusBrowser => t("manage.mod_store.bulk.skip_nexus_browser"),
        SkipReason::WorkshopSubscribed => t("manage.mod_store.bulk.skip_subscribed"),
    }
}

fn confirm_title_and_cta(plan: &BulkPlan) -> (SharedString, SharedString) {
    let count = plan.items.len();
    let count_s = count.to_string();
    match plan.confirm_kind() {
        ConfirmKind::NewOnly => (
            t_args(
                "manage.mod_store.bulk.confirm_install_title",
                &[("count", &count_s)],
            ),
            t_args("manage.mod_store.bulk.install", &[("count", &count_s)]),
        ),
        ConfirmKind::UpdatesOnly => {
            let title = if count == 1 {
                t("manage.mod_store.bulk.confirm_update_title_one")
            } else {
                t_args(
                    "manage.mod_store.bulk.confirm_update_title_other",
                    &[("count", &count_s)],
                )
            };
            (
                title,
                t_args("manage.mod_store.bulk.update", &[("count", &count_s)]),
            )
        }
        ConfirmKind::Mixed => (
            t_args(
                "manage.mod_store.bulk.confirm_mixed_title",
                &[("count", &count_s)],
            ),
            t_args("manage.mod_store.bulk.install", &[("count", &count_s)]),
        ),
    }
}

pub(super) fn open_bulk_confirm_modal(
    sec: WeakEntity<ModStoreSection>,
    game_id: GameId,
    game_title: String,
    plan: BulkPlan,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, cta_label) = confirm_title_and_cta(&plan);
    let has_updates = plan.updates > 0;
    let (preview_rows, more_count) = plan.preview_entries(MODAL_PREVIEW_LIMIT);
    let desc = if has_updates {
        t("manage.mod_store.bulk.confirm_updates_note")
    } else {
        t_args(
            "manage.mod_store.bulk.confirm_new_desc",
            &[("game", game_title.as_str())],
        )
    };
    let width = clamped_modal_width(28.0, window);
    let items = plan.items;

    irori_ui::components::open_dialog(window, cx, move |dialog, _, cx| {
        let c = UiColors::of(cx);
        let title_el =
            modal_title_with_icon(IconName::Download, PillTone::Primary, title.clone(), cx);
        let cancel_btn = Button::new("mod-bulk-confirm-cancel")
            .ghost()
            .rounded(CAPSULE_RADIUS)
            .label(t("manage.mod_store.bulk.cancel"))
            .on_click(|_, window, cx| window.close_dialog(cx))
            .into_any_element();
        let (sec, game_id, game_title, items) = (
            sec.clone(),
            game_id.clone(),
            game_title.clone(),
            items.clone(),
        );
        let confirm_btn = Button::new("mod-bulk-confirm-ok")
            .primary()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Download)
            .label(cta_label.clone())
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let (sec, game_id, game_title, items) = (
                    sec.clone(),
                    game_id.clone(),
                    game_title.clone(),
                    items.clone(),
                );
                window.defer(cx, move |window, cx| {
                    if let Err(e) = sec.update(cx, |this, cx| {
                        this.start_bulk(game_id, game_title, items, window, cx);
                    }) {
                        tracing::debug!("mod store closed before bulk start: {e:#}");
                    }
                });
            })
            .into_any_element();

        let list_box = surface_inset(cx).w_full().p_3().child(
            v_flex()
                .w_full()
                .gap_1p5()
                .children(preview_rows.iter().map(|(name, is_upd)| {
                    row_between()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(c.fg)
                                .child(SharedString::from(name.clone())),
                        )
                        .when(*is_upd, |r| {
                            r.child(ui::tonal_badge(
                                t("manage.mod_store.update"),
                                c.info,
                                None,
                                cx,
                            ))
                        })
                }))
                .when(more_count > 0, |col| {
                    col.child(div().text_xs().text_color(c.muted).child(t_args(
                        "manage.mod_store.bulk.and_more",
                        &[("count", &more_count.to_string())],
                    )))
                }),
        );

        let body = v_flex()
            .w_full()
            .gap_3()
            .child(div().text_sm().text_color(c.muted).child(desc.clone()))
            .child(list_box)
            .into_any_element();

        dialog
            .title(title_el)
            .w(width)
            .child(ModalShell::new(body).footer_actions(vec![cancel_btn, confirm_btn]))
    });
}

impl ModStoreSection {
    pub(super) fn render_bulk_select_btn(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let selecting = self.selection.is_active();
        if !(selecting || self.can_bulk_select(cx)) {
            return None;
        }
        let label = if selecting {
            t("manage.mod_store.bulk.done")
        } else {
            t("manage.mod_store.bulk.select")
        };
        Some(if ui::window_rem_width(window) < 68.0 {
            cap_icon_btn(
                "mod-store-select",
                Size::XSmall,
                IconName::ListChecks,
                label,
                cx.listener(|this, _, _, cx| this.toggle_bulk_select_mode(cx)),
            )
            .into_any_element()
        } else {
            cap_btn_xs(
                "mod-store-select",
                CapsuleBtnVariant::Outline,
                Some(IconName::ListChecks),
                label,
                cx.listener(|this, _, _, cx| this.toggle_bulk_select_mode(cx)),
            )
            .into_any_element()
        })
    }

    pub(super) fn render_bulk_dock(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.selection.is_active() || self.bulk.is_some() {
            return None;
        }
        let cards = &self.cached_filtered_cards;
        let picked = self.selection.picked(cards);
        let count = picked.len();
        let nothing = count == 0;
        let all_selected = self.selection.all_eligible_selected(cards);
        let eligible = self.selection.eligible_count(cards);
        let only_updates = !nothing
            && picked
                .iter()
                .all(|c| c.installed_mod_id.is_some() && c.has_update);

        let c = UiColors::of(cx);
        let theme = cx.theme();
        let is_dark = theme.mode.is_dark();
        let glass_bg = theme.popover.opacity(if is_dark { 0.95 } else { 0.98 });
        let glass_border = hairline_strong(cx);
        let specular = gpui_kit::white().opacity(if is_dark { 0.08 } else { 0.6 });
        let mono_font = theme.mono_font_family.clone();

        let divider = || {
            div()
                .flex_shrink_0()
                .w(px(1.))
                .h(rems(1.1))
                .mx_0p5()
                .bg(c.hairline)
        };

        let status: SharedString = match count {
            0 => t("manage.mod_store.bulk.none"),
            1 => t("manage.mod_store.bulk.count_one"),
            n => t_args(
                "manage.mod_store.bulk.count_other",
                &[("count", &n.to_string())],
            ),
        };
        let status_el: AnyElement = if nothing {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .pl_2()
                .pr_1()
                .font_family(mono_font)
                .text_xs()
                .text_color(c.muted)
                .child(Icon::new(IconName::ListChecks).xsmall().text_color(c.muted))
                .child(status)
                .into_any_element()
        } else {
            Pill::tonal(status, PillTone::Primary)
                .mono()
                .into_any_element()
        };

        let select_toggle = if all_selected {
            cap_btn_xs(
                "mod-bulk-clear",
                CapsuleBtnVariant::Ghost,
                Some(IconName::X),
                t("manage.mod_store.bulk.clear"),
                cx.listener(|this, _, _, cx| this.clear_bulk_selection(cx)),
            )
        } else {
            CapsuleBtn {
                disabled: eligible == 0,
                ..cap_btn_xs(
                    "mod-bulk-select-all",
                    CapsuleBtnVariant::Ghost,
                    None,
                    t("manage.mod_store.bulk.select_all"),
                    cx.listener(|this, _, w, cx| this.select_all_eligible(w, cx)),
                )
            }
        };

        let cta_label = if only_updates {
            t_args(
                "manage.mod_store.bulk.update",
                &[("count", &count.to_string())],
            )
        } else {
            t_args(
                "manage.mod_store.bulk.install",
                &[("count", &count.to_string())],
            )
        };

        let install_btn = (!nothing).then(|| {
            cap_btn_xs(
                "mod-bulk-install",
                CapsuleBtnVariant::Primary,
                Some(IconName::Download),
                cta_label,
                cx.listener(|this, _, w, cx| this.request_bulk_install_from_selection(w, cx)),
            )
        });

        let done_btn = cap_btn_xs(
            "mod-bulk-done",
            CapsuleBtnVariant::Outline,
            None,
            t("manage.mod_store.bulk.done"),
            cx.listener(|this, _, _, cx| {
                this.selection.end();
                cx.notify();
            }),
        );

        Some(
            h_flex()
                .w_full()
                .flex_shrink_0()
                .justify_center()
                .pt_1()
                .pb_1()
                .child(
                    h_flex()
                        .id("mod-store-bulk-dock")
                        .debug_selector(|| "mod-store-bulk-dock".into())
                        .relative()
                        .overflow_hidden()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1p5()
                        .max_w_full()
                        .rounded_full()
                        .bg(glass_bg)
                        .text_color(theme.popover_foreground)
                        .border_1()
                        .border_color(glass_border)
                        .shadow(elevation_shadow(cx))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(px(1.))
                                .bg(specular),
                        )
                        .child(status_el)
                        .child(select_toggle)
                        .when_some(install_btn, |bar, btn| bar.child(divider()).child(btn))
                        .child(divider())
                        .child(done_btn),
                )
                .into_any_element(),
        )
    }

    pub(in super::super) fn render_bulk_progress_banner(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let queue = self.bulk.as_ref()?;
        let (step, total, current_name) = queue.progress();
        let stopping = queue.is_stopping();
        let name = current_name.unwrap_or_default();
        let label = if stopping {
            t_args("manage.mod_store.bulk.stopping_after", &[("name", name)])
        } else {
            t_args("manage.mod_store.bulk.installing", &[("name", name)])
        };
        let counter = format!("{step}/{total}");
        if self.bulk_folded {
            return Some(
                cap_btn_xs(
                    "show-bulk",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::ChevronDown),
                    format!("{label} · {counter}").into(),
                    cx.listener(|this, _, _, cx| {
                        this.bulk_folded = false;
                        cx.notify()
                    }),
                )
                .into_any_element(),
            );
        }
        let other_game = self.selected_game.as_ref() != Some(&queue.game);
        let c = UiColors::of(cx);
        let frac = queue.progress_fraction();

        let cancel_btn = CapsuleBtn {
            disabled: stopping,
            ..cap_btn_xs(
                "mod-bulk-cancel",
                CapsuleBtnVariant::Outline,
                None,
                if stopping {
                    t("manage.mod_store.bulk.stopping")
                } else {
                    t("manage.mod_store.bulk.cancel")
                },
                cx.listener(|this, _, w, cx| this.request_cancel_bulk(w, cx)),
            )
        };

        Some(
            v_flex()
                .id("mod-store-bulk-progress")
                .w_full()
                .flex_shrink_0()
                .gap_2()
                .px_3p5()
                .py_2p5()
                .rounded(cx.theme().radius_lg)
                .bg(c.primary.opacity(0.08))
                .border_1()
                .border_color(c.primary.opacity(0.32))
                .child(
                    row_between()
                        .gap_3()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .text_xs()
                                .font_medium()
                                .child(icon_halo(IconName::Download, c.primary, rems(1.45), cx))
                                .when(other_game, |row| {
                                    row.child(ui::tonal_badge(
                                        queue.game_title.clone(),
                                        c.primary,
                                        None,
                                        cx,
                                    ))
                                })
                                .child(div().flex_1().min_w_0().truncate().child(label)),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_2()
                                .child(ui::neutral_badge(counter, None, true, cx))
                                .child(cancel_btn)
                                .child(cap_icon_btn(
                                    "fold-bulk",
                                    Size::XSmall,
                                    IconName::ChevronUp,
                                    t("manage.mod_store.details_btn"),
                                    cx.listener(|this, _, _, cx| {
                                        this.bulk_folded = true;
                                        cx.notify()
                                    }),
                                )),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(rems(0.3))
                        .rounded_full()
                        .bg(c.muted_bg)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(relative(frac))
                                .bg(c.primary),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(in super::super) fn render_bulk_failure_banner(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let report = self.bulk_failures.as_ref()?;
        let count = report.failures.len();
        if count == 0 {
            return None;
        }
        let (mut names, more) = report.formatted_names(FAILURE_BANNER_NAMES_LIMIT);
        if more > 0 {
            let suffix = t_args(
                "manage.mod_store.bulk.and_more",
                &[("count", &more.to_string())],
            );
            names.push_str(", ");
            names.push_str(&suffix);
        }
        let headline = if count == 1 {
            t_args(
                "manage.mod_store.bulk.failures_banner_one",
                &[("names", names.as_str())],
            )
        } else {
            t_args(
                "manage.mod_store.bulk.failures_banner_other",
                &[("count", &count.to_string()), ("names", names.as_str())],
            )
        };
        let detail_tip: Option<SharedString> = report
            .first_error()
            .filter(|e| !e.trim().is_empty())
            .map(|e| SharedString::from(e.to_string()));
        let dismiss_btn = cap_icon_btn(
            "mod-bulk-failures-dismiss",
            Size::XSmall,
            IconName::X,
            t("manage.mod_store.cancel"),
            cx.listener(|this, _, _, cx| {
                this.bulk_failures = None;
                this.bulk_retry = None;
                cx.notify();
            }),
        )
        .into_any_element();

        let c = UiColors::of(cx);
        let banner = ui::status_banner(
            "mod-store-bulk-failures",
            IconName::TriangleAlert,
            c.danger,
            headline,
            Some(
                h_flex()
                    .gap_2()
                    .when(
                        self.bulk_retry
                            .as_ref()
                            .is_some_and(|(gid, _)| self.selected_game.as_ref() == Some(gid))
                            && !self.is_selected_running(cx),
                        |r| {
                            r.child(cap_btn_xs(
                                "retry-bulk",
                                CapsuleBtnVariant::Outline,
                                Some(IconName::Undo2),
                                t("manage.mod_store.workshop.retry"),
                                cx.listener(|this, _, w, cx| {
                                    if this.bulk.is_none()
                                        && let Some((game, items)) = this.bulk_retry.take()
                                    {
                                        let title = this
                                            .bulk_failures
                                            .as_ref()
                                            .map(|f| f.game_title.clone())
                                            .unwrap_or_default();
                                        this.start_bulk(game, title, items, w, cx);
                                    }
                                }),
                            ))
                        },
                    )
                    .child(dismiss_btn)
                    .into_any_element(),
            ),
            cx,
        );
        if let Some(tip) = detail_tip {
            return Some(
                div()
                    .id("mod-store-bulk-failures-tip")
                    .w_full()
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .child(banner)
                    .into_any_element(),
            );
        }
        Some(banner)
    }
}

//! Multi-select bulk removal for `Stores > Mods > Installed`: headless
//! selection state, `Select`/`Done` toggle, obsidian-glass bottom action dock,
//! dependency-aware confirmation modal, and sequential soft-removal execution.

use irori_services_mods::ModsServiceExt as _;
use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, WeakEntity, Window, div, px, rems,
};
use irori_core::GameId;
use irori_ui::components::{
    CAPSULE_RADIUS, CapsuleBtnVariant, ModalShell, PillTone, clamped_modal_width,
    modal_title_with_icon,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{elevation_shadow, hairline_strong, surface_inset};
use irori_ui::theme::UiColors;
use irori_ui::{backend, run};

use crate::common::{cap_btn, cap_btn_xs, notify_success, notify_warning};

use super::super::{ModStoreSection, ui};

const PREVIEW_LIMIT: usize = 6;

impl ModStoreSection {
    pub(super) fn can_select_installed(&self, cx: &App) -> bool {
        !self.is_selected_running(cx)
            && self.bulk.is_none()
            && !self.removing_installed_bulk
            && self
                .mods_view
                .as_ref()
                .is_some_and(|v| !v.list.mods.is_empty())
    }

    pub(super) fn toggle_installed_select_mode(&mut self, cx: &mut Context<Self>) {
        if self.installed_selection.is_active() {
            self.installed_selection.end();
        } else if self.can_select_installed(cx) {
            self.installed_selection.start();
        }
        cx.notify();
    }

    pub(super) fn handle_installed_row_select(
        &mut self,
        mod_id: &str,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.can_select_installed(cx) {
            return;
        }
        let ordered = self.visible_installed_ids(cx);
        let refs: Vec<&str> = ordered.iter().map(String::as_str).collect();
        if shift {
            self.installed_selection.extend_to(mod_id, &refs);
        } else {
            self.installed_selection.toggle(mod_id);
        }
        cx.notify();
    }

    pub(in super::super) fn select_all_installed(&mut self, cx: &mut Context<Self>) {
        if !self.can_select_installed(cx) {
            return;
        }
        let ordered = self.visible_installed_ids(cx);
        let refs: Vec<&str> = ordered.iter().map(String::as_str).collect();
        if !refs.is_empty() {
            self.installed_selection.select_all(&refs);
            cx.notify();
        }
    }

    fn picked_installed(&self) -> Vec<(String, String, bool)> {
        let Some(view) = &self.mods_view else {
            return Vec::new();
        };
        view.list
            .mods
            .iter()
            .filter(|e| self.installed_selection.contains(&e.id))
            .map(|e| (e.id.clone(), e.name.clone(), e.enabled))
            .collect()
    }

    pub(super) fn render_installed_select_btn(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let selecting = self.installed_selection.is_active();
        if !(selecting || self.can_select_installed(cx)) {
            return None;
        }
        let label = if selecting {
            t("manage.mod_store.bulk.done")
        } else {
            t("manage.mod_store.bulk.select")
        };
        let icon = if selecting {
            IconName::Check
        } else {
            IconName::ListChecks
        };
        let variant = if selecting {
            CapsuleBtnVariant::Primary
        } else {
            CapsuleBtnVariant::Outline
        };
        Some(
            div()
                .debug_selector(|| "mod-installed-select-toggle".into())
                .child(cap_btn(
                    "mod-installed-select",
                    variant,
                    Some(icon),
                    label,
                    cx.listener(|this, _, _, cx| this.toggle_installed_select_mode(cx)),
                ))
                .into_any_element(),
        )
    }

    pub(super) fn render_installed_bulk_dock(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.installed_selection.is_active() {
            return None;
        }
        let total = self.mods_view.as_ref().map_or(0, |v| v.list.mods.len());
        let count = self.installed_selection.len();
        let all_selected = total > 0 && count >= total;
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let dark = theme.is_dark();
        let glass_bg = theme.popover.opacity(if dark { 0.94 } else { 0.96 });
        let glass_border = hairline_strong(cx);
        let specular = if dark {
            theme.foreground.opacity(0.08)
        } else {
            theme.background.opacity(0.65)
        };
        let divider = || div().w(px(1.)).h(rems(1.0)).bg(c.hairline);

        let status_el = if count == 0 {
            div()
                .text_xs()
                .text_color(c.muted)
                .px_1p5()
                .child(t("manage.mod_store.bulk.none"))
                .into_any_element()
        } else {
            let count_label = if count == 1 {
                t("manage.mod_store.bulk.count_one")
            } else {
                t_args(
                    "manage.mod_store.bulk.count_other",
                    &[("count", &count.to_string())],
                )
            };
            ui::tonal_badge(count_label, c.danger, Some(IconName::Check), cx).into_any_element()
        };

        let select_toggle = if all_selected {
            cap_btn_xs(
                "mod-inst-bulk-clear",
                CapsuleBtnVariant::Ghost,
                None,
                t("manage.mod_store.bulk.clear"),
                cx.listener(|this, _, _, cx| {
                    this.installed_selection.clear();
                    cx.notify();
                }),
            )
        } else {
            cap_btn_xs(
                "mod-inst-bulk-all",
                CapsuleBtnVariant::Ghost,
                None,
                t("manage.mod_store.bulk.select_all"),
                cx.listener(|this, _, _, cx| this.select_all_installed(cx)),
            )
        };

        let enable_btn = (count > 0).then(|| {
            div()
                .debug_selector(|| "mod-inst-bulk-enable".into())
                .child(cap_btn_xs(
                    "mod-inst-bulk-enable",
                    CapsuleBtnVariant::Outline,
                    None,
                    t("manage.mod_store.bulk_remove.enable"),
                    cx.listener(|this, _, w, cx| this.apply_installed_bulk_enabled(true, w, cx)),
                ))
        });
        let disable_btn = (count > 0).then(|| {
            div()
                .debug_selector(|| "mod-inst-bulk-disable".into())
                .child(cap_btn_xs(
                    "mod-inst-bulk-disable",
                    CapsuleBtnVariant::Outline,
                    None,
                    t("manage.mod_store.bulk_remove.disable"),
                    cx.listener(|this, _, w, cx| this.apply_installed_bulk_enabled(false, w, cx)),
                ))
        });

        let remove_btn = (count > 0).then(|| {
            Button::new("mod-inst-bulk-remove")
                .debug_selector(|| "mod-inst-bulk-remove".into())
                .danger()
                .xsmall()
                .rounded_full()
                .icon(IconName::Trash)
                .loading(self.removing_installed_bulk)
                .label(if self.removing_installed_bulk {
                    t("manage.mod_store.bulk_remove.removing")
                } else {
                    t_args(
                        "manage.mod_store.bulk_remove.cta",
                        &[("count", &count.to_string())],
                    )
                })
                .on_click(cx.listener(|this, _, w, cx| {
                    this.request_bulk_remove_installed(w, cx);
                }))
        });

        let done_btn = cap_btn_xs(
            "mod-inst-bulk-done",
            CapsuleBtnVariant::Ghost,
            Some(IconName::X),
            t("manage.mod_store.bulk.done"),
            cx.listener(|this, _, _, cx| this.toggle_installed_select_mode(cx)),
        );

        Some(
            h_flex()
                .id("mod-installed-bulk-dock")
                .debug_selector(|| "mod-installed-bulk-dock".into())
                .w_full()
                .flex_shrink_0()
                .justify_center()
                .pt_2()
                .pb_1()
                .child(
                    h_flex()
                        .relative()
                        .flex_wrap()
                        .justify_center()
                        .overflow_hidden()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1p5()
                        .max_w_full()
                        .rounded_lg()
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
                        .when_some(enable_btn, |bar, btn| bar.child(divider()).child(btn))
                        .children(disable_btn)
                        .when_some(remove_btn, |bar, btn| bar.child(divider()).child(btn))
                        .child(divider())
                        .child(done_btn),
                )
                .into_any_element(),
        )
    }

    fn apply_installed_bulk_enabled(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.removing_installed_bulk || self.is_selected_running(cx) {
            return;
        }
        let Some(gid) = self.selected_game.clone() else {
            return;
        };
        let ids: Vec<String> = self
            .picked_installed()
            .into_iter()
            .filter(|(_, _, cur)| *cur != enabled)
            .map(|(id, _, _)| id)
            .collect();
        if ids.is_empty() {
            self.installed_selection.end();
            cx.notify();
            return;
        }
        self.removing_installed_bulk = true;
        self.installed_selection.end();
        cx.notify();
        let b = backend(cx);
        let count = ids.len();
        let task = run(cx, async move {
            for mod_id in ids {
                b.set_mod_enabled(&gid, &mod_id, enabled).await?;
            }
            Ok::<usize, anyhow::Error>(count)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.removing_installed_bulk = false;
                match res {
                    Ok(n) => {
                        let count = n.to_string();
                        let msg = if enabled {
                            t_args(
                                "manage.mod_store.bulk_remove.enabled_done",
                                &[("count", &count)],
                            )
                        } else {
                            t_args(
                                "manage.mod_store.bulk_remove.disabled_done",
                                &[("count", &count)],
                            )
                        };
                        notify_success(msg, w, cx);
                    }
                    Err(err) => ui::push_error_toast(&err, w, cx),
                }
                cx.notify();
            }) {
                tracing::debug!("mod store closed after bulk toggle: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn request_bulk_remove_installed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.removing_installed_bulk || self.is_selected_running(cx) {
            return;
        }
        let Some(game) = self.selected_game_info() else {
            return;
        };
        let picked: Vec<(String, String)> = self
            .picked_installed()
            .into_iter()
            .map(|(id, name, _)| (id, name))
            .collect();
        if picked.is_empty() {
            return;
        }
        let picked_names: HashSet<String> = picked.iter().map(|(_, n)| n.clone()).collect();
        let (b, gid, game_title) = (backend(cx), game.id(), game.title.clone());
        let ids: Vec<String> = picked.iter().map(|(id, _)| id.clone()).collect();
        let task = run(cx, async move {
            let mut dep_names = Vec::new();
            let mut seen = HashSet::new();
            for mid in &ids {
                {
                    let deps = b.mod_dependents(&gid, mid).await?;
                    for d in deps {
                        if !picked_names.contains(&d) && seen.insert(d.clone()) {
                            dep_names.push(d);
                        }
                    }
                }
            }
            Ok::<Vec<String>, anyhow::Error>(dep_names)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |s, w, cx| {
                if s.selected_game.as_ref() != Some(&game.id()) || s.is_selected_running(cx) {
                    return;
                }
                let Ok(external_deps) = result else {
                    notify_warning(t("manage.mod_store.dep_check_failed"), w, cx);
                    return;
                };
                open_bulk_remove_confirm_modal(
                    cx.entity().downgrade(),
                    game.id(),
                    game_title,
                    picked,
                    external_deps,
                    w,
                    cx,
                );
            }) {
                tracing::debug!("mod store closed before bulk remove modal: {e:#}");
            }
        })
        .detach();
    }

    fn execute_bulk_remove(
        &mut self,
        game_id: GameId,
        picked: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.removing_installed_bulk || picked.is_empty() || backend(cx).is_running(&game_id) {
            return;
        }
        self.removing_installed_bulk = true;
        self.installed_selection.end();
        cx.notify();
        let b = backend(cx);
        let task = run(cx, async move {
            let mut removed = 0usize;
            let mut failed = 0usize;
            let mut by_id = HashMap::with_capacity(picked.len());
            for (id, name) in picked {
                if b.is_running(&game_id) {
                    failed += 1;
                    continue;
                }
                match b.soft_remove_mod(&game_id, &id).await {
                    Ok(_) => {
                        removed += 1;
                        by_id.insert(id, name);
                    }
                    Err(e) => {
                        tracing::warn!("bulk remove mod '{name}' failed: {e:#}");
                        failed += 1;
                    }
                }
            }
            Ok::<(usize, usize), anyhow::Error>((removed, failed))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.removing_installed_bulk = false;
                match res {
                    Ok((removed, 0)) if removed > 0 => {
                        let msg = if removed == 1 {
                            t("manage.mod_store.bulk_remove.done_one")
                        } else {
                            t_args(
                                "manage.mod_store.bulk_remove.done_other",
                                &[("count", &removed.to_string())],
                            )
                        };
                        notify_success(msg, w, cx);
                    }
                    Ok((0, failed)) if failed > 0 => {
                        notify_warning(t("manage.mod_store.bulk_remove.failed_all"), w, cx);
                    }
                    Ok((removed, failed)) if failed > 0 => {
                        notify_warning(
                            t_args(
                                "manage.mod_store.bulk_remove.partial",
                                &[
                                    ("removed", &removed.to_string()),
                                    ("failed", &failed.to_string()),
                                ],
                            ),
                            w,
                            cx,
                        );
                    }
                    Ok(_) => {}
                    Err(err) => ui::push_error_toast(&err, w, cx),
                }
                this.load_installed(w, cx);
                this.load_configs(w, cx);
                cx.notify();
            }) {
                tracing::debug!("mod store closed during bulk remove: {e:#}");
            }
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn toggle_installed_select_for_test(&mut self, cx: &mut Context<Self>) {
        self.toggle_installed_select_mode(cx);
    }

    #[cfg(test)]
    pub(crate) fn select_installed_row_for_test(
        &mut self,
        mod_id: &str,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        self.handle_installed_row_select(mod_id, shift, cx);
    }

    #[cfg(test)]
    pub(crate) fn installed_selected_count_for_test(&self) -> usize {
        self.installed_selection.len()
    }

    #[cfg(test)]
    pub(crate) fn open_bulk_remove_modal_for_test(
        &mut self,
        external_deps: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.selected_game_info() else {
            return;
        };
        if self.mods_view.is_none() {
            return;
        }
        let picked: Vec<(String, String)> = self
            .picked_installed()
            .into_iter()
            .map(|(id, name, _)| (id, name))
            .collect();
        if picked.is_empty() {
            return;
        }
        open_bulk_remove_confirm_modal(
            cx.entity().downgrade(),
            game.id(),
            game.title.clone(),
            picked,
            external_deps,
            window,
            cx,
        );
    }
}

pub(super) fn open_bulk_remove_confirm_modal(
    sec: WeakEntity<ModStoreSection>,
    game_id: GameId,
    game_title: String,
    picked: Vec<(String, String)>,
    external_deps: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let count = picked.len();
    let count_s = count.to_string();
    let title = if count == 1 {
        t("manage.mod_store.bulk_remove.confirm_title_one")
    } else {
        t_args(
            "manage.mod_store.bulk_remove.confirm_title_other",
            &[("count", &count_s)],
        )
    };
    let cta_label = if count == 1 {
        t("manage.mod_store.bulk_remove.confirm_cta_one")
    } else {
        t_args(
            "manage.mod_store.bulk_remove.confirm_cta_other",
            &[("count", &count_s)],
        )
    };
    let desc = t_args(
        "manage.mod_store.bulk_remove.confirm_desc",
        &[("game", game_title.as_str())],
    );
    let preview: Vec<String> = picked
        .iter()
        .take(PREVIEW_LIMIT)
        .map(|(_, n)| n.clone())
        .collect();
    let more = count.saturating_sub(preview.len());
    let width = clamped_modal_width(28.0, window);

    irori_ui::components::open_dialog(window, cx, move |dialog, _, cx| {
        let c = UiColors::of(cx);
        let title_el = modal_title_with_icon(IconName::Trash, PillTone::Danger, title.clone(), cx);
        let cancel_btn = Button::new("mod-bulk-rm-cancel")
            .debug_selector(|| "mod-bulk-rm-cancel".into())
            .ghost()
            .rounded(CAPSULE_RADIUS)
            .label(t("manage.mod_store.bulk.cancel"))
            .on_click(|_, window, cx| window.close_dialog(cx))
            .into_any_element();
        let (sec, game_id, picked) = (sec.clone(), game_id.clone(), picked.clone());
        let confirm_btn = Button::new("mod-bulk-rm-ok")
            .debug_selector(|| "mod-bulk-rm-ok".into())
            .danger()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Trash)
            .label(cta_label.clone())
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let (sec, game_id, picked) = (sec.clone(), game_id.clone(), picked.clone());
                window.defer(cx, move |w, cx| {
                    if let Err(e) = sec.update(cx, |this, cx| {
                        if this.selected_game.as_ref() == Some(&game_id)
                            && !this.is_selected_running(cx)
                        {
                            this.execute_bulk_remove(game_id, picked, w, cx)
                        }
                    }) {
                        tracing::debug!("mod store closed before bulk remove start: {e:#}");
                    }
                });
            })
            .into_any_element();

        let dep_banner = (!external_deps.is_empty()).then(|| {
            let deps_text = external_deps.join(", ");
            ui::status_banner(
                "mod-bulk-rm-deps",
                IconName::TriangleAlert,
                c.warning,
                t_args(
                    "manage.mod_store.bulk_remove.dep_warn",
                    &[("deps", deps_text.as_str())],
                ),
                None,
                cx,
            )
        });

        let list_box = surface_inset(cx).w_full().p_3().child(
            v_flex()
                .w_full()
                .gap_1p5()
                .children(preview.iter().map(|name| {
                    div()
                        .w_full()
                        .truncate()
                        .text_xs()
                        .text_color(c.fg)
                        .child(SharedString::from(name.clone()))
                }))
                .when(more > 0, |col| {
                    col.child(div().text_xs().text_color(c.muted).child(t_args(
                        "manage.mod_store.bulk.and_more",
                        &[("count", &more.to_string())],
                    )))
                }),
        );

        let body = v_flex()
            .w_full()
            .gap_3()
            .child(div().text_sm().text_color(c.muted).child(desc.clone()))
            .children(dep_banner)
            .child(list_box)
            .into_any_element();

        dialog
            .title(title_el)
            .w(width)
            .child(ModalShell::new(body).footer_actions(vec![cancel_btn, confirm_btn]))
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use irori_services_mods::mod_batch::InstalledSelection;

    #[test]
    fn installed_selection_supports_toggle_shift_range_select_all_and_prune() {
        let ids = ["a", "b", "c", "d"];
        let mut sel = InstalledSelection::default();
        assert!(!sel.is_active());

        sel.toggle("a");
        assert!(sel.is_active());
        assert_eq!(sel.len(), 1);

        sel.extend_to("c", &ids);
        assert_eq!(sel.len(), 3);
        assert!(sel.contains("b"));
        assert!(!sel.contains("d"));

        sel.select_all(&ids);
        assert_eq!(sel.len(), 4);

        let keep: HashSet<&str> = ["a", "c"].into_iter().collect();
        sel.prune(&keep);
        assert_eq!(sel.len(), 2);
        assert_eq!(sel.selected_ids_in_order(&ids), vec!["a", "c"]);

        sel.end();
        assert!(!sel.is_active());
        assert!(sel.is_empty());
    }
}

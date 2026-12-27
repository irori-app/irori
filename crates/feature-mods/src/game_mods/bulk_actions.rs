//! Multi-select batch Enable, Disable, and Remove for `Game Page > Mods`,
//! sharing [`irori_services_mods::mod_batch::InstalledSelection`] with `Stores > Mods`.

use irori_services_mods::ModsServiceExt as _;
use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, WeakEntity, Window, div, px, rems,
};
use irori_core::GameId;
use irori_mods::ModEntry;
use irori_ui::backend;
use irori_ui::components::{
    CAPSULE_RADIUS, ModalShell, PillTone, clamped_modal_width, modal_title_with_icon,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{elevation_shadow, hairline_strong, surface_inset};
use irori_ui::theme::UiColors;

use super::helpers::{notify_error, notify_success};

use super::ModsPanel;

const PREVIEW_LIMIT: usize = 6;

impl ModsPanel {
    pub(super) fn prune_bulk_selection(&mut self) {
        let Some(ids) = self
            .view()
            .map(|v| v.list.mods.iter().map(|m| m.id.clone()).collect::<Vec<_>>())
        else {
            self.bulk_selection.clear();
            return;
        };
        let existing: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.bulk_selection.prune(&existing);
    }

    pub(super) fn handle_bulk_row_click(
        &mut self,
        id: &str,
        shift: bool,
        ctrl_or_meta: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.bulk_selection.is_active() && !ctrl_or_meta {
            return false;
        }
        let ordered: Vec<String> = self
            .view()
            .map(|v| v.list.mods.iter().map(|m| m.id.clone()).collect())
            .unwrap_or_default();
        let refs: Vec<&str> = ordered.iter().map(String::as_str).collect();
        if shift {
            self.bulk_selection.extend_to(id, &refs);
        } else {
            self.bulk_selection.toggle(id);
        }
        cx.notify();
        true
    }

    pub(super) fn render_bulk_select_button(
        &self,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let has_mods = self.view().is_some_and(|v| !v.list.mods.is_empty());
        if !has_mods && !self.bulk_selection.is_active() {
            return None;
        }
        let active = self.bulk_selection.is_active();
        let btn = Button::new("game-mods-bulk-toggle")
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(if active {
                IconName::Check
            } else {
                IconName::ListChecks
            })
            .label(if active {
                t("game.mods.bulk_done")
            } else {
                t("game.mods.bulk_select")
            })
            .disabled(locked)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_bulk_select_mode(cx)));
        Some(if active {
            btn.primary().into_any_element()
        } else {
            btn.outline().into_any_element()
        })
    }

    pub(super) fn toggle_bulk_select_mode(&mut self, cx: &mut Context<Self>) {
        if self.bulk_selection.is_active() {
            self.bulk_selection.end();
        } else {
            self.bulk_selection.start();
        }
        cx.notify();
    }

    pub(super) fn render_bulk_dock(
        &self,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.bulk_selection.is_active() {
            return None;
        }
        let entries = self.view().map(|v| v.list.mods.as_slice()).unwrap_or(&[]);
        let count = self.bulk_selection.len();
        let all_selected = !entries.is_empty() && count >= entries.len();
        let summary = if count == 0 {
            t("game.mods.bulk_none")
        } else if count == 1 {
            t("game.mods.bulk_count_one")
        } else {
            t_args(
                "game.mods.bulk_count_other",
                &[("count", &count.to_string())],
            )
        };

        let select_all_btn = Button::new("game-mods-bulk-all")
            .xsmall()
            .ghost()
            .rounded(CAPSULE_RADIUS)
            .label(t("game.mods.bulk_select_all"))
            .disabled(locked || entries.is_empty() || all_selected)
            .on_click(cx.listener(|this, _, _, cx| {
                let ids: Vec<String> = this
                    .view()
                    .map(|v| v.list.mods.iter().map(|m| m.id.clone()).collect())
                    .unwrap_or_default();
                let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
                this.bulk_selection.select_all(&refs);
                cx.notify();
            }));

        let clear_btn = (count > 0).then(|| {
            Button::new("game-mods-bulk-clear")
                .xsmall()
                .ghost()
                .rounded(CAPSULE_RADIUS)
                .label(t("game.mods.bulk_clear"))
                .disabled(locked)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.bulk_selection.clear();
                    cx.notify();
                }))
        });

        let enable_btn = Button::new("game-mods-bulk-enable")
            .xsmall()
            .outline()
            .rounded(CAPSULE_RADIUS)
            .label(t("game.mods.bulk_enable"))
            .disabled(locked || count == 0)
            .on_click(cx.listener(|this, _, w, cx| this.apply_bulk_enabled(true, w, cx)));

        let disable_btn = Button::new("game-mods-bulk-disable")
            .xsmall()
            .outline()
            .rounded(CAPSULE_RADIUS)
            .label(t("game.mods.bulk_disable"))
            .disabled(locked || count == 0)
            .on_click(cx.listener(|this, _, w, cx| this.apply_bulk_enabled(false, w, cx)));

        let remove_btn = Button::new("game-mods-bulk-remove")
            .xsmall()
            .danger()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Trash)
            .label(if count == 0 {
                t("game.mods.remove")
            } else {
                t_args(
                    "game.mods.bulk_remove_cta",
                    &[("count", &count.to_string())],
                )
            })
            .disabled(locked || count == 0)
            .on_click(cx.listener(|this, _, w, cx| this.request_bulk_remove(w, cx)));

        Some(
            h_flex()
                .id("game-mods-bulk-dock")
                .debug_selector(|| "game-mods-bulk-dock".into())
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().popover)
                .border_1()
                .border_color(hairline_strong(cx))
                .shadow(elevation_shadow(cx))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().child(summary))
                        .child(select_all_btn)
                        .children(clear_btn),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(enable_btn)
                        .child(disable_btn)
                        .child(remove_btn),
                )
                .into_any_element(),
        )
    }

    fn selected_entries(&self) -> Vec<ModEntry> {
        let Some(view) = self.view() else {
            return Vec::new();
        };
        let ordered: Vec<&str> = view.list.mods.iter().map(|m| m.id.as_str()).collect();
        let ids: HashSet<String> = self
            .bulk_selection
            .selected_ids_in_order(&ordered)
            .into_iter()
            .collect();
        view.list
            .mods
            .iter()
            .filter(|m| ids.contains(&m.id))
            .cloned()
            .collect()
    }

    fn apply_bulk_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.running(cx) || self.is_busy() {
            return;
        }
        let targets: Vec<String> = self
            .selected_entries()
            .into_iter()
            .filter(|m| m.enabled != enabled)
            .map(|m| m.id)
            .collect();
        if targets.is_empty() {
            self.bulk_selection.end();
            cx.notify();
            return;
        }
        let b = backend(cx);
        let gid = self.id.clone();
        let count = targets.len();
        let task = irori_ui::run(cx, async move {
            for mod_id in targets {
                b.set_mod_enabled(&gid, &mod_id, enabled).await?;
            }
            Ok::<usize, anyhow::Error>(count)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ok = this.update_in(cx, |this, w, cx| {
                match res {
                    Ok(n) => {
                        this.bulk_selection.end();
                        let key = if enabled {
                            "game.mods.bulk_enabled_done"
                        } else {
                            "game.mods.bulk_disabled_done"
                        };
                        notify_success(t_args(key, &[("count", &n.to_string())]), w, cx);
                    }
                    Err(e) => notify_error(t("game.mods.change_failed"), &e, w, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn request_bulk_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running(cx) || self.is_busy() {
            return;
        }
        let entries = self.selected_entries();
        if entries.is_empty() {
            return;
        }
        let gid = self.id.clone();
        let b = backend(cx);
        let selected_names: HashSet<String> = entries
            .iter()
            .map(|e| e.name.to_ascii_lowercase())
            .collect();
        let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
        let task = irori_ui::run(cx, async move {
            let mut external_deps: HashMap<String, Vec<String>> = HashMap::new();
            for mod_id in &ids {
                if let Ok(deps) = b.mod_dependents(&gid, mod_id).await {
                    let ext: Vec<String> = deps
                        .into_iter()
                        .filter(|d| !selected_names.contains(&d.to_ascii_lowercase()))
                        .collect();
                    if !ext.is_empty() {
                        external_deps.insert(mod_id.clone(), ext);
                    }
                }
            }
            Ok::<_, anyhow::Error>(external_deps)
        });
        let panel = cx.entity().downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let deps = task.await.unwrap_or_default();
            let _ok = cx.update(|w, cx| {
                open_game_bulk_remove_modal(entries, deps, panel, w, cx);
            });
        })
        .detach();
    }

    fn execute_bulk_remove(
        &mut self,
        gid: GameId,
        ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() {
            return;
        }
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let mut removed = 0usize;
            let mut failures: Vec<String> = Vec::new();
            for mod_id in ids {
                match b.soft_remove_mod(&gid, &mod_id).await {
                    Ok(_) => removed += 1,
                    Err(e) => failures.push(format!("{mod_id}: {e:#}")),
                }
            }
            Ok::<(usize, Vec<String>), anyhow::Error>((removed, failures))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ok = this.update_in(cx, |this, w, cx| {
                this.bulk_selection.end();
                match res {
                    Ok((removed, failures)) if failures.is_empty() && removed > 0 => {
                        notify_success(
                            t_args(
                                "game.mods.bulk_removed_done",
                                &[("count", &removed.to_string())],
                            ),
                            w,
                            cx,
                        );
                    }
                    Ok((removed, failures)) => {
                        let failed = failures.len();
                        notify_error(
                            t_args(
                                "game.mods.bulk_removed_partial",
                                &[
                                    ("removed", &removed.to_string()),
                                    ("failed", &failed.to_string()),
                                ],
                            ),
                            &anyhow::anyhow!("{}", failures.join("; ")),
                            w,
                            cx,
                        );
                    }
                    Err(e) => notify_error(t("game.mods.change_failed"), &e, w, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn open_game_bulk_remove_modal(
    entries: Vec<ModEntry>,
    external_deps: HashMap<String, Vec<String>>,
    panel: WeakEntity<ModsPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let count = entries.len();
    let title: SharedString = if count == 1 {
        t("game.mods.bulk_remove_title_one")
    } else {
        t_args(
            "game.mods.bulk_remove_title_other",
            &[("count", &count.to_string())],
        )
    };
    let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
    let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
    let mut dep_names: Vec<String> = external_deps.into_values().flatten().collect();
    dep_names.sort();
    dep_names.dedup();
    let width = clamped_modal_width(30.0, window);
    irori_ui::components::open_dialog(window, cx, move |dialog, _w, cx| {
        let c = UiColors::of(cx);
        let title_el = modal_title_with_icon(IconName::Trash, PillTone::Danger, title.clone(), cx);
        let mut list = v_flex().gap_1().p_2().rounded(px(8.0));
        for name in names.iter().take(PREVIEW_LIMIT) {
            list = list.child(div().text_xs().truncate().child(name.clone()));
        }
        if names.len() > PREVIEW_LIMIT {
            list = list.child(div().text_xs().text_color(c.muted).child(t_args(
                "game.mods.bulk_remove_more",
                &[("count", &(names.len() - PREVIEW_LIMIT).to_string())],
            )));
        }
        let dep_warning = (!dep_names.is_empty()).then(|| {
            div().text_xs().text_color(c.warning).child(t_args(
                "game.mods.bulk_remove_deps_warning",
                &[("deps", &dep_names.join(", "))],
            ))
        });
        let body = v_flex()
            .gap_2p5()
            .child(
                div()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("game.mods.bulk_remove_body")),
            )
            .children(dep_warning)
            .child(surface_inset(cx).max_h(rems(10.0)).child(list));
        let panel_ok = panel.clone();
        let ids_ok = ids.clone();
        let cancel_btn = Button::new("game-bulk-remove-cancel")
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(t("game.common.cancel"))
            .on_click(|_, w, cx| w.close_dialog(cx))
            .into_any_element();
        let confirm_btn = Button::new("game-bulk-remove-confirm")
            .danger()
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(t_args(
                "game.mods.bulk_remove_cta",
                &[("count", &count.to_string())],
            ))
            .on_click(move |_, w, cx| {
                w.close_dialog(cx);
                let _ok = panel_ok.update(cx, |this, cx| {
                    let gid = this.id.clone();
                    this.execute_bulk_remove(gid, ids_ok.clone(), w, cx);
                });
            })
            .into_any_element();
        dialog.title(title_el).w(width).child(
            ModalShell::new(body.into_any_element()).footer_actions(vec![cancel_btn, confirm_btn]),
        )
    });
}

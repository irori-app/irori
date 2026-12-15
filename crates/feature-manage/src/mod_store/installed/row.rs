//! Per-mod installed row renderer, expandable per-file conflict list, and
//! dependency-removal confirmation dialog for `mod_store/installed.rs`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, div, rems,
};
use irori_services::{ModsView, StoreModEntry, StoreModSource};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo, surface_inset};
use irori_ui::{backend, run};

use crate::common::info_tip;

use super::super::{ModStoreSection, ModStoreSubView, ui};
use super::drag::DraggedInstalledMod;

pub(super) fn open_dep_remove_dialog(
    sec: WeakEntity<ModStoreSection>,
    mod_id: String,
    mod_name: String,
    deps: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let dep_list = deps.join(", ");
    window.open_dialog(cx, move |d, _, cx| {
        let theme = cx.theme();
        let sec = sec.clone();
        let mid = mod_id.clone();
        d.title(t_args(
            "manage.mod_store.dep_warn_title",
            &[("name", mod_name.as_str())],
        ))
        .child(
            v_flex()
                .gap_3p5()
                .child(
                    h_flex()
                        .items_start()
                        .gap_3()
                        .child(icon_halo(
                            IconName::TriangleAlert,
                            theme.danger,
                            rems(2.0),
                            cx,
                        ))
                        .child(
                            surface_inset(cx)
                                .flex_1()
                                .min_w_0()
                                .p_3()
                                .text_sm()
                                .text_color(theme.foreground)
                                .child(t_args(
                                    "manage.mod_store.dep_warn_body",
                                    &[("deps", dep_list.as_str())],
                                )),
                        ),
                )
                .child(
                    DialogFooter::new()
                        .child(
                            Button::new("mod-dep-cancel")
                                .outline()
                                .rounded_full()
                                .label(t("manage.mod_store.cancel"))
                                .on_click(|_, w, cx| w.close_dialog(cx)),
                        )
                        .child(
                            Button::new("mod-dep-remove")
                                .danger()
                                .rounded_full()
                                .icon(IconName::Trash)
                                .label(t("manage.mod_store.remove_anyway"))
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    let _ = sec.update(cx, |s, cx| {
                                        s.perform_soft_remove(mid.clone(), w, cx);
                                    });
                                }),
                        ),
                )
                .into_any_element(),
        )
    });
}

impl ModStoreSection {
    pub(super) fn render_installed_row(
        &self,
        ix: usize,
        total: usize,
        all_ids: &[String],
        entry: &StoreModEntry,
        view: &ModsView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let hairline = hairline_color(cx);
        let warning = theme.warning;
        let info = theme.info;
        let muted = theme.muted_foreground;
        let running = self.is_selected_running(cx);
        let mod_id = entry.id.clone();
        let mod_name = entry.name.clone();
        let mod_conflicts = view.conflicts.by_mod.get(&entry.id);
        let conflict_count = mod_conflicts.map_or(0, |c| c.loses_to.len() + c.wins_over.len());
        let excluded_list = view
            .list
            .disabled_files
            .get(&entry.id)
            .cloned()
            .unwrap_or_default();
        let update_info = self.updates.get(&entry.id).cloned();
        let mod_config = self
            .config_file_for_mod(&entry.name)
            .map(|f| (f.path.clone(), f.label.clone()));

        let id_toggle = mod_id.clone();
        let id_up = mod_id.clone();
        let id_down = mod_id.clone();
        let id_files = mod_id.clone();
        let id_remove = mod_id.clone();
        let ids_up = all_ids.to_vec();
        let ids_down = all_ids.to_vec();
        let dragged = DraggedInstalledMod {
            id: mod_id.clone(),
            name: SharedString::from(mod_name.clone()),
        };
        let ids = all_ids.to_vec();
        let id_drop = mod_id.clone();
        let files_expanded = self.expanded_conflict_mod.as_deref() == Some(entry.id.as_str());

        let mut card = v_flex()
            .id(ElementId::Name(format!("mod-row-{mod_id}").into()))
            .w_full()
            .px_4()
            .py_3()
            .gap_2p5()
            .when(ix > 0, |r| r.border_t_1().border_color(hairline))
            .when(!running, |r| {
                r.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                    .drag_over::<DraggedInstalledMod>(|style, _, _, cx| {
                        style.bg(cx.theme().drop_target)
                    })
                    .on_drop(cx.listener(move |this, d: &DraggedInstalledMod, w, cx| {
                        this.drop_installed_mod(&ids, &d.id, &id_drop, w, cx);
                    }))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_3()
                            .child(Icon::new(IconName::GripVertical).small().text_color(muted))
                            .child(
                                Switch::new(ElementId::Name(format!("mod-en-{ix}").into()))
                                    .checked(entry.enabled)
                                    .disabled(running)
                                    .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                        let Some(gid) = this.selected_game.clone() else {
                                            return;
                                        };
                                        let b = backend(cx).clone();
                                        let mid = id_toggle.clone();
                                        let on = *checked;
                                        let task = run(cx, async move {
                                            b.set_mod_enabled(&gid, &mid, on).await
                                        });
                                        cx.spawn_in(w, async move |this, cx| {
                                            if task.await.is_ok() {
                                                let _ = this.update_in(cx, |this, w, cx| {
                                                    this.load_installed(w, cx);
                                                    this.load_configs(w, cx);
                                                });
                                            }
                                        })
                                        .detach();
                                    })),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(entry.name.clone()),
                                            )
                                            .when_some(entry.version.clone(), |r, v| {
                                                r.child(ui::neutral_badge(v, None, true, cx))
                                            })
                                            .child(ui::neutral_badge(
                                                source_tag(&entry.source),
                                                None,
                                                false,
                                                cx,
                                            ))
                                            .when(conflict_count > 0, |r| {
                                                r.child(ui::tonal_badge(
                                                    t_args(
                                                        "manage.mod_store.conflicts_badge",
                                                        &[("count", &conflict_count.to_string())],
                                                    ),
                                                    warning,
                                                    Some(IconName::TriangleAlert),
                                                    cx,
                                                ))
                                            })
                                            .when_some(update_info, |r, u| {
                                                r.child(ui::tonal_badge(
                                                    t_args(
                                                        "manage.mod_store.update_badge",
                                                        &[("version", u.latest_version.as_str())],
                                                    ),
                                                    info,
                                                    Some(IconName::Download),
                                                    cx,
                                                ))
                                            }),
                                    )
                                    .child(div().text_xs().text_color(muted).child(t_args(
                                        "manage.mod_store.files_summary",
                                        &[
                                            ("files", &entry.files.to_string()),
                                            ("excluded", &excluded_list.len().to_string()),
                                        ],
                                    ))),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(mod_config, |row, (cfg_path, cfg_label)| {
                                row.child(
                                    Button::new(ElementId::Name(format!("mod-cfg-{ix}").into()))
                                        .outline()
                                        .xsmall()
                                        .rounded_full()
                                        .icon(IconName::SlidersHorizontal)
                                        .label(t("manage.mod_store.config_btn"))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.sub_view = ModStoreSubView::Config;
                                            this.open_config_file(
                                                cfg_path.clone(),
                                                cfg_label.clone(),
                                                w,
                                                cx,
                                            );
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new(ElementId::Name(format!("mod-files-{ix}").into()))
                                    .when(files_expanded, |b| b.outline())
                                    .when(!files_expanded, |b| b.ghost())
                                    .xsmall()
                                    .rounded_full()
                                    .icon(IconName::File)
                                    .label(t("manage.mod_store.files_btn"))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.toggle_conflict_files(id_files.clone(), w, cx);
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("mod-up-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .rounded_full()
                                    .icon(IconName::ChevronUp)
                                    .tooltip(t("manage.mod_store.move_up"))
                                    .accessibility_label(t("manage.mod_store.move_up"))
                                    .disabled(running || ix == 0)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let Some(gid) = this.selected_game.clone() else {
                                            return;
                                        };
                                        let mut order = ids_up.clone();
                                        if let Some(pos) = order.iter().position(|x| x == &id_up)
                                            && pos > 0
                                        {
                                            order.swap(pos, pos - 1);
                                            let b = backend(cx).clone();
                                            let task = run(cx, async move {
                                                b.reorder_mods(&gid, order).await
                                            });
                                            cx.spawn_in(w, async move |this, cx| {
                                                if task.await.is_ok() {
                                                    let _ = this.update_in(cx, |this, w, cx| {
                                                        this.load_installed(w, cx);
                                                    });
                                                }
                                            })
                                            .detach();
                                        }
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("mod-down-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .rounded_full()
                                    .icon(IconName::ChevronDown)
                                    .tooltip(t("manage.mod_store.move_down"))
                                    .accessibility_label(t("manage.mod_store.move_down"))
                                    .disabled(running || ix + 1 >= total)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let Some(gid) = this.selected_game.clone() else {
                                            return;
                                        };
                                        let mut order = ids_down.clone();
                                        if let Some(pos) = order.iter().position(|x| x == &id_down)
                                            && pos + 1 < order.len()
                                        {
                                            order.swap(pos, pos + 1);
                                            let b = backend(cx).clone();
                                            let task = run(cx, async move {
                                                b.reorder_mods(&gid, order).await
                                            });
                                            cx.spawn_in(w, async move |this, cx| {
                                                if task.await.is_ok() {
                                                    let _ = this.update_in(cx, |this, w, cx| {
                                                        this.load_installed(w, cx);
                                                    });
                                                }
                                            })
                                            .detach();
                                        }
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("mod-rm-{ix}").into()))
                                    .ghost()
                                    .danger()
                                    .xsmall()
                                    .rounded_full()
                                    .icon(IconName::Trash)
                                    .tooltip(t("manage.mod_store.remove"))
                                    .accessibility_label(t("manage.mod_store.remove"))
                                    .disabled(running)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.request_remove_mod(
                                            id_remove.clone(),
                                            mod_name.clone(),
                                            w,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            );

        if files_expanded {
            let file_rows = self
                .expanded_mod_files
                .iter()
                .take(40)
                .enumerate()
                .map(|(fi, rel)| {
                    let norm = rel.replace('\\', "/").to_ascii_lowercase();
                    let is_included = !excluded_list.iter().any(|e| e == &norm);
                    let rel_clone = rel.clone();
                    let mid = entry.id.clone();
                    h_flex().w_full().items_center().gap_2().child(
                        Checkbox::new(ElementId::Name(format!("mod-file-{ix}-{fi}").into()))
                            .checked(is_included)
                            .disabled(running)
                            .label(SharedString::from(rel.clone()))
                            .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                let Some(gid) = this.selected_game.clone() else {
                                    return;
                                };
                                let b = backend(cx).clone();
                                let mid = mid.clone();
                                let rel_p = rel_clone.clone();
                                let excluded = !*checked;
                                let task = run(cx, async move {
                                    b.set_mod_file_excluded(&gid, mid, rel_p, excluded).await
                                });
                                cx.spawn_in(w, async move |this, cx| {
                                    if task.await.is_ok() {
                                        let _ = this.update_in(cx, |this, w, cx| {
                                            this.load_installed(w, cx);
                                        });
                                    }
                                })
                                .detach();
                            })),
                    )
                });
            card = card.child(
                surface_inset(cx).w_full().p_3().child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(muted)
                                        .child(t("manage.mod_store.files_btn")),
                                )
                                .child(info_tip(
                                    format!("mod-files-exclude-{ix}"),
                                    t("manage.mod_store.files_exclude_hint"),
                                    cx,
                                )),
                        )
                        .children(file_rows),
                ),
            );
        }

        card.into_any_element()
    }
}

fn source_tag(source: &StoreModSource) -> &'static str {
    match source {
        StoreModSource::Archive { .. } => "Local",
        StoreModSource::Thunderstore { .. } => "Thunderstore",
        StoreModSource::Nexus { .. } => "Nexus Mods",
        StoreModSource::GameBanana { .. } => "GameBanana",
        StoreModSource::SteamWorkshop { .. } => "Steam Workshop",
    }
}

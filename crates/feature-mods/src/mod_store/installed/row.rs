//! Per-mod installed row renderer, expandable per-file conflict list, and
//! dependency-removal confirmation dialog for `mod_store/installed.rs`.

use irori_services_mods::ModsServiceExt as _;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, div,
};
use irori_services_mods::ModsView;
use irori_services_mods::{ModConfigFileSummary, StoreModEntry, StoreModSource};
use irori_ui::backend;
use irori_ui::components::{ConfirmModalSpec, open_confirm_modal};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_strong, surface_inset};
use irori_ui::theme::UiColors;
use irori_ui::tooltip::info_tip;

use crate::common::{cap_icon_btn, heading_xs, muted_xs, row_between, title_sm};

use super::super::{ModStoreSection, ui};
use super::drag::DraggedInstalledMod;

pub(super) struct InstalledRowCtx<'a> {
    pub ix: usize,
    pub total: usize,
    pub running: bool,
    pub entry: &'a StoreModEntry,
    pub view: &'a ModsView,
    pub mod_config_file: Option<&'a ModConfigFileSummary>,
}

pub(in crate::mod_store) fn open_dep_remove_dialog(
    sec: WeakEntity<ModStoreSection>,
    origin: Option<irori_core::GameId>,
    mod_id: String,
    mod_name: String,
    deps: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let dep_list = deps.join(", ");
    let spec = ConfirmModalSpec::new(
        "mod-dep",
        IconName::TriangleAlert,
        t_args(
            "manage.mod_store.dep_warn_title",
            &[("name", mod_name.as_str())],
        ),
        t_args(
            "manage.mod_store.dep_warn_body",
            &[("deps", dep_list.as_str())],
        ),
        t("manage.mod_store.cancel"),
        t("manage.mod_store.remove_anyway"),
    )
    .danger(true)
    .width_rems(30.0);
    open_confirm_modal(
        spec,
        Rc::new(move |w, cx| {
            let _ = sec.update(cx, |s, cx| {
                if let Some(gid) = &origin {
                    s.perform_soft_remove(mod_id.clone(), gid, w, cx)
                }
            });
        }),
        window,
        cx,
    );
}

impl ModStoreSection {
    fn open_installed_detail(&mut self, mod_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_premium = self.nexus_user.as_ref().is_some_and(|u| u.is_premium);
        let Some(mut card) = self
            .mods_view
            .as_ref()
            .and_then(|v| v.list.mods.iter().find(|m| m.id == mod_id))
            .and_then(|e| backend(cx).store_card_from_installed(e, is_premium))
        else {
            return;
        };
        if let Some(u) = self.updates.get(mod_id) {
            card.version = Some(u.latest_version.clone());
            card.has_update = true;
        }
        self.open_detail_page(card, window, cx);
    }

    fn render_installed_row_leading(
        &self,
        row: &InstalledRowCtx<'_>,
        can_drag: bool,
        selecting: bool,
        is_selected: bool,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Switch) {
        let c = UiColors::of(cx);
        let id_cb = row.entry.id.clone();
        let id_toggle = row.entry.id.clone();
        let lead = if selecting {
            Checkbox::new(ElementId::Name(format!("mod-sel-{}", row.ix).into()))
                .checked(is_selected)
                .disabled(row.running)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.handle_installed_row_select(&id_cb, false, cx);
                }))
                .into_any_element()
        } else {
            div()
                .flex_shrink_0()
                .when(!can_drag, |d| d.opacity(0.4))
                .child(
                    Icon::new(IconName::GripVertical)
                        .small()
                        .text_color(c.muted),
                )
                .into_any_element()
        };
        let switch = Switch::new(ElementId::Name(format!("mod-en-{}", row.ix).into()))
            .checked(row.entry.enabled)
            .disabled(row.running)
            .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                this.set_mod_enabled(id_toggle.clone(), *checked, true, w, cx);
            }));
        (lead, switch)
    }

    fn render_row_files_btn(
        &self,
        ix: usize,
        mod_id: String,
        files_expanded: bool,
        border_strong: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        Button::new(ElementId::Name(format!("mod-files-{ix}").into()))
            .outline()
            .border_1()
            .border_color(if files_expanded {
                c.info.opacity(0.55)
            } else {
                border_strong
            })
            .xsmall()
            .rounded_full()
            .icon(IconName::File)
            .label(t("manage.mod_store.files_btn"))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.toggle_conflict_files(mod_id.clone(), w, cx);
            }))
            .into_any_element()
    }

    pub(super) fn render_installed_row(
        &self,
        row: InstalledRowCtx<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selecting = self.installed_selection.is_active();
        let is_selected = selecting && self.installed_selection.contains(&row.entry.id);
        let can_drag = !row.running && !selecting && row.total > 1;
        let (lead, toggle) =
            self.render_installed_row_leading(&row, can_drag, selecting, is_selected, cx);
        let InstalledRowCtx {
            ix,
            total,
            running,
            entry,
            view,
            mod_config_file,
        } = row;
        let c = UiColors::of(cx);
        let border_strong = hairline_strong(cx);
        let (mod_id, mod_name) = (entry.id.clone(), entry.name.clone());
        let conflict_count = view
            .conflicts
            .by_mod
            .get(&entry.id)
            .map_or(0, |k| k.loses_to.len() + k.wins_over.len());
        let excluded_list: &[String] = view
            .list
            .disabled_files
            .get(&entry.id)
            .map_or(&[], Vec::as_slice);
        let update_info = self.updates.get(&entry.id).cloned();
        let mod_config = mod_config_file.map(|f| (f.path.clone(), f.label.clone()));
        let has_detail = !matches!(
            entry.source,
            StoreModSource::Archive { .. } | StoreModSource::ToolOutput { .. }
        );
        let more = self.group_ui.more.as_ref() == Some(&mod_id);
        let has_config = mod_config.is_some();
        let update = update_info.is_some() && has_detail;

        let files_expanded = self.expanded_conflict_mod.as_deref() == Some(entry.id.as_str());
        let outline_xsm = |id: ElementId, label, border| {
            Button::new(id)
                .outline()
                .border_1()
                .border_color(border)
                .xsmall()
                .rounded_full()
                .label(label)
        };

        let mut card = v_flex()
            .id(ElementId::Name(format!("mod-row-{mod_id}").into()))
            .w_full()
            .px_4()
            .py_3()
            .gap_2p5()
            .when(is_selected, |r| r.bg(c.danger.opacity(0.08)))
            .when(
                can_drag
                    && !self.group_ui.grouped
                    && !self.group_ui.filtered()
                    && self.installed_search.read(cx).value().is_empty(),
                |r| {
                    r.drag_over::<DraggedInstalledMod>(|style, _, _, cx| {
                        style.bg(cx.theme().drop_target)
                    })
                    .on_drop(cx.listener(
                        move |this, d: &DraggedInstalledMod, w, cx| {
                            this.move_installed_mod(&d.id, ix, w, cx);
                        },
                    ))
                },
            )
            .child(
                row_between()
                    .id(ElementId::Name(format!("mod-row-hdr-{mod_id}").into()))
                    .gap_4()
                    .when(selecting, |r| r.cursor_pointer())
                    .on_click(cx.listener({
                        let id_click = mod_id.clone();
                        move |this, ev: &gpui_kit::ClickEvent, _, cx| {
                            let mods = ev.modifiers();
                            if this.installed_selection.is_active()
                                || mods.secondary()
                                || mods.shift
                            {
                                this.handle_installed_row_select(&id_click, mods.shift, cx);
                            }
                        }
                    }))
                    .when(can_drag, |r| {
                        let dragged = DraggedInstalledMod::new(mod_id.clone(), mod_name.clone());
                        r.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_3()
                            .child(muted_xs(format!("#{}", ix + 1), cx))
                            .child(lead)
                            .child({
                                let id = mod_id.clone();
                                cap_icon_btn(
                                    ElementId::Name(format!("mod-expand-{ix}").into()),
                                    Size::Small,
                                    if more {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    },
                                    t("manage.mod_store.details_btn"),
                                    cx.listener(move |this, _, _, cx| {
                                        this.group_ui.more = (!more).then(|| id.clone());
                                        cx.notify()
                                    }),
                                )
                            })
                            .child(mod_icon(entry, conflict_count, cx))
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .child(title_sm(entry.name.clone()))
                                            .when(conflict_count > 0, |r| {
                                                r.child(ui::tonal_badge(
                                                    t_args(
                                                        "manage.mod_store.conflicts_badge",
                                                        &[("count", &conflict_count.to_string())],
                                                    ),
                                                    c.warning,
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
                                                    c.info,
                                                    Some(IconName::Download),
                                                    cx,
                                                ))
                                            }),
                                    )
                                    .child(muted_xs(mod_metadata(entry), cx).truncate())
                                    .when(more && excluded_list.is_empty(), |col| {
                                        col.child(muted_xs(
                                            format!(
                                                "{} · {}",
                                                t("manage.mod_store.files_btn"),
                                                entry.files
                                            ),
                                            cx,
                                        ))
                                    })
                                    .when(!excluded_list.is_empty(), |col| {
                                        col.child(muted_xs(
                                            t_args(
                                                "manage.mod_store.files_summary",
                                                &[
                                                    ("files", &entry.files.to_string()),
                                                    ("excluded", &excluded_list.len().to_string()),
                                                ],
                                            ),
                                            cx,
                                        ))
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .when_some(
                                mod_config.filter(|_| more || (conflict_count == 0 && !update)),
                                |row, (cfg_path, cfg_label)| {
                                    row.child(
                                        outline_xsm(
                                            ElementId::Name(format!("mod-cfg-{ix}").into()),
                                            t("manage.mod_store.config_btn"),
                                            border_strong,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, w, cx| {
                                                this.editor.side = true;
                                                this.open_config_file(
                                                    cfg_path.clone(),
                                                    cfg_label.clone(),
                                                    w,
                                                    cx,
                                                );
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                },
                            )
                            .when(
                                has_detail
                                    && (more || conflict_count == 0 && (update || !has_config)),
                                |row| {
                                    let id_details = mod_id.clone();
                                    row.child(
                                        outline_xsm(
                                            ElementId::Name(format!("mod-details-{ix}").into()),
                                            t("manage.mod_store.details_btn"),
                                            border_strong,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, w, cx| {
                                                this.open_installed_detail(&id_details, w, cx);
                                            }),
                                        ),
                                    )
                                },
                            )
                            .when(conflict_count > 0 && !more, |row| {
                                row.child(self.render_row_files_btn(
                                    ix,
                                    mod_id.clone(),
                                    files_expanded,
                                    border_strong,
                                    cx,
                                ))
                            })
                            .child(toggle)
                            .child(self.row_actions(ix, total, entry, has_detail, running, cx)),
                    ),
            );
        if files_expanded {
            card = card.child(self.file_panel(ix, entry, excluded_list, running, cx));
        }
        card.into_any_element()
    }
}

fn mod_icon(entry: &StoreModEntry, conflict_count: usize, cx: &App) -> gpui_kit::Div {
    let c = UiColors::of(cx);
    irori_ui::surface::icon_halo(
        match entry.source {
            StoreModSource::Archive { .. } => IconName::Package,
            StoreModSource::ToolOutput { .. } => IconName::Wrench,
            _ => IconName::Puzzle,
        },
        if conflict_count > 0 {
            c.warning
        } else if entry.enabled {
            c.primary
        } else {
            c.muted
        },
        gpui_kit::rems(2.),
        cx,
    )
}

fn mod_metadata(entry: &StoreModEntry) -> String {
    [
        entry.version.as_deref(),
        entry.author.as_deref(),
        Some(source_tag(&entry.source)),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

fn source_tag(source: &StoreModSource) -> &'static str {
    match source {
        StoreModSource::Archive { .. } => "Local",
        StoreModSource::Thunderstore { .. } => "Thunderstore",
        StoreModSource::Nexus { .. } => "Nexus Mods",
        StoreModSource::GameBanana { .. } => "GameBanana",
        StoreModSource::SteamWorkshop { .. } => "Steam Workshop",
        StoreModSource::ToolOutput { .. } => "Tool Output",
    }
}

impl ModStoreSection {
    fn file_panel(
        &self,
        ix: usize,
        entry: &StoreModEntry,
        excluded_list: &[String],
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let file_rows = self
            .expanded_mod_files
            .iter()
            .take(self.visible_files)
            .enumerate()
            .map(|(fi, rel)| {
                let norm = rel.replace('\\', "/").to_ascii_lowercase();
                let is_included = !excluded_list.iter().any(|e| e == &norm);
                let (rel_clone, mid) = (rel.clone(), entry.id.clone());
                h_flex().w_full().items_center().gap_2().child(
                    Checkbox::new(ElementId::Name(format!("mod-file-{ix}-{fi}").into()))
                        .checked(is_included)
                        .disabled(running)
                        .label(SharedString::from(rel.clone()))
                        .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                            let (mid, rel_p, excluded) =
                                (mid.clone(), rel_clone.clone(), !*checked);
                            this.spawn_game_op(
                                move |b, gid| async move {
                                    b.set_mod_file_excluded(&gid, mid, rel_p, excluded).await
                                },
                                |this, res, w, cx| {
                                    if res.is_ok() {
                                        this.load_installed(w, cx);
                                    }
                                },
                                w,
                                cx,
                            );
                        })),
                )
            });
        let panel = div().w_full().child(
            surface_inset(cx).w_full().p_3().child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(heading_xs(t("manage.mod_store.files_btn"), cx))
                            .child(info_tip(
                                format!("mod-files-exclude-{ix}"),
                                t("manage.mod_store.files_exclude_hint"),
                                cx,
                            )),
                    )
                    .children(file_rows)
                    .when(self.expanded_mod_files.len() > self.visible_files, |col| {
                        col.child(
                            Button::new("more-mod-files")
                                .xsmall()
                                .label(t("manage.mod_store.load_more"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.visible_files += 40;
                                    cx.notify()
                                })),
                        )
                    }),
            ),
        );
        panel.into_any_element()
    }
}

impl ModStoreSection {
    pub(super) fn requirement_button(scope: &str, id: String, cx: &mut Context<Self>) -> Button {
        Button::new(ElementId::Name(format!("requirements-{scope}-{id}").into()))
            .outline()
            .xsmall()
            .rounded_full()
            .label(t("manage.mod_store.groups.requirements"))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open_installed_detail(&id, w, cx);
                if let Some(detail) = &mut this.detail_page {
                    detail.tab = super::super::detail_page::ModDetailTab::Dependencies;
                }
            }))
    }
}

impl ModStoreSection {
    fn row_actions(
        &self,
        ix: usize,
        total: usize,
        entry: &StoreModEntry,
        detail: bool,
        running: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sec = cx.entity().downgrade();
        let game = self.selected_game.clone();
        let id = entry.id.clone();
        let name = entry.name.clone();
        let root = entry.deploy_to_root;
        let grouped = self.group_ui.grouped;
        Button::new(ElementId::Name(format!("mod-options-{ix}").into()))
            .ghost()
            .small()
            .rounded_full()
            .icon(IconName::EllipsisVertical)
            .tooltip(t("manage.mod_store.more_actions"))
            .dropdown_menu(move |mut menu, _, _| {
                let item = |label, icon, disabled, action: RowAction| {
                    let (sec, id, name, game) =
                        (sec.clone(), id.clone(), name.clone(), game.clone());
                    let item = if matches!(action, RowAction::Remove) {
                        irori_ui::style::danger_menu_item(label, icon, disabled)
                    } else {
                        PopupMenuItem::new(label)
                            .icon(Icon::new(icon))
                            .disabled(disabled)
                    };
                    item.on_click(move |_, w, cx| {
                        if let Err(err) = sec.update(cx, |s, cx| {
                            if s.selected_game != game {
                                return;
                            }
                            match action {
                                RowAction::Files => s.toggle_conflict_files(id.clone(), w, cx),
                                RowAction::Requirements => {
                                    s.open_installed_detail(&id, w, cx);
                                    if let Some(d) = &mut s.detail_page {
                                        d.tab =
                                            super::super::detail_page::ModDetailTab::Dependencies;
                                    }
                                }
                                _ if s.is_selected_running(cx) => {}
                                RowAction::Group => s.move_panel(vec![id.clone()], cx),
                                RowAction::Root => {
                                    s.set_installed_deploy_to_root(id.clone(), !root, w, cx)
                                }
                                RowAction::Move(to) => s.move_installed_mod(&id, to, w, cx),
                                RowAction::Remove => {
                                    s.request_remove_mod(id.clone(), name.clone(), w, cx)
                                }
                            }
                        }) {
                            tracing::debug!(?err, "Mods closed before action");
                        }
                    })
                };
                menu = menu.item(item(
                    t("manage.mod_store.files_btn"),
                    IconName::File,
                    false,
                    RowAction::Files,
                ));
                if detail {
                    menu = menu.item(item(
                        t("manage.mod_store.groups.requirements"),
                        IconName::Layers,
                        false,
                        RowAction::Requirements,
                    ));
                }
                menu = menu.separator().item(item(
                    t("manage.mod_store.groups.move_to"),
                    IconName::Folder,
                    running,
                    RowAction::Group,
                ));
                if !grouped {
                    menu = menu
                        .item(item(
                            t("manage.mod_store.move_up"),
                            IconName::ChevronUp,
                            running || ix == 0,
                            RowAction::Move(ix.saturating_sub(1)),
                        ))
                        .item(item(
                            t("manage.mod_store.move_down"),
                            IconName::ChevronDown,
                            running || ix + 1 >= total,
                            RowAction::Move(ix + 1),
                        ));
                }
                menu.item(item(
                    if root {
                        t("manage.mod_store.deploy.root_on")
                    } else {
                        t("manage.mod_store.deploy.root_off")
                    },
                    IconName::Folder,
                    running,
                    RowAction::Root,
                ))
                .separator()
                .item(item(
                    t("manage.mod_store.remove"),
                    IconName::Trash,
                    running,
                    RowAction::Remove,
                ))
            })
    }
}
#[derive(Clone, Copy)]
enum RowAction {
    Files,
    Requirements,
    Group,
    Root,
    Move(usize),
    Remove,
}

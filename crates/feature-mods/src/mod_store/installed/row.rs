//! Per-mod installed row renderer, expandable per-file conflict list, and
//! dependency-removal confirmation dialog for `mod_store/installed.rs`.

use irori_services_mods::ModsServiceExt as _;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, div,
};
use irori_services_mods::ModsView;
use irori_services_mods::{ModConfigFileSummary, StoreModEntry, StoreModSource};
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, ConfirmModalSpec, open_confirm_modal};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_strong, surface_inset};
use irori_ui::theme::UiColors;
use irori_ui::tooltip::info_tip;

use crate::common::{cap_icon_btn, heading_xs, muted_xs, row_between, title_sm};

use super::super::{ModStoreSection, ModStoreSubView, ui};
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
            let _ = sec.update(cx, |s, cx| s.perform_soft_remove(mod_id.clone(), w, cx));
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
    ) -> AnyElement {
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
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_3()
            .child(lead)
            .child(switch)
            .into_any_element()
    }

    fn render_row_root_btn(
        &self,
        ix: usize,
        mod_id: String,
        is_root: bool,
        running: bool,
        border_strong: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Button::new(ElementId::Name(format!("mod-root-{ix}").into()))
            .outline()
            .border_1()
            .border_color(if is_root {
                cx.theme().primary.opacity(0.55)
            } else {
                border_strong
            })
            .xsmall()
            .rounded_full()
            .label(if is_root {
                t("manage.mod_store.deploy.root_on")
            } else {
                t("manage.mod_store.deploy.root_off")
            })
            .disabled(running)
            .on_click(cx.listener(move |this, _, w, cx| {
                this.set_installed_deploy_to_root(mod_id.clone(), !is_root, w, cx);
            }))
            .into_any_element()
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
        let lead = self.render_installed_row_leading(&row, can_drag, selecting, is_selected, cx);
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
        let is_root = entry.deploy_to_root;
        let files_expanded = self.expanded_conflict_mod.as_deref() == Some(entry.id.as_str());
        let move_btn = |dir: &'static str,
                        icon: IconName,
                        tip: SharedString,
                        target: usize,
                        disabled: bool,
                        cx: &mut Context<Self>| {
            let id = mod_id.clone();
            CapsuleBtn {
                disabled,
                ..cap_icon_btn(
                    ElementId::Name(format!("mod-{dir}-{ix}").into()),
                    Size::XSmall,
                    icon,
                    tip,
                    cx.listener(move |this, _, w, cx| {
                        this.move_installed_mod(&id, target, w, cx);
                    }),
                )
            }
        };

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
            .when(can_drag, |r| {
                r.drag_over::<DraggedInstalledMod>(|style, _, _, cx| {
                    style.bg(cx.theme().drop_target)
                })
                .on_drop(cx.listener(
                    move |this, d: &DraggedInstalledMod, w, cx| {
                        this.move_installed_mod(&d.id, ix, w, cx);
                    },
                ))
            })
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
                            .child(lead)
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
                                    .child(muted_xs(
                                        t_args(
                                            "manage.mod_store.files_summary",
                                            &[
                                                ("files", &entry.files.to_string()),
                                                ("excluded", &excluded_list.len().to_string()),
                                            ],
                                        ),
                                        cx,
                                    )),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .when_some(mod_config, |row, (cfg_path, cfg_label)| {
                                row.child(
                                    outline_xsm(
                                        ElementId::Name(format!("mod-cfg-{ix}").into()),
                                        t("manage.mod_store.config_btn"),
                                        border_strong,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, w, cx| {
                                            this.sub_view = ModStoreSubView::Config;
                                            this.open_config_file(
                                                cfg_path.clone(),
                                                cfg_label.clone(),
                                                w,
                                                cx,
                                            );
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .when(has_detail, |row| {
                                let id_details = mod_id.clone();
                                row.child(
                                    outline_xsm(
                                        ElementId::Name(format!("mod-details-{ix}").into()),
                                        t("manage.mod_store.details_btn"),
                                        border_strong,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, w, cx| {
                                            this.open_installed_detail(&id_details, w, cx);
                                        },
                                    )),
                                )
                            })
                            .child(self.render_row_root_btn(
                                ix,
                                mod_id.clone(),
                                is_root,
                                running,
                                border_strong,
                                cx,
                            ))
                            .child(self.render_row_files_btn(
                                ix,
                                mod_id.clone(),
                                files_expanded,
                                border_strong,
                                cx,
                            ))
                            .child(move_btn(
                                "up",
                                IconName::ChevronUp,
                                t("manage.mod_store.move_up"),
                                ix.saturating_sub(1),
                                running || ix == 0,
                                cx,
                            ))
                            .child(move_btn(
                                "down",
                                IconName::ChevronDown,
                                t("manage.mod_store.move_down"),
                                ix + 1,
                                running || ix + 1 >= total,
                                cx,
                            ))
                            .child({
                                let id_remove = mod_id.clone();
                                Button::new(ElementId::Name(format!("mod-rm-{ix}").into()))
                                    .xsmall()
                                    .rounded_full()
                                    .custom(
                                        ButtonCustomVariant::new(cx)
                                            .color(c.danger.opacity(0.08))
                                            .foreground(c.danger)
                                            .hover(c.danger.opacity(0.18))
                                            .active(c.danger.opacity(0.26)),
                                    )
                                    .border_1()
                                    .border_color(c.danger.opacity(0.42))
                                    .label(t("manage.mod_store.remove"))
                                    .disabled(running)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.request_remove_mod(
                                            id_remove.clone(),
                                            mod_name.clone(),
                                            w,
                                            cx,
                                        );
                                    }))
                            }),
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
            card = card.child(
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
        StoreModSource::ToolOutput { .. } => "Tool Output",
    }
}

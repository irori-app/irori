//! Two projections of the same list. Group drag targets never call reorder.
use super::drag::DraggedInstalledMod;
use super::*;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::StyledExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{ElementId, SharedString};
use irori_mods::{ModList, groups::Edit};
use irori_services_mods::ModsView;
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct GroupUi {
    pub(super) grouped: bool,
    filter: ModFilter,
    pub(super) more: Option<String>,
    folded: HashSet<String>,
    panel: Option<Panel>,
    busy: bool,
    requirements: bool,
}
#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum ModFilter {
    #[default]
    All,
    Enabled,
    Disabled,
    Update,
    Conflict,
}
impl ModFilter {
    fn label(self) -> SharedString {
        match self {
            Self::All => t("manage.mod_store.category_all"),
            Self::Enabled => t("manage.mod_store.detail.enabled"),
            Self::Disabled => t("manage.mod_store.picker.disabled"),
            Self::Update => t("manage.mod_store.picker.updates"),
            Self::Conflict => t("manage.mod_store.picker.conflicts"),
        }
    }
}
impl GroupUi {
    pub(super) fn filtered(&self) -> bool {
        self.filter != ModFilter::All
    }
}

enum Panel {
    Name(Option<String>, Option<String>, Vec<String>),
    Move(Vec<String>),
    Actions(String),
    Review(Edit),
}
fn eid(id: String) -> ElementId {
    ElementId::Name(id.into())
}
fn names(list: &ModList, ids: &[String]) -> String {
    ids.iter()
        .filter_map(|id| list.get(id))
        .map(|m| m.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
impl ModStoreSection {
    fn save_group(&mut self, edit: Edit, w: &mut Window, cx: &mut Context<Self>) {
        if self.group_ui.busy || !self.can_select_installed(cx) {
            return;
        }
        let Some(view) = &self.mods_view else { return };
        let expected = view.list.clone();
        let game = self.selected_game.clone();
        self.group_ui.busy = true;
        cx.notify();
        self.spawn_game_op(
            move |b, id| async move { b.edit_mod_groups(&id, expected, edit).await },
            move |this, result, w, cx| {
                if this.selected_game != game {
                    return;
                }
                this.group_ui.busy = false;
                match result {
                    Ok(()) => {
                        this.group_ui.panel = None;
                        this.installed_selection.end();
                        this.group_ui.grouped = true;
                        this.load_configs(w, cx);
                    }
                    Err(e) => ui::push_error_toast(&e, w, cx),
                }
                this.load_installed(w, cx);
                cx.notify();
            },
            w,
            cx,
        )
    }
    fn name_group(
        &mut self,
        rename: Option<String>,
        parent: Option<String>,
        ids: Vec<String>,
        initial: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.group_input
            .update(cx, |input, cx| input.set_value(initial, w, cx));
        self.group_ui.panel = Some(Panel::Name(rename, parent, ids));
        cx.notify();
    }
    pub(super) fn move_panel(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.group_ui.panel = Some(Panel::Move(ids));
        cx.notify();
    }
    fn group_ids(&self, list: &ModList) -> Vec<String> {
        list.mods
            .iter()
            .filter(|m| self.installed_selection.contains(&m.id))
            .map(|m| m.id.clone())
            .collect()
    }
    fn status_filter(&self, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
        let current = self.group_ui.filter;
        let entity = cx.entity().downgrade();
        crate::common::tonal_secondary_btn(
            "mods-status-filter",
            IconName::List,
            current.label(),
            0.75,
            cx,
        )
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            for filter in [
                ModFilter::All,
                ModFilter::Enabled,
                ModFilter::Disabled,
                ModFilter::Update,
                ModFilter::Conflict,
            ] {
                let sec = entity.clone();
                menu = menu.item(
                    PopupMenuItem::new(filter.label())
                        .checked(filter == current)
                        .on_click(move |_, _, cx| {
                            if let Err(err) = sec.update(cx, |s, cx| {
                                s.group_ui.filter = filter;
                                s.installed_selection.end();
                                cx.notify();
                            }) {
                                tracing::debug!(?err, "Mods closed before filter change");
                            }
                        }),
                );
            }
            menu
        })
        .into_any_element()
    }

    pub(super) fn group_toolbar(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = &self.mods_view else {
            return div().into_any_element();
        };
        let list = &view.list;
        let grouped = self.group_ui.grouped;
        let disabled = self.group_ui.busy || !self.can_select_installed(cx);
        let mut bar = h_flex().flex_wrap().gap_2().items_center().child(
            div().flex_1().min_w(rems(9.)).child(capsule_input(
                &self.installed_search,
                None,
                true,
                true,
                w,
                cx,
            )),
        );
        bar = bar.child(self.status_filter(cx));
        for (flag, icon, label) in [
            (false, IconName::List, t("manage.mod_store.groups.order")),
            (
                true,
                IconName::FolderOpen,
                t("manage.mod_store.groups.title"),
            ),
        ] {
            bar = bar.child(CapsuleBtn {
                debug_id: Some(
                    if flag {
                        "mods-group-view"
                    } else {
                        "mods-order-view"
                    }
                    .into(),
                ),
                ..cap_btn(
                    eid(format!("projection-{flag}")),
                    if flag == grouped {
                        CapsuleBtnVariant::Primary
                    } else {
                        CapsuleBtnVariant::Ghost
                    },
                    Some(icon),
                    label,
                    cx.listener(move |this, _, _, cx| {
                        this.group_ui.grouped = flag;
                        this.group_ui.panel = None;
                        cx.notify()
                    }),
                )
            });
        }
        if list
            .mods
            .iter()
            .any(|m| !m.dependencies.is_empty() || m.source.page_url().is_some())
        {
            bar = bar.child(cap_btn(
                "mod-requirements",
                if self.group_ui.requirements {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Ghost
                },
                None,
                t("manage.mod_store.groups.requirements"),
                cx.listener(|this, _, _, cx| {
                    this.group_ui.requirements = !this.group_ui.requirements;
                    this.group_ui.panel = None;
                    cx.notify();
                }),
            ));
        }
        if !disabled {
            let ids = self.group_ids(list);
            if !ids.is_empty() {
                let items = ids.clone();
                bar = bar.child(cap_btn(
                    "move-selection",
                    CapsuleBtnVariant::Outline,
                    None,
                    t("manage.mod_store.groups.move_to"),
                    cx.listener(move |this, _, _, cx| this.move_panel(items.clone(), cx)),
                ));
            }
            if grouped || !ids.is_empty() {
                bar = bar.child(CapsuleBtn {
                    debug_id: Some("mods-new-group".into()),
                    ..cap_btn(
                        "new-group",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::Plus),
                        t("manage.mod_store.groups.new"),
                        cx.listener(move |this, _, w, cx| {
                            this.name_group(None, None, ids.clone(), String::new(), w, cx)
                        }),
                    )
                });
            }
        }
        let mut body = v_flex().gap_2().child(bar);
        if self.group_ui.requirements && self.group_ui.panel.is_none() {
            body = body.child(self.dependency_summary(list, cx));
        } else if !disabled && let Some(panel) = &self.group_ui.panel {
            body = body.child(self.group_panel(list, panel, w, cx));
        } else if grouped
            && !disabled
            && let Some((key, ids)) = list.group_suggestions().into_iter().next()
        {
            let name = list
                .get(&ids[0])
                .map(|m| m.name.clone())
                .unwrap_or_default();
            body = body.child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(t_args(
                        "manage.mod_store.groups.suggest",
                        &[("mods", &names(list, &ids))],
                    )))
                    .child(cap_btn(
                        "suggest-accept",
                        CapsuleBtnVariant::Outline,
                        None,
                        t("manage.mod_store.groups.new"),
                        cx.listener(move |this, _, w, cx| {
                            this.name_group(None, None, ids.clone(), name.clone(), w, cx)
                        }),
                    ))
                    .child(cap_btn(
                        "suggest-hide",
                        CapsuleBtnVariant::Ghost,
                        None,
                        t("manage.mod_store.groups.separate"),
                        cx.listener(move |this, _, w, cx| {
                            this.save_group(Edit::Dismiss(key.clone()), w, cx)
                        }),
                    )),
            );
        }
        body.into_any_element()
    }
    fn group_panel(
        &self,
        list: &ModList,
        panel: &Panel,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = h_flex().flex_wrap().items_center().gap_2().w_full();
        let button = |id: &'static str, label: SharedString, edit: Edit, cx: &mut Context<Self>| {
            cap_btn(
                id,
                CapsuleBtnVariant::Primary,
                None,
                label,
                cx.listener(move |this, _, w, cx| this.save_group(edit.clone(), w, cx)),
            )
        };
        match panel {
            Panel::Name(rename, parent, ids) => {
                let (rename, parent, ids) = (rename.clone(), parent.clone(), ids.clone());
                row = row
                    .child(div().w(rems(13.)).child(capsule_input(
                        &self.group_input,
                        None,
                        true,
                        true,
                        w,
                        cx,
                    )))
                    .child(cap_btn(
                        "group-save",
                        CapsuleBtnVariant::Primary,
                        Some(IconName::Check),
                        if rename.is_some() {
                            t("manage.mod_store.groups.rename")
                        } else {
                            t("manage.mod_store.create")
                        },
                        cx.listener(move |this, _, w, cx| {
                            let name = this.group_input.read(cx).value().trim().to_string();
                            if name.is_empty() {
                                return;
                            }
                            let edit = if let Some(k) = &rename {
                                Edit::Rename(k.clone(), name)
                            } else {
                                Edit::Create {
                                    parent: parent.clone(),
                                    name,
                                    ids: ids.clone(),
                                }
                            };
                            this.save_group(edit, w, cx)
                        }),
                    ))
                    .child(muted_sm(t("manage.mod_store.groups.shared"), cx));
            }
            Panel::Move(ids) => {
                row = row.child(muted_sm(t("manage.mod_store.groups.move_to"), cx));
                for (k, f) in &list.groups.folders {
                    let label = f
                        .parent
                        .as_ref()
                        .and_then(|id| list.groups.folders.get(id))
                        .map_or_else(|| f.name.clone(), |p| format!("{} / {}", p.name, f.name));
                    let edit = Edit::Move(ids.clone(), Some(k.clone()));
                    row = row.child(cap_btn(
                        eid(format!("destination-{k}")),
                        CapsuleBtnVariant::Outline,
                        None,
                        label.into(),
                        cx.listener(move |this, _, w, cx| this.save_group(edit.clone(), w, cx)),
                    ));
                }
                row = row.child(button(
                    "ungroup",
                    t("manage.mod_store.groups.none"),
                    Edit::Move(ids.clone(), None),
                    cx,
                ));
            }
            Panel::Actions(k) => row = row.child(self.folder_actions(list, k, cx)),
            Panel::Review(edit) => {
                if let Edit::Toggle(k, force) = edit
                    && let Ok(plan) = list.group_impact(k, *force)
                {
                    let label = if plan.enable {
                        t("manage.mod_store.bulk_remove.enable")
                    } else {
                        t("manage.mod_store.bulk_remove.disable")
                    };
                    let changes = names(list, &plan.change.into_iter().collect::<Vec<_>>());
                    if !changes.is_empty() {
                        row = row.child(muted_sm(changes.clone(), cx));
                    }
                    if !plan.protected.is_empty() {
                        row = row.child(muted_sm(
                            t_args(
                                "manage.mod_store.groups.kept",
                                &[(
                                    "mods",
                                    &names(list, &plan.protected.into_iter().collect::<Vec<_>>()),
                                )],
                            ),
                            cx,
                        ));
                    }
                    if !plan.missing.is_empty() {
                        row = row.child(muted_sm(
                            t_args(
                                "manage.mod_store.groups.missing",
                                &[(
                                    "mods",
                                    &plan.missing.into_iter().collect::<Vec<_>>().join(", "),
                                )],
                            ),
                            cx,
                        ));
                    } else if !changes.is_empty() {
                        row = row.child(button("group-confirm", label, edit.clone(), cx));
                    }
                } else if let Edit::Dissolve(k) = edit
                    && let Some(f) = list.groups.folders.get(k)
                {
                    row = row
                        .child(muted_sm(
                            t_args("manage.mod_store.groups.confirm", &[("name", &f.name)]),
                            cx,
                        ))
                        .child(button(
                            "group-confirm",
                            t("manage.mod_store.groups.dissolve"),
                            edit.clone(),
                            cx,
                        ));
                }
            }
        }
        surface_box(cx)
            .p_2()
            .child(irori_ui::style::max_h_scroll(
                "group-actions",
                rems(8.),
                row.child(cap_btn(
                    "cancel-group",
                    CapsuleBtnVariant::Ghost,
                    None,
                    t("manage.mod_store.cancel"),
                    cx.listener(|this, _, _, cx| {
                        this.group_ui.panel = None;
                        cx.notify()
                    }),
                )),
            ))
            .into_any_element()
    }
    pub(super) fn group_rows(
        &self,
        view: &ModsView,
        running: bool,
        configs: &HashMap<&str, &ModConfigFileSummary>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let list = &view.list;
        let groups = &list.groups;
        let mut rows = Vec::new();
        for line in self.projection(list, cx) {
            match line {
                Line::Header(section, active, count, folded) => {
                    let key = section.cloned().unwrap_or_default();
                    let folder = section.and_then(|k| groups.folders.get(k));
                    let parent = folder.and_then(|f| f.parent.as_ref());
                    let k = key.clone();
                    let dest = section.cloned();
                    let mut head = h_flex()
                        .id(eid(format!("group-header-{key}")))
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(cx.theme().primary.opacity(0.06))
                        .when(parent.is_some(), |d| d.pl_6())
                        .drag_over::<DraggedInstalledMod>(|style, _, _, cx| {
                            style.bg(cx.theme().drop_target)
                        })
                        .on_drop(cx.listener(move |this, d: &DraggedInstalledMod, w, cx| {
                            this.save_group(Edit::Move(vec![d.id.clone()], dest.clone()), w, cx)
                        }))
                        .child(cap_btn(
                            eid(format!("fold-{key}")),
                            CapsuleBtnVariant::Ghost,
                            Some(if folded {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            }),
                            folder.map_or_else(
                                || t("manage.mod_store.groups.none"),
                                |f| f.name.clone().into(),
                            ),
                            cx.listener(move |this, _, _, cx| {
                                if !this.group_ui.folded.remove(&k) {
                                    this.group_ui.folded.insert(k.clone());
                                }
                                cx.notify()
                            }),
                        ))
                        .child(div().flex_1())
                        .child(muted_sm(
                            t_args(
                                "manage.mod_store.active_count",
                                &[("count", &format!("{active} / {}", count))],
                            ),
                            cx,
                        ));
                    if section.is_some() && self.can_select_installed(cx) {
                        if count > 0 {
                            let k = key.clone();
                            head =
                                head.child(
                                    gpui_kit::component::switch::Switch::new(eid(format!(
                                        "enable-{key}"
                                    )))
                                    .checked(active > 0)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.group_ui.panel =
                                            Some(Panel::Review(Edit::Toggle(k.clone(), false)));
                                        cx.notify()
                                    })),
                                );
                        }
                        head = head.child(cap_icon_btn(
                            eid(format!("group-more-{key}")),
                            Size::XSmall,
                            IconName::EllipsisVertical,
                            t("manage.mod_store.groups.title"),
                            cx.listener(move |this, _, _, cx| {
                                this.group_ui.panel = Some(Panel::Actions(key.clone()));
                                cx.notify()
                            }),
                        ));
                    }
                    rows.push(head.into_any_element());
                }
                Line::Item(ix) => {
                    let entry = &list.mods[ix];
                    rows.push(self.render_installed_row(
                        row::InstalledRowCtx {
                            ix,
                            total: list.mods.len(),
                            running,
                            entry,
                            view,
                            mod_config_file: configs.get(entry.name.as_str()).copied(),
                        },
                        cx,
                    ));
                }
            }
        }
        rows
    }

    fn projection<'a>(&self, list: &'a ModList, cx: &gpui_kit::App) -> Vec<Line<'a>> {
        let q = self.installed_search.read(cx).value().trim().to_lowercase();
        let mut rows = vec![];
        let groups = &list.groups;
        let mut buckets: HashMap<Option<&String>, Vec<usize>> = HashMap::new();
        let mut counts = HashMap::new();
        let mut matched = HashSet::new();
        for (ix, m) in list.mods.iter().enumerate() {
            let group = groups
                .membership
                .get(&m.id)
                .filter(|k| groups.folders.contains_key(*k));
            let parent = group
                .and_then(|k| groups.folders.get(k))
                .and_then(|f| f.parent.as_ref());
            let hit = q.is_empty()
                || m.name.to_lowercase().contains(&q)
                || m.author
                    .as_ref()
                    .is_some_and(|a| a.to_lowercase().contains(&q))
                || self.group_ui.grouped
                    && [group, parent].into_iter().flatten().any(|k| {
                        groups
                            .folders
                            .get(k)
                            .is_some_and(|f| f.name.to_lowercase().contains(&q))
                    });
            let hit = hit
                && match self.group_ui.filter {
                    ModFilter::All => true,
                    ModFilter::Enabled => m.enabled,
                    ModFilter::Disabled => !m.enabled,
                    ModFilter::Update => self.updates.contains_key(&m.id),
                    ModFilter::Conflict => self
                        .mods_view
                        .as_ref()
                        .and_then(|v| v.conflicts.by_mod.get(&m.id))
                        .is_some_and(|v| !v.loses_to.is_empty() || !v.wins_over.is_empty()),
                };
            if !self.group_ui.grouped {
                if hit {
                    rows.push(Line::Item(ix))
                }
                continue;
            }
            if hit {
                buckets.entry(group).or_default().push(ix);
            }
            for key in std::iter::once(group).chain(parent.map(Some)) {
                let count = counts.entry(key).or_insert((0usize, 0usize));
                count.0 += usize::from(m.enabled);
                count.1 += 1;
                if hit {
                    matched.insert(key);
                }
            }
        }
        if self.group_ui.grouped {
            let mut children: HashMap<Option<&String>, Vec<&String>> = HashMap::new();
            for (key, f) in &groups.folders {
                children.entry(f.parent.as_ref()).or_default().push(key);
            }
            for ids in children.values_mut() {
                ids.sort_by_cached_key(|k| groups.folders[*k].name.to_lowercase());
            }
            let mut append = |key: Option<&'a String>| {
                if (!q.is_empty() || self.group_ui.filtered()) && !matched.contains(&key) {
                    return false;
                }
                let folded = q.is_empty()
                    && !self.group_ui.filtered()
                    && self
                        .group_ui
                        .folded
                        .contains(key.map_or("", String::as_str));
                let (active, count) = counts.get(&key).copied().unwrap_or_default();
                rows.push(Line::Header(key, active, count, folded));
                if !folded {
                    rows.extend(
                        buckets
                            .remove(&key)
                            .unwrap_or_default()
                            .into_iter()
                            .map(Line::Item),
                    );
                }
                !folded
            };
            for root in children.get(&None).into_iter().flatten() {
                if append(Some(root)) {
                    for child in children.get(&Some(root)).into_iter().flatten() {
                        append(Some(child));
                    }
                }
            }
            append(None);
        }
        rows
    }
    pub(super) fn visible_installed_ids(&self, cx: &gpui_kit::App) -> Vec<String> {
        let Some(view) = &self.mods_view else {
            return vec![];
        };
        self.projection(&view.list, cx)
            .into_iter()
            .filter_map(|row| match row {
                Line::Item(ix) => Some(view.list.mods[ix].id.clone()),
                _ => None,
            })
            .collect()
    }
}
enum Line<'a> {
    Header(Option<&'a String>, usize, usize, bool),
    Item(usize),
}

impl ModStoreSection {
    fn folder_actions(&self, list: &ModList, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let k = &key.to_string();
        let mut row = h_flex().flex_wrap().items_center().gap_2();
        if let Some(f) = list.groups.folders.get(k) {
            let id = k.clone();
            let name = f.name.clone();
            row = row.child(cap_btn(
                "rename-group",
                CapsuleBtnVariant::Outline,
                None,
                t("manage.mod_store.groups.rename"),
                cx.listener(move |this, _, w, cx| {
                    this.name_group(Some(id.clone()), None, vec![], name.clone(), w, cx)
                }),
            ));
            if f.parent.is_none() {
                let id = k.clone();
                row = row.child(cap_btn(
                    "add-child",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::Plus),
                    t("manage.mod_store.groups.child"),
                    cx.listener(move |this, _, w, cx| {
                        this.name_group(None, Some(id.clone()), vec![], String::new(), w, cx)
                    }),
                ));
            }
            for (id, label, edit) in [
                (
                    "enable-group",
                    t("manage.mod_store.groups.all"),
                    Edit::Toggle(k.clone(), true),
                ),
                (
                    "dissolve-group",
                    t("manage.mod_store.groups.dissolve"),
                    Edit::Dissolve(k.clone()),
                ),
            ] {
                row = row.child(cap_btn(
                    id,
                    CapsuleBtnVariant::Ghost,
                    None,
                    label,
                    cx.listener(move |this, _, _, cx| {
                        this.group_ui.panel = Some(Panel::Review(edit.clone()));
                        cx.notify()
                    }),
                ));
            }
        }
        row.into_any_element()
    }
}

impl ModStoreSection {
    pub(crate) fn close_group_panel(&mut self) -> bool {
        if self.group_ui.panel.take().is_some() {
            return true;
        }
        std::mem::take(&mut self.group_ui.requirements)
    }
    fn dependency_summary(&self, list: &ModList, cx: &mut Context<Self>) -> AnyElement {
        let aliases = list.dependency_aliases();
        let mut rows = v_flex().gap_2().w_full();
        for m in &list.mods {
            if m.dependencies.is_empty() && m.source.page_url().is_none() {
                continue;
            }
            let mut line = h_flex()
                .gap_2()
                .flex_wrap()
                .child(div().text_sm().font_semibold().child(m.name.clone()));
            for dep in &m.dependencies {
                let matched = aliases
                    .get(&dep.to_ascii_lowercase())
                    .filter(|ids| ids.len() == 1)
                    .and_then(|ids| ids.first())
                    .and_then(|id| list.get(id));
                let status = match matched {
                    Some(item) if item.enabled => format!("✓ {}", item.name),
                    Some(item) => format!("⏸ {}", item.name),
                    None => t_args("manage.mod_store.groups.missing", &[("mods", dep)]).to_string(),
                };
                line = line.child(muted_sm(status, cx));
            }
            if m.source.page_url().is_some() {
                line = line.child(Self::requirement_button("summary", m.id.clone(), cx));
            }
            rows = rows.child(line);
        }
        surface_box(cx)
            .p_2()
            .child(irori_ui::style::max_h_scroll(
                "group-requirements",
                rems(12.),
                rows,
            ))
            .into_any_element()
    }
}

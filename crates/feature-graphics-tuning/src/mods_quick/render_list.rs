//! Load Order card, mod rows, and conflict badge renderer for
//! [`ModsQuickPanel`].

use std::collections::BTreeMap;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div, rems,
};
use irori_services_mods::ModsView;
use irori_services_mods::StoreModEntry;
use irori_ui::UiColors;
use irori_ui::components::{DraggedItem, Pill, PillTone, art_img_path, physical_width, pill_div};
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::{
    CAPSULE_RADIUS, capsule_choice, capsule_input_shell, group_panel, label_with_tooltip,
};

use super::render_hero::seg_opt;
use super::{ModFilter, ModsQuickPanel, source_label};

struct QuickModDrag;
type DraggedQuickMod = DraggedItem<QuickModDrag>;

struct RowCtx {
    vis_ix: usize,
    ix: usize,
    total: usize,
    running: bool,
    filtered: bool,
}

fn reorder_btn(
    id: ElementId,
    icon: IconName,
    tip: SharedString,
    size: Size,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .ghost()
        .with_size(size)
        .rounded(CAPSULE_RADIUS)
        .icon(icon)
        .tooltip(tip.clone())
        .accessibility_label(tip)
        .disabled(disabled)
        .on_click(on_click)
}

impl ModsQuickPanel {
    pub(super) fn render_mods_card(
        &self,
        view: &Arc<ModsView>,
        running: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let total = view.list.mods.len();
        let enabled_count = view.list.mods.iter().filter(|m| m.enabled).count();
        let show_filters = total > 0;
        let filtered = self.is_filtered();
        let q = self.query.trim().to_ascii_lowercase();

        let filter_rail = show_filters.then(|| {
            let mut opts = vec![
                seg_opt(
                    "mq-filter-all",
                    t_args(
                        "settings.mods_quick.filter_all",
                        &[("count", &total.to_string())],
                    ),
                    self.filter == ModFilter::All,
                    cx.listener(|this, _, _, cx| {
                        this.filter = ModFilter::All;
                        cx.notify();
                    }),
                ),
                seg_opt(
                    "mq-filter-active",
                    t_args(
                        "settings.mods_quick.filter_active",
                        &[("count", &enabled_count.to_string())],
                    ),
                    self.filter == ModFilter::Active,
                    cx.listener(|this, _, _, cx| {
                        this.filter = ModFilter::Active;
                        cx.notify();
                    }),
                ),
            ];
            if !view.conflicts.is_empty() {
                opts.push(seg_opt(
                    "mq-filter-conflicts",
                    t("settings.mods_quick.filter_conflicts"),
                    self.filter == ModFilter::Conflicts,
                    cx.listener(|this, _, _, cx| {
                        this.filter = ModFilter::Conflicts;
                        cx.notify();
                    }),
                ));
            }
            capsule_choice(opts, false, cx)
        });

        let search_box = (show_filters && !self.embedded)
            .then_some(self.search_input.as_ref())
            .flatten()
            .map(|input| {
                capsule_input_shell(cx).w(rems(12.5)).child(
                    Input::new(input)
                        .id("mq-mod-search")
                        .small()
                        .appearance(false)
                        .prefix(Icon::new(IconName::Search).xsmall().text_color(c.muted))
                        .aria_label(t("settings.mods_quick.search_placeholder")),
                )
            });

        let all_enabled = enabled_count == total;
        let bulk_btn = (!filtered).then(|| {
            let count_s = total.to_string();
            let label = if all_enabled {
                t_args("settings.mods_quick.disable_all", &[("count", &count_s)])
            } else {
                t_args("settings.mods_quick.enable_all", &[("count", &count_s)])
            };
            Button::new("mq-toggle-all")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .disabled(running || self.mutating)
                .label(label)
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.toggle_all_mods(!all_enabled, w, cx);
                }))
        });

        let toolbar = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2p5()
            .bg(c.secondary.opacity(0.32))
            .border_b_1()
            .border_color(c.hairline)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(label_with_tooltip(
                        t("settings.mods_quick.load_order"),
                        Some((
                            SharedString::new_static("mq-load-order"),
                            t("settings.mods_quick.later_wins"),
                        )),
                        c.muted,
                    ))
                    .children(filter_rail),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(search_box)
                    .children(self.render_loot(view, running, cx))
                    .when(!self.embedded, |row| {
                        row.child(
                            Button::new("mq-check-updates")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::RefreshCw)
                                .loading(self.checking_updates)
                                .disabled(self.checking_updates)
                                .label(if self.checking_updates {
                                    t("settings.mods_quick.checking_updates")
                                } else {
                                    t("settings.mods_quick.check_updates")
                                })
                                .on_click(cx.listener(|this, _, w, cx| this.check_updates(w, cx))),
                        )
                    })
                    .children(bulk_btn),
            );

        let visible: Vec<(usize, &StoreModEntry)> = view
            .list
            .mods
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                if !q.is_empty() {
                    let src = source_label(&m.source).to_ascii_lowercase();
                    let matches_name = m.name.to_ascii_lowercase().contains(&q);
                    let matches_author = m
                        .author
                        .as_deref()
                        .is_some_and(|a| a.to_ascii_lowercase().contains(&q));
                    if !matches_name && !matches_author && !src.contains(&q) {
                        return false;
                    }
                }
                match self.filter {
                    ModFilter::All => true,
                    ModFilter::Active => m.enabled,
                    ModFilter::Conflicts => view.conflicts.of(&m.id).is_some_and(|c| {
                        c.hidden || !c.wins_over.is_empty() || !c.loses_to.is_empty()
                    }),
                }
            })
            .collect();

        let body: AnyElement = if visible.is_empty() {
            div()
                .px_4()
                .py_4()
                .text_xs()
                .text_color(c.muted)
                .child(t("settings.mods_quick.filter_empty"))
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = visible
                .into_iter()
                .enumerate()
                .map(|(vis_ix, (ix, entry))| {
                    let rctx = RowCtx {
                        vis_ix,
                        ix,
                        total,
                        running,
                        filtered,
                    };
                    self.render_mod_row(rctx, entry, view, window, cx)
                })
                .collect();
            v_flex().w_full().children(rows).into_any_element()
        };

        group_panel(cx)
            .overflow_hidden()
            .child(toolbar)
            .child(body)
            .into_any_element()
    }

    fn render_mod_row(
        &self,
        r: RowCtx,
        entry: &StoreModEntry,
        view: &ModsView,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (radius, mono_font) = {
            let th = cx.theme();
            (th.radius, th.mono_font_family.clone())
        };

        let icon_px = physical_width(rems(2.), window);
        let thumb: AnyElement = view
            .icons
            .get(&entry.id)
            .and_then(|path| art_img_path(path, icon_px, true, cx))
            .map(|img| {
                img.size(rems(2.))
                    .rounded(radius)
                    .object_fit(ObjectFit::Cover)
                    .flex_shrink_0()
                    .into_any_element()
            })
            .unwrap_or_else(|| {
                div()
                    .size(rems(2.))
                    .flex_shrink_0()
                    .rounded(radius)
                    .bg(c.bg)
                    .border_1()
                    .border_color(c.hairline)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Puzzle).small().text_color(c.muted))
                    .into_any_element()
            });

        let conflict_badge = entry
            .enabled
            .then(|| conflict_badge_for(entry, view, cx))
            .flatten();

        let update_badge = self.updates.get(&entry.id).map(|upd| {
            let latest = upd.latest_version.clone();
            let tip = t_args("settings.mods_quick.update_tip", &[("version", &latest)]);
            let (gid, page_url, embedded) =
                (self.id.clone(), entry.source.page_url(), self.embedded);
            Button::new(ElementId::Name(format!("mq-upd-{}", r.ix).into()))
                .ghost()
                .xsmall()
                .compact()
                .rounded(CAPSULE_RADIUS)
                .tooltip(tip)
                .child(Pill::tonal(
                    t_args("settings.mods_quick.update_badge", &[("version", &latest)]),
                    PillTone::Info,
                ))
                .on_click(move |_, w, cx| {
                    if !embedded {
                        irori_ui::hooks::open_mod_store(gid.clone(), w, cx);
                    } else if let Some(url) = &page_url {
                        cx.open_url(url);
                    }
                })
        });

        let meta_line = mod_meta_line(entry);
        let can_drag = !r.running && !r.filtered && r.total > 1;
        let (id_up, id_down, id_toggle, id_remove) = (
            entry.id.clone(),
            entry.id.clone(),
            entry.id.clone(),
            entry.id.clone(),
        );
        let name_remove = entry.name.clone();
        let page_url = entry.source.page_url();
        let src_name = source_label(&entry.source);
        let config_link = self
            .config_paths
            .get(&entry.name)
            .zip(irori_ui::hooks::mod_hooks(cx).open_configs)
            .map(|(path, open)| (open, (self.id.clone(), Some(path.clone()))));
        let weak_menu = cx.entity().downgrade();
        let btn_size = if self.embedded {
            Size::Small
        } else {
            Size::XSmall
        };

        let ix = r.ix;
        let up_btn = reorder_btn(
            ElementId::Name(format!("mq-up-{ix}").into()),
            IconName::ChevronUp,
            if r.filtered {
                t("settings.mods_quick.clear_filter_to_reorder")
            } else {
                t("settings.mods_quick.move_up")
            },
            btn_size,
            r.running || r.filtered || ix == 0,
            cx.listener(move |this, _, w, cx| this.move_mod(&id_up, ix.saturating_sub(1), w, cx)),
        );
        let down_btn = reorder_btn(
            ElementId::Name(format!("mq-down-{ix}").into()),
            IconName::ChevronDown,
            if r.filtered {
                t("settings.mods_quick.clear_filter_to_reorder")
            } else {
                t("settings.mods_quick.move_down")
            },
            btn_size,
            r.running || r.filtered || ix + 1 >= r.total,
            cx.listener(move |this, _, w, cx| this.move_mod(&id_down, ix + 1, w, cx)),
        );

        h_flex()
            .id(ElementId::Name(format!("mq-row-{}", entry.id).into()))
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2p5()
            .when(r.vis_ix > 0, |d| d.border_t_1().border_color(c.hairline))
            .when(can_drag, |row| {
                let dragged = DraggedQuickMod::new(entry.id.clone(), entry.name.clone());
                row.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                    .drag_over::<DraggedQuickMod>(|style, _, _, cx| {
                        style.bg(cx.theme().drop_target)
                    })
                    .on_drop(cx.listener(move |this, d: &DraggedQuickMod, w, cx| {
                        this.move_mod(&d.id, ix, w, cx);
                    }))
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(14.))
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .id(ElementId::Name(format!("mq-grip-{ix}").into()))
                            .flex_shrink_0()
                            .when(!can_drag, |d| d.opacity(0.4))
                            .when(r.filtered, |d| {
                                let tip = t("settings.mods_quick.clear_filter_to_reorder");
                                d.tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                            })
                            .child(
                                Icon::new(IconName::GripVertical)
                                    .small()
                                    .text_color(c.muted),
                            ),
                    )
                    .child(
                        div()
                            .w(rems(1.35))
                            .flex_shrink_0()
                            .text_xs()
                            .font_family(mono_font)
                            .text_color(c.muted)
                            .child(format!("{}", ix + 1)),
                    )
                    .child(thumb)
                    .child(
                        v_flex()
                            .flex_1()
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
                                            .font_medium()
                                            .truncate()
                                            .when(!entry.enabled, |d| d.text_color(c.muted))
                                            .child(entry.name.clone()),
                                    )
                                    .children(conflict_badge)
                                    .children(update_badge),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .truncate()
                                    .child(meta_line),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .child(up_btn)
                    .child(down_btn)
                    .child(
                        div().px_1().child(
                            Switch::new(ElementId::Name(format!("mq-en-{ix}").into()))
                                .checked(entry.enabled)
                                .disabled(r.running)
                                .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                    this.toggle_mod(id_toggle.clone(), *checked, w, cx);
                                })),
                        ),
                    )
                    .when(!self.embedded, |row| {
                        row.child(
                            Button::new(ElementId::Name(format!("mq-more-{ix}").into()))
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Ellipsis)
                                .tooltip(t("settings.mods_quick.mod_actions"))
                                .accessibility_label(t("settings.mods_quick.mod_actions"))
                                .dropdown_menu(move |menu, _, _| {
                                    let w_rm = weak_menu.clone();
                                    let (rm_id, rm_name) = (id_remove.clone(), name_remove.clone());
                                    let menu = if let Some((open, target)) = config_link.clone() {
                                        menu.item(
                                            PopupMenuItem::new(t(
                                                "manage.mod_store.detail.tab.config",
                                            ))
                                            .icon(IconName::Settings)
                                            .on_click(move |_, w, cx| open(target.clone(), w, cx)),
                                        )
                                    } else {
                                        menu
                                    };
                                    let menu = if let Some(url) = page_url.clone() {
                                        let open_lbl = t_args(
                                            "settings.mods_quick.open_source",
                                            &[("source", src_name.as_ref())],
                                        );
                                        menu.item(
                                            PopupMenuItem::new(open_lbl)
                                                .icon(IconName::ExternalLink)
                                                .on_click(move |_, _, cx| cx.open_url(&url)),
                                        )
                                        .separator()
                                    } else {
                                        menu
                                    };
                                    menu.item(
                                        PopupMenuItem::new(t("settings.mods_quick.remove_mod"))
                                            .icon(Icon::new(IconName::Trash).text_color(c.danger))
                                            .disabled(r.running)
                                            .on_click(move |_, w, cx| {
                                                let (rm_id, rm_name) =
                                                    (rm_id.clone(), rm_name.clone());
                                                let _ = w_rm.update(cx, |this, cx| {
                                                    this.request_remove_mod(rm_id, rm_name, w, cx);
                                                });
                                            }),
                                    )
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn format_conflict_list(map: &BTreeMap<String, usize>, view: &ModsView) -> String {
    map.iter()
        .map(|(id, n)| {
            let name = view.list.get(id).map(|m| m.name.as_str()).unwrap_or(id);
            format!("{name} ({n})")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn conflict_badge_for(entry: &StoreModEntry, view: &ModsView, cx: &App) -> Option<AnyElement> {
    let c = view.conflicts.of(&entry.id)?;
    let id = ElementId::Name(format!("mq-conf-{}", entry.id).into());
    if c.hidden {
        let tip = t("settings.mods_quick.overridden_tip");
        return Some(
            pill_div(
                t("settings.mods_quick.overridden"),
                PillTone::Warning,
                None,
                false,
                cx,
            )
            .id(id)
            .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
            .into_any_element(),
        );
    }
    let won: usize = c.wins_over.values().sum();
    let lost: usize = c.loses_to.values().sum();
    if won == 0 && lost == 0 {
        return None;
    }
    let label = if lost > 0 && won > 0 {
        t_args(
            "settings.mods_quick.conflict_both",
            &[("lost", &lost.to_string()), ("won", &won.to_string())],
        )
    } else if lost > 0 {
        t_args(
            "settings.mods_quick.conflict_lost",
            &[("lost", &lost.to_string())],
        )
    } else {
        t_args(
            "settings.mods_quick.conflict_won",
            &[("won", &won.to_string())],
        )
    };
    let mut tip_parts = Vec::new();
    if !c.wins_over.is_empty() {
        let names = format_conflict_list(&c.wins_over, view);
        tip_parts
            .push(t_args("settings.mods_quick.conflict_tip_wins", &[("mods", &names)]).to_string());
    }
    if !c.loses_to.is_empty() {
        let names = format_conflict_list(&c.loses_to, view);
        tip_parts.push(
            t_args(
                "settings.mods_quick.conflict_tip_loses",
                &[("mods", &names)],
            )
            .to_string(),
        );
    }
    let tip: SharedString = tip_parts.join(" | ").into();
    let tone = if lost > 0 {
        PillTone::Warning
    } else {
        PillTone::Info
    };
    Some(
        pill_div(label, tone, None, false, cx)
            .id(id)
            .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
            .into_any_element(),
    )
}

fn mod_meta_line(entry: &StoreModEntry) -> SharedString {
    let files_str = if entry.files == 1 {
        t("settings.mods_quick.files_one").to_string()
    } else {
        t_args(
            "settings.mods_quick.files_other",
            &[("count", &entry.files.to_string())],
        )
        .to_string()
    };
    let mut meta_parts: Vec<String> = Vec::new();
    if let Some(ver) = entry.version.as_deref().filter(|v| !v.is_empty()) {
        meta_parts.push(format!("v{ver}"));
    }
    meta_parts.push(source_label(&entry.source).to_string());
    meta_parts.push(files_str);
    if entry.size > 0 {
        meta_parts.push(irori_core::util::format_bytes(entry.size));
    }
    if let Some(author) = entry.author.as_deref().filter(|a| !a.is_empty()) {
        meta_parts.push(author.to_string());
    }
    meta_parts.join(" · ").into()
}

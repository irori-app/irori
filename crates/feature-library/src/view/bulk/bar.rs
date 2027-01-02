//! Floating obsidian-glass bulk-selection dock rendered over the library.

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, PillTone, RowClickFn};
use irori_ui::style::danger_menu_item;
use irori_ui_dialogs::settings_transfer;

use super::*;

fn count_arg(key: &str, count: usize) -> SharedString {
    t_args(key, &[("count", &count.to_string())])
}

fn membership_item(
    name: &str,
    membership: Membership,
    total: usize,
    empty_icon: Option<IconName>,
) -> PopupMenuItem {
    let mut row = PopupMenuItem::new(category_row_label(name, membership, total))
        .checked(membership == Membership::All);
    if let Membership::Some(_) = membership {
        row = row.icon(IconName::Minus);
    } else if membership == Membership::None
        && let Some(icon) = empty_icon
    {
        row = row.icon(icon);
    }
    row
}

fn dock_btn(
    id: &'static str,
    variant: CapsuleBtnVariant,
    icon: Option<IconName>,
    label: SharedString,
    on_click: RowClickFn,
) -> CapsuleBtn {
    let mut btn = CapsuleBtn::new(id.into(), variant);
    btn.icon = icon;
    btn.label = Some(label);
    btn.on_click = Some(on_click);
    btn
}

fn category_undo_message(add: bool, count: usize, name: &str) -> SharedString {
    counted(
        if add {
            (
                "library.bulk.done.categorized_one",
                "library.bulk.done.categorized_other",
            )
        } else {
            (
                "library.bulk.done.uncategorized_one",
                "library.bulk.done.uncategorized_other",
            )
        },
        count,
        &[("category", name)],
    )
}

impl LibraryView {
    fn render_bulk_find_art_btn(
        &self,
        viewer: bool,
        missing_art_count: usize,
        ids: &Rc<Vec<GameId>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<CapsuleBtn> {
        let online = !backend(cx).working_offline() && models(cx).accounts.read(cx).online;
        let wide_enough = irori_ui::style::visible_size(window).width
            >= window.rem_size() * crate::view::art_fetch::DOCK_FIND_ART_MIN_REM;
        (!viewer && online && missing_art_count > 0 && wide_enough).then(|| {
            let ids = ids.clone();
            let mut btn = dock_btn(
                "bulk-find-art",
                CapsuleBtnVariant::Outline,
                Some(IconName::Sparkles),
                t("library.bulk.art.short"),
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.start_artwork_fill_for(
                        ids.to_vec(),
                        irori_services::ArtworkFillKind::ManualSelection,
                        true,
                        window,
                        cx,
                    );
                })),
            );
            btn.tooltip = Some(t("library.bulk.art.tooltip"));
            btn
        })
    }

    fn render_bulk_uninstall_btn(
        &self,
        viewer: bool,
        removable: &Rc<Vec<std::sync::Arc<GameInfo>>>,
        danger_fg: gpui_kit::Hsla,
        mono_font: gpui_kit::SharedString,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        (!viewer && !removable.is_empty()).then(|| {
            let games = removable.clone();
            let count_str = removable.len().to_string();
            let tip = t_args("library.bulk.uninstall", &[("count", &count_str)]);
            h_flex()
                .id("bulk-uninstall")
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .h(rems(1.75))
                .px_2p5()
                .rounded_full()
                .cursor_pointer()
                .bg(c.danger.opacity(0.12))
                .border_1()
                .border_color(c.danger.opacity(0.34))
                .text_color(danger_fg)
                .hover(move |s| s.bg(c.danger.opacity(0.22)))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(Icon::new(IconName::Trash).xsmall().text_color(danger_fg))
                .child(
                    div()
                        .font_family(mono_font)
                        .text_xs()
                        .font_semibold()
                        .child(count_str),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_uninstall(games.to_vec(), window, cx)
                }))
                .into_any_element()
        })
    }

    /// Floating dock shown over the library while selection mode is active.
    pub(in crate::view) fn render_bulk_bar(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.selection.is_active() {
            return None;
        }
        let summary = self.bulk_summary(cx);
        let BulkSummary {
            count,
            installable,
            removable,
            to_remove,
            for_steam,
            ids,
            all_favourite,
            all_hidden,
            missing_art_count,
            collections,
            categories,
        } = (*summary).clone();

        let shown = self.frame.games.len();
        let nothing = count == 0;
        let all_selected = !nothing && shown > 0 && count >= shown;
        let viewer = irori_ui::models::viewer_mode(cx);
        let view = cx.entity().downgrade();

        let c = UiColors::of(cx);
        let theme = cx.theme();
        let is_dark = theme.mode.is_dark();
        let glass_bg = theme.popover.opacity(if is_dark { 0.95 } else { 0.98 });
        let popover_fg = theme.popover_foreground;
        let popover_bg = theme.popover;
        let mono_font = theme.mono_font_family.clone();
        let glass_border = irori_ui::surface::hairline_strong(cx);
        let specular = gpui_kit::white().opacity(if is_dark { 0.08 } else { 0.6 });
        let danger_fg =
            irori_ui::style::legible(c.danger, &[popover_bg], irori_ui::style::TEXT_CONTRAST, cx);

        let divider = || {
            div()
                .flex_shrink_0()
                .w(gpui_kit::px(1.))
                .h(rems(1.1))
                .mx_0p5()
                .bg(c.hairline)
        };

        let status: SharedString = match count {
            0 => t("library.bulk.none"),
            1 => t("library.bulk.count_one"),
            n => t_args("library.bulk.count_other", &[("count", &n.to_string())]),
        };
        let status_el: AnyElement = if nothing {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .pl_2()
                .pr_1()
                .font_family(mono_font.clone())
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
            dock_btn(
                "bulk-clear",
                CapsuleBtnVariant::Ghost,
                Some(IconName::X),
                t("library.bulk.clear"),
                Box::new(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
            )
        } else {
            let mut btn = dock_btn(
                "bulk-select-all",
                CapsuleBtnVariant::Ghost,
                None,
                t("library.bulk.select_all"),
                Box::new(cx.listener(|this, _, _, cx| this.select_all(cx))),
            );
            btn.disabled = shown == 0;
            btn
        };

        let install = (!viewer && !installable.is_empty()).then(|| {
            let games = installable.clone();
            dock_btn(
                "bulk-install",
                CapsuleBtnVariant::Primary,
                Some(IconName::Download),
                count_arg("library.bulk.install", installable.len()),
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.install_picked(games.to_vec(), window, cx)
                })),
            )
        });

        let categories_button =
            build_collections_button(ids.clone(), collections, categories, view.clone());

        let status_ids = ids.clone();
        let status_button = Button::new("bulk-play-status")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::Flag)
            .label(irori_ui::play_status::title())
            .dropdown_menu(move |menu, _, cx| {
                irori_ui::play_status::menu_many_with(menu, status_ids.to_vec(), cx, set_statuses)
            });

        let favourite = {
            let ids = ids.clone();
            dock_btn(
                "bulk-favourite",
                CapsuleBtnVariant::Ghost,
                Some(if all_favourite {
                    IconName::StarOff
                } else {
                    IconName::Star
                }),
                t(if all_favourite {
                    "library.bulk.unfavourite"
                } else {
                    "library.bulk.favourite"
                }),
                Box::new(move |_, window, cx| {
                    let on = !all_favourite;
                    let key = if on {
                        (
                            "library.bulk.done.favourited_one",
                            "library.bulk.done.favourited_other",
                        )
                    } else {
                        (
                            "library.bulk.done.unfavourited_one",
                            "library.bulk.done.unfavourited_other",
                        )
                    };
                    let message = counted(key, ids.len(), &[]);
                    edit_with_undo(
                        ids.to_vec(),
                        message,
                        move |u, ids| u.set_favourites(ids, on),
                        window,
                        cx,
                    )
                }),
            )
        };

        let find_art = self.render_bulk_find_art_btn(viewer, missing_art_count, &ids, window, cx);

        let combine = (count >= 2).then(|| {
            let ids = ids.clone();
            let mut btn = dock_btn(
                "bulk-combine",
                CapsuleBtnVariant::Ghost,
                Some(IconName::Combine),
                t("library.bulk.combine"),
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.combine_picked(ids.to_vec(), window, cx)
                })),
            );
            btn.tooltip = Some(t("library.bulk.combine_tooltip"));
            btn
        });

        let folders: Vec<_> = irori_ui::library_folders::all(cx)
            .into_iter()
            .filter(|f| !f.path.trim().is_empty())
            .collect();
        let more_button = build_more_button(MoreContext {
            view: view.clone(),
            ids: ids.clone(),
            all_hidden,
            viewer,
            folders,
            removable: removable.clone(),
            for_steam,
            to_remove,
        });

        let quick_uninstall =
            self.render_bulk_uninstall_btn(viewer, &removable, danger_fg, mono_font, cx);

        let done = dock_btn(
            "bulk-done",
            CapsuleBtnVariant::Outline,
            None,
            t("library.bulk.done"),
            Box::new(cx.listener(|this, _, _, cx| this.end_selection(cx))),
        );

        Some(
            div()
                .absolute()
                .bottom_6()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px_4()
                .child(
                    h_flex()
                        .id("library-bulk-bar")
                        .relative()
                        .overflow_hidden()
                        .track_focus(self.nav_focus.band(crate::view::gamepad_nav::Band::Bulk))
                        .on_key_down(cx.listener(|this, e, window, cx| {
                            this.on_band_key_down(
                                crate::view::gamepad_nav::Band::Bulk,
                                e,
                                window,
                                cx,
                            );
                        }))
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1p5()
                        .max_w_full()
                        .rounded_full()
                        .bg(glass_bg)
                        .text_color(popover_fg)
                        .border_1()
                        .border_color(glass_border)
                        .shadow(irori_ui::surface::elevation_shadow(cx))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(gpui_kit::px(1.))
                                .bg(specular),
                        )
                        .child(status_el)
                        .map(|bar| {
                            if !nothing {
                                bar.child(select_toggle)
                                    .child(divider())
                                    .children(install)
                                    .child(categories_button)
                                    .child(status_button)
                                    .child(favourite)
                                    .children(find_art)
                                    .children(combine)
                                    .child(more_button)
                                    .children(quick_uninstall)
                                    .child(divider())
                                    .child(done)
                            } else {
                                bar.child(divider()).child(select_toggle).child(done)
                            }
                        }),
                )
                .into_any_element(),
        )
    }
}

fn build_collections_button(
    ids: Rc<Vec<GameId>>,
    collections: Rc<Vec<BulkCollection>>,
    categories: Rc<Vec<(String, usize)>>,
    view: gpui_kit::WeakEntity<LibraryView>,
) -> impl IntoElement + use<> {
    Button::new("bulk-categories")
        .small()
        .outline()
        .rounded_full()
        .icon(IconName::Layers)
        .label(t("library.bulk.collections"))
        .dropdown_menu(move |menu, w, _| {
            let mut menu = irori_ui::style::scrollable_submenu(menu, w);
            for col in collections.iter() {
                let membership = Membership::of(col.inside, ids.len());
                let (ids, sid, name, add) = (
                    ids.clone(),
                    col.id.clone(),
                    col.name.clone(),
                    membership.adds(),
                );
                let row = membership_item(
                    &name,
                    membership,
                    ids.len(),
                    Some(irori_ui::categories::icon_for(
                        &CategoryRef::Smart(sid.clone()),
                        col.icon.as_deref(),
                    )),
                );
                menu = menu.item(row.on_click(move |_, window, cx| {
                    let b = backend(cx);
                    let lib = models(cx).library.read(cx);
                    let inputs = b.category_inputs();
                    let today = chrono::Local::now().date_naive();
                    let rule_flags: std::collections::HashMap<GameId, bool> = lib
                        .user
                        .smart_categories
                        .get(&sid)
                        .map(|cat| {
                            ids.iter()
                                .map(|gid| {
                                    let m = matches_rules_only(
                                        cat,
                                        &lib.snapshot,
                                        &lib.user,
                                        &inputs,
                                        gid,
                                        today,
                                        &chrono::Local,
                                    );
                                    (gid.clone(), m)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let message = category_undo_message(add, ids.len(), &name);
                    let sid = sid.clone();
                    edit_with_undo(
                        ids.to_vec(),
                        message,
                        move |u, ids| {
                            if add {
                                u.add_to_smart_category_many(&sid, ids, |gid| {
                                    !rule_flags.get(gid).copied().unwrap_or(false)
                                });
                            } else {
                                u.remove_from_smart_category_many(&sid, ids, |gid| {
                                    rule_flags.get(gid).copied().unwrap_or(false)
                                });
                            }
                        },
                        window,
                        cx,
                    )
                }));
            }
            if !collections.is_empty() {
                menu = menu.separator();
            }
            let new_keys: Vec<String> = ids.iter().map(GameId::key).collect();
            menu = menu.item(
                PopupMenuItem::new(t("library.collection.new_menu"))
                    .icon(IconName::Plus)
                    .on_click(move |_, window, cx| {
                        open_collection_dialog_with_games(None, new_keys.clone(), window, cx);
                    }),
            );
            if !categories.is_empty() {
                menu = menu.separator().label(t("library.menu.manual_categories"));
                for (name, inside) in categories.iter() {
                    let membership = Membership::of(*inside, ids.len());
                    let (ids, name, add) = (ids.clone(), name.clone(), membership.adds());
                    let row = membership_item(&name, membership, ids.len(), None);
                    menu = menu.item(row.on_click(move |_, window, cx| {
                        let message = category_undo_message(add, ids.len(), &name);
                        let name = name.clone();
                        edit_with_undo(
                            ids.to_vec(),
                            message,
                            move |u, ids| u.set_category_many(ids, &name, add),
                            window,
                            cx,
                        )
                    }));
                }
            }
            let view = view.clone();
            menu.separator().item(
                PopupMenuItem::new(t("library.bulk.manage_categories"))
                    .icon(IconName::Settings2)
                    .on_click(move |_, window, cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                        crate::dialogs::categories::open_categories_dialog(None, window, cx)
                    }),
            )
        })
}

struct MoreContext {
    view: gpui_kit::WeakEntity<LibraryView>,
    ids: Rc<Vec<GameId>>,
    all_hidden: bool,
    viewer: bool,
    folders: Vec<irori_settings_schema::settings::LibraryFolder>,
    removable: Rc<Vec<Arc<GameInfo>>>,
    for_steam: Rc<Vec<Arc<GameInfo>>>,
    to_remove: Rc<crate::view::remove::RemovalPlan>,
}

fn build_more_button(ctx: MoreContext) -> impl IntoElement + use<> {
    Button::new("bulk-more")
        .debug_selector(|| "bulk-more".into())
        .small()
        .outline()
        .rounded_full()
        .icon(IconName::Ellipsis)
        .label(t("library.bulk.more"))
        .dropdown_menu(move |mut menu, window, cx| {
            {
                let ids = ctx.ids.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("library.scrape.button"))
                        .icon(IconName::Download)
                        .on_click(move |_, window, cx| {
                            crate::dialogs::scrape::open_scrape_dialog(
                                (*ids).clone(),
                                None,
                                window,
                                cx,
                            );
                        }),
                );
            }
            {
                let (ids, all_hidden) = (ctx.ids.clone(), ctx.all_hidden);
                menu = menu.item(
                    PopupMenuItem::new(t(if all_hidden {
                        "library.bulk.unhide"
                    } else {
                        "library.bulk.hide"
                    }))
                    .icon(if all_hidden {
                        IconName::Eye
                    } else {
                        IconName::EyeOff
                    })
                    .on_click(move |_, window, cx| {
                        let on = !all_hidden;
                        let key = if on {
                            (
                                "library.bulk.done.hidden_one",
                                "library.bulk.done.hidden_other",
                            )
                        } else {
                            (
                                "library.bulk.done.unhidden_one",
                                "library.bulk.done.unhidden_other",
                            )
                        };
                        edit_with_undo(
                            ids.to_vec(),
                            counted(key, ids.len(), &[]),
                            move |u, ids| u.set_hidden_many(ids, on),
                            window,
                            cx,
                        )
                    }),
                );
            }
            {
                let (details_view, details_ids) = (ctx.view.clone(), ctx.ids.clone());
                menu = menu.submenu_with_icon(
                    Some(Icon::new(IconName::RefreshCw)),
                    t("library.bulk.details.menu"),
                    window,
                    cx,
                    move |sub, _, _| {
                        LibraryView::details_menu_items(
                            sub,
                            details_view.clone(),
                            details_ids.clone(),
                        )
                    },
                );
            }
            if !ctx.viewer && !ctx.ids.is_empty() {
                let settings_ids = ctx.ids.to_vec();
                menu = menu.submenu_with_icon(
                    Some(Icon::new(IconName::SlidersHorizontal)),
                    settings_transfer::submenu_label(),
                    window,
                    cx,
                    move |sub, _, _| settings_transfer::bulk_menu_items(sub, settings_ids.clone()),
                );
            }

            let has_move = !ctx.viewer && ctx.folders.len() > 1 && !ctx.removable.is_empty();
            let has_steam = !ctx.viewer && !ctx.for_steam.is_empty();
            if has_move || has_steam {
                menu = menu.separator();
            }
            if has_move {
                let (folders, games) = (ctx.folders.clone(), ctx.removable.clone());
                menu = menu.submenu_with_icon(
                    Some(Icon::new(IconName::FolderInput)),
                    t("library.bulk.move"),
                    window,
                    cx,
                    move |sub, w, _| {
                        let mut sub = irori_ui::style::scrollable_submenu(sub, w);
                        for folder in &folders {
                            let (games, folder) = (games.clone(), folder.clone());
                            sub = sub.item(
                                PopupMenuItem::new(irori_ui::library_folders::label(&folder))
                                    .on_click(move |_, window, cx| {
                                        let ids =
                                            irori_ui::library_folders::movable(&games, &folder, cx);
                                        irori_ui::library_folders::confirm_move(
                                            ids,
                                            folder.clone(),
                                            window,
                                            cx,
                                        );
                                    }),
                            );
                        }
                        sub
                    },
                );
            }
            if has_steam {
                let n = ctx.for_steam.len();
                let (add_view, add_games) = (ctx.view.clone(), ctx.for_steam.clone());
                let (rm_view, rm_games) = (ctx.view.clone(), ctx.for_steam.clone());
                let rm_label = count_arg("library.bulk.remove_from_steam", n);
                menu = menu
                    .item(
                        PopupMenuItem::new(count_arg("library.bulk.add_to_steam", n))
                            .icon(IconName::Gamepad2)
                            .on_click(move |_, window, cx| {
                                let games = add_games.to_vec();
                                let _ = add_view.update(cx, |this, cx| {
                                    this.add_picked_to_steam(games, window, cx)
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::element(move |_, _| {
                            h_flex()
                                .debug_selector(|| "bulk-steam-remove".into())
                                .h(rems(1.85))
                                .items_center()
                                .child(rm_label.clone())
                        })
                        .icon(IconName::CircleMinus)
                        .on_click(move |_, window, cx| {
                            let games = rm_games.to_vec();
                            let _ = rm_view.update(cx, |this, cx| {
                                this.confirm_remove_from_steam(games, window, cx)
                            });
                        }),
                    );
            }

            let has_remove = !ctx.viewer && !ctx.to_remove.remove.is_empty();
            let has_uninstall = !ctx.viewer && !ctx.removable.is_empty();
            if has_remove || has_uninstall {
                menu = menu.separator();
            }
            if has_remove {
                let (rm_view, plan) = (ctx.view.clone(), ctx.to_remove.clone());
                menu = menu.item(
                    danger_menu_item(
                        count_arg("library.bulk.remove", ctx.to_remove.remove.len()),
                        IconName::ListX,
                        false,
                    )
                    .on_click(move |_, window, cx| {
                        let plan = (*plan).clone();
                        let _ =
                            rm_view.update(cx, |this, cx| this.confirm_remove(plan, window, cx));
                    }),
                );
            }
            if has_uninstall {
                let (un_view, games) = (ctx.view.clone(), ctx.removable.clone());
                menu = menu.item(
                    danger_menu_item(
                        count_arg("library.bulk.uninstall", ctx.removable.len()),
                        IconName::Trash,
                        false,
                    )
                    .on_click(move |_, window, cx| {
                        let games = games.to_vec();
                        let _ = un_view
                            .update(cx, |this, cx| this.confirm_uninstall(games, window, cx));
                    }),
                );
            }
            menu
        })
}

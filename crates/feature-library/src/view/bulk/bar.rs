//! Floating obsidian-glass bulk-selection dock rendered over the library.

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use irori_ui::style::danger_menu_item;

use super::*;

impl LibraryView {
    /// Floating dock shown over the library while selection mode is active.
    pub(in crate::view) fn render_bulk_bar(
        &mut self,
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
            collections,
            categories,
        } = (*summary).clone();

        let shown = self.frame.games.len();
        let nothing = count == 0;
        let all_selected = !nothing && shown > 0 && count >= shown;
        let viewer = irori_ui::models::viewer_mode(cx);
        let view = cx.entity().downgrade();

        let theme = cx.theme();
        let is_dark = theme.mode.is_dark();
        let glass_bg = theme.popover.opacity(if is_dark { 0.95 } else { 0.98 });
        let glass_border = irori_ui::surface::hairline_strong(cx);
        let hairline = irori_ui::surface::hairline_color(cx);
        let specular = if is_dark {
            gpui_kit::white().opacity(0.08)
        } else {
            gpui_kit::white().opacity(0.6)
        };
        let accent = irori_ui::style::legible(
            theme.primary,
            &[theme.popover],
            irori_ui::style::TEXT_CONTRAST,
            cx,
        );
        let danger = irori_ui::style::legible(
            theme.danger,
            &[theme.popover],
            irori_ui::style::TEXT_CONTRAST,
            cx,
        );
        let primary_tint = theme.primary.opacity(0.16);
        let primary_border = theme.primary.opacity(0.36);
        let danger_bg = theme.danger.opacity(0.12);
        let danger_hover = theme.danger.opacity(0.22);
        let danger_border = theme.danger.opacity(0.34);
        let muted_fg = theme.muted_foreground;
        let mono_font = theme.mono_font_family.clone();
        let pop_fg = theme.popover_foreground;

        let divider = || {
            div()
                .flex_shrink_0()
                .w(gpui_kit::px(1.))
                .h(rems(1.1))
                .mx_0p5()
                .bg(hairline)
        };

        // 1. Selection status: clean muted text when empty; hearth pill when active.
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
                .text_color(muted_fg)
                .child(
                    Icon::new(IconName::ListChecks)
                        .xsmall()
                        .text_color(muted_fg),
                )
                .child(status)
                .into_any_element()
        } else {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .px_2p5()
                .py_1()
                .rounded_full()
                .bg(primary_tint)
                .border_1()
                .border_color(primary_border)
                .font_family(mono_font.clone())
                .text_xs()
                .font_semibold()
                .text_color(accent)
                .child(status)
                .into_any_element()
        };

        let select_toggle = if all_selected {
            Button::new("bulk-clear")
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::X)
                .label(t("library.bulk.clear"))
                .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx)))
        } else {
            Button::new("bulk-select-all")
                .small()
                .ghost()
                .rounded_full()
                .label(t("library.bulk.select_all"))
                .disabled(shown == 0)
                .on_click(cx.listener(|this, _, _, cx| this.select_all(cx)))
        };

        // 2. Primary & frequent actions (kept concise on the dock).
        let install = (!viewer && !installable.is_empty()).then(|| {
            let games = installable.clone();
            Button::new("bulk-install")
                .small()
                .primary()
                .rounded_full()
                .icon(IconName::Download)
                .label(t_args(
                    "library.bulk.install",
                    &[("count", &installable.len().to_string())],
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.install_picked(games.to_vec(), window, cx)
                }))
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
            Button::new("bulk-favourite")
                .small()
                .ghost()
                .rounded_full()
                .icon(if all_favourite {
                    IconName::StarOff
                } else {
                    IconName::Star
                })
                .label(if all_favourite {
                    t("library.bulk.unfavourite")
                } else {
                    t("library.bulk.favourite")
                })
                .on_click(move |_, window, cx| {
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
                })
        };

        let combine = (count >= 2).then(|| {
            let ids = ids.clone();
            Button::new("bulk-combine")
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::Combine)
                .label(t("library.bulk.combine"))
                .tooltip(t("library.bulk.combine_tooltip"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.combine_picked(ids.to_vec(), window, cx)
                }))
        });

        // 3. Overflow `More` menu: Hide, Details >, Move to folder >, Steam, Remove/Uninstall.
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

        // Compact danger capsule for quick 1-click uninstall when installed games are picked.
        let quick_uninstall = (!viewer && !removable.is_empty()).then(|| {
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
                .bg(danger_bg)
                .border_1()
                .border_color(danger_border)
                .text_color(danger)
                .hover(move |s| s.bg(danger_hover))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(Icon::new(IconName::Trash).xsmall().text_color(danger))
                .child(
                    div()
                        .font_family(mono_font.clone())
                        .text_xs()
                        .font_semibold()
                        .child(count_str),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_uninstall(games.to_vec(), window, cx)
                }))
        });

        let done = Button::new("bulk-done")
            .small()
            .outline()
            .rounded_full()
            .label(t("library.bulk.done"))
            .on_click(cx.listener(|this, _, _, cx| this.end_selection(cx)));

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
                        .text_color(pop_fg)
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
                        .when(!nothing, |bar| {
                            bar.child(select_toggle)
                                .child(divider())
                                .children(install)
                                .child(categories_button)
                                .child(status_button)
                                .child(favourite)
                                .children(combine)
                                .child(more_button)
                                .children(quick_uninstall)
                                .child(divider())
                                .child(done)
                        })
                        .when(nothing, |bar| {
                            bar.child(divider())
                                .child(
                                    Button::new("bulk-select-all")
                                        .small()
                                        .ghost()
                                        .rounded_full()
                                        .label(t("library.bulk.select_all"))
                                        .disabled(shown == 0)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.select_all(cx)),
                                        ),
                                )
                                .child(
                                    Button::new("bulk-done")
                                        .small()
                                        .outline()
                                        .rounded_full()
                                        .label(t("library.bulk.done"))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.end_selection(cx)),
                                        ),
                                )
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
        .dropdown_menu(move |mut menu, _, _| {
            for col in collections.iter() {
                let membership = Membership::of(col.inside, ids.len());
                let (ids, sid, name, add) = (
                    ids.clone(),
                    col.id.clone(),
                    col.name.clone(),
                    membership.adds(),
                );
                let mut row = PopupMenuItem::new(category_row_label(&name, membership, ids.len()))
                    .checked(membership == Membership::All);
                if let Membership::Some(_) = membership {
                    row = row.icon(IconName::Minus);
                } else if membership == Membership::None {
                    let glyph = irori_ui::categories::icon_for(
                        &CategoryRef::Smart(sid.clone()),
                        col.icon.as_deref(),
                    );
                    row = row.icon(glyph);
                }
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
                    let message = counted(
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
                        ids.len(),
                        &[("category", &name)],
                    );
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
                    let mut row =
                        PopupMenuItem::new(category_row_label(&name, membership, ids.len()))
                            .checked(membership == Membership::All);
                    if let Membership::Some(_) = membership {
                        row = row.icon(IconName::Minus);
                    }
                    menu = menu.item(row.on_click(move |_, window, cx| {
                        let message = counted(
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
                            ids.len(),
                            &[("category", &name)],
                        );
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
            menu = menu.separator();
            let view = view.clone();
            menu.item(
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
    folders: Vec<irori_core::settings::LibraryFolder>,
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
            // Group 1: Visibility & Metadata Details.
            {
                let ids = ctx.ids.clone();
                let all_hidden = ctx.all_hidden;
                menu = menu.item(
                    PopupMenuItem::new(if all_hidden {
                        t("library.bulk.unhide")
                    } else {
                        t("library.bulk.hide")
                    })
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
                        let message = counted(key, ids.len(), &[]);
                        edit_with_undo(
                            ids.to_vec(),
                            message,
                            move |u, ids| u.set_hidden_many(ids, on),
                            window,
                            cx,
                        )
                    }),
                );
            }
            {
                let details_view = ctx.view.clone();
                let details_ids = ctx.ids.clone();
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

            // Group 2: Library folder & Steam shortcuts.
            let has_move = !ctx.viewer && ctx.folders.len() > 1 && !ctx.removable.is_empty();
            let has_steam = !ctx.viewer && !ctx.for_steam.is_empty();
            if has_move || has_steam {
                menu = menu.separator();
            }
            if has_move {
                let folders = ctx.folders.clone();
                let games = ctx.removable.clone();
                menu = menu.submenu_with_icon(
                    Some(Icon::new(IconName::FolderInput)),
                    t("library.bulk.move"),
                    window,
                    cx,
                    move |mut sub, _, _| {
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
                let add_view = ctx.view.clone();
                let add_games = ctx.for_steam.clone();
                let count = ctx.for_steam.len().to_string();
                menu = menu.item(
                    PopupMenuItem::new(t_args("library.bulk.add_to_steam", &[("count", &count)]))
                        .icon(IconName::Gamepad2)
                        .on_click(move |_, window, cx| {
                            let games = add_games.to_vec();
                            let _ = add_view
                                .update(cx, |this, cx| this.add_picked_to_steam(games, window, cx));
                        }),
                );
                let rm_view = ctx.view.clone();
                let rm_games = ctx.for_steam.clone();
                let rm_label = t_args("library.bulk.remove_from_steam", &[("count", &count)]);
                menu = menu.item(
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

            // Group 3: Destructive actions (Remove from library / Uninstall).
            let has_remove = !ctx.viewer && !ctx.to_remove.remove.is_empty();
            let has_uninstall = !ctx.viewer && !ctx.removable.is_empty();
            if has_remove || has_uninstall {
                menu = menu.separator();
            }
            if has_remove {
                let rm_view = ctx.view.clone();
                let plan = ctx.to_remove.clone();
                let count = ctx.to_remove.remove.len().to_string();
                menu = menu.item(
                    danger_menu_item(
                        t_args("library.bulk.remove", &[("count", &count)]),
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
                let un_view = ctx.view.clone();
                let games = ctx.removable.clone();
                let count = ctx.removable.len().to_string();
                menu = menu.item(
                    danger_menu_item(
                        t_args("library.bulk.uninstall", &[("count", &count)]),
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

//! Bulk-selection action bar rendered over the library.

use super::*;

impl LibraryView {
    /// The bar over the library while selection mode is on.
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
        let details = self.details_button(ids.clone(), cx);
        let theme = cx.theme();
        let status: SharedString = match count {
            0 => t("library.bulk.none"),
            1 => t("library.bulk.count_one"),
            n => t_args("library.bulk.count_other", &[("count", &n.to_string())]),
        };
        let nothing = count == 0;
        let viewer = irori_ui::models::viewer_mode(cx);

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
        let uninstall = (!viewer && !removable.is_empty()).then(|| {
            let games = removable.clone();
            Button::new("bulk-uninstall")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Trash)
                .label(t_args(
                    "library.bulk.uninstall",
                    &[("count", &removable.len().to_string())],
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_uninstall(games.to_vec(), window, cx)
                }))
        });
        // Into another library folder (`iroriLibraryFolders`), when there is
        // one besides the default.
        let folders: Vec<_> = irori_ui::library_folders::all(cx)
            .into_iter()
            .filter(|f| !f.path.trim().is_empty())
            .collect();
        let move_to = (!viewer && folders.len() > 1 && !removable.is_empty()).then(|| {
            let games = removable.clone();
            Button::new("bulk-move")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::FolderInput)
                .label(t("library.bulk.move"))
                .tooltip(t("library.bulk.move_tooltip"))
                .dropdown_menu(move |mut menu, _, _| {
                    for folder in &folders {
                        let (games, folder) = (games.clone(), folder.clone());
                        menu = menu.item(
                            PopupMenuItem::new(irori_ui::library_folders::label(&folder)).on_click(
                                move |_, window, cx| {
                                    let ids =
                                        irori_ui::library_folders::movable(&games, &folder, cx);
                                    irori_ui::library_folders::confirm_move(
                                        ids,
                                        folder.clone(),
                                        window,
                                        cx,
                                    );
                                },
                            ),
                        );
                    }
                    menu
                })
        });
        let remove = (!viewer && !to_remove.remove.is_empty()).then(|| {
            let plan = to_remove.clone();
            Button::new("bulk-remove")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::ListX)
                .label(t_args(
                    "library.bulk.remove",
                    &[("count", &to_remove.remove.len().to_string())],
                ))
                .tooltip(t("library.bulk.remove_tooltip"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_remove((*plan).clone(), window, cx)
                }))
        });
        let steam = (!viewer && !for_steam.is_empty()).then(|| {
            let games = for_steam.clone();
            Button::new("bulk-steam")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Gamepad2)
                .label(t_args(
                    "library.bulk.add_to_steam",
                    &[("count", &for_steam.len().to_string())],
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add_picked_to_steam(games.to_vec(), window, cx)
                }))
        });
        let steam_remove = (!viewer && !for_steam.is_empty()).then(|| {
            let games = for_steam.clone();
            Button::new("bulk-steam-remove")
                .debug_selector(|| "bulk-steam-remove".into())
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::CircleMinus)
                .label(t_args(
                    "library.bulk.remove_from_steam",
                    &[("count", &for_steam.len().to_string())],
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_remove_from_steam(games.to_vec(), window, cx)
                }))
        });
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
        let category_ids = ids.clone();
        let view = cx.entity().downgrade();
        let categories_button = Button::new("bulk-categories")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::Layers)
            .label(t("library.bulk.collections"))
            .disabled(nothing)
            .dropdown_menu(move |mut menu, _, _| {
                for col in collections.iter() {
                    let membership = Membership::of(col.inside, category_ids.len());
                    let (ids, sid, name, add) = (
                        category_ids.clone(),
                        col.id.clone(),
                        col.name.clone(),
                        membership.adds(),
                    );
                    let mut row = PopupMenuItem::new(category_row_label(
                        &name,
                        membership,
                        category_ids.len(),
                    ))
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
                let new_keys: Vec<String> = category_ids.iter().map(GameId::key).collect();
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
                        let membership = Membership::of(*inside, category_ids.len());
                        let (ids, name, add) =
                            (category_ids.clone(), name.clone(), membership.adds());
                        let mut row = PopupMenuItem::new(category_row_label(
                            &name,
                            membership,
                            category_ids.len(),
                        ))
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
            });
        let status_ids = ids.clone();
        let status_button = Button::new("bulk-play-status")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::Flag)
            .label(irori_ui::play_status::title())
            .disabled(nothing)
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
                .disabled(nothing)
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
        let hide = Button::new("bulk-hide")
            .small()
            .ghost()
            .rounded_full()
            .icon(if all_hidden {
                IconName::Eye
            } else {
                IconName::EyeOff
            })
            .label(if all_hidden {
                t("library.bulk.unhide")
            } else {
                t("library.bulk.hide")
            })
            .disabled(nothing)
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
            });

        let is_dark = theme.mode.is_dark();
        let glass_bg = theme.popover.opacity(if is_dark { 0.95 } else { 0.98 });
        let glass_border = irori_ui::surface::hairline_strong(cx);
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
        let count_pill = h_flex()
            .flex_shrink_0()
            .items_center()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(theme.primary.opacity(if nothing { 0.08 } else { 0.16 }))
            .border_1()
            .border_color(theme.primary.opacity(if nothing { 0.2 } else { 0.36 }))
            .font_family(theme.mono_font_family.clone())
            .text_xs()
            .font_semibold()
            .text_color(if nothing {
                theme.muted_foreground
            } else {
                accent
            })
            .child(status);

        let has_manage_actions = install.is_some()
            || uninstall.is_some()
            || move_to.is_some()
            || remove.is_some()
            || steam.is_some()
            || steam_remove.is_some();
        let hairline = irori_ui::surface::hairline_color(cx);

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
                        .gap_2p5()
                        .px_3()
                        .py_2()
                        .max_w_full()
                        .rounded(rems(1.05))
                        .bg(glass_bg)
                        .text_color(theme.popover_foreground)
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
                        .child(count_pill)
                        .when(!nothing, |bar| {
                            bar.child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_wrap()
                                    .children(install)
                                    .children(uninstall)
                                    .children(move_to)
                                    .children(remove)
                                    .children(steam)
                                    .children(steam_remove)
                                    .when(has_manage_actions, |row| {
                                        row.child(
                                            div()
                                                .w(gpui_kit::px(1.))
                                                .h(rems(1.1))
                                                .mx_0p5()
                                                .bg(hairline),
                                        )
                                    })
                                    .child(categories_button)
                                    .child(status_button)
                                    .child(favourite)
                                    .child(hide)
                                    .child(details)
                                    .children(combine),
                            )
                        })
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .pl_2()
                                .border_l_1()
                                .border_color(hairline)
                                .child(
                                    Button::new("bulk-select-all")
                                        .small()
                                        .ghost()
                                        .rounded_full()
                                        .label(t("library.bulk.select_all"))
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
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}

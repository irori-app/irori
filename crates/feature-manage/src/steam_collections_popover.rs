//! Selective Steam collections import and bulk removal popovers for the
//! `Stores > Steam > Favourites & collections` card.

use std::collections::BTreeSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_steam::SteamCollectionsInfo;
use irori_ui::deals_steam_hooks::{
    SteamCollectionsRemoveSummary, SteamCollectionsSelection, SteamCollectionsSyncSnapshot,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hover_wash};
use irori_ui::toast::Toast;

use crate::common::{notify_error, notify_success};
use crate::steam_library::{import_result_text, steam_library_ops};

/// Ensure the imported/excluded sync snapshot is loaded once off the UI thread.
pub(crate) fn ensure_sync_snapshot(cx: &mut App) {
    let ops = steam_library_ops(cx);
    let needs = {
        let r = ops.read(cx);
        !r.sync_snapshot_loaded && !r.sync_snapshot_loading
    };
    if !needs {
        return;
    }
    refresh_sync_snapshot(cx);
}

pub(crate) fn refresh_sync_snapshot(cx: &mut App) {
    let ops = steam_library_ops(cx);
    ops.update(cx, |o, _| o.sync_snapshot_loading = true);
    let task = irori_ui::deals_steam_hooks::steam_collections_sync_snapshot(cx);
    cx.spawn(async move |cx| {
        let snap = task.await;
        cx.update(|cx| {
            ops.update(cx, |o, cx| {
                o.sync_snapshot_loading = false;
                o.sync_snapshot_loaded = true;
                o.apply_sync_snapshot(snap);
                cx.notify();
            });
        });
    })
    .detach();
}

pub(crate) fn sync_import_defaults(info: &SteamCollectionsInfo, cx: &mut App) {
    let ops = steam_library_ops(cx);
    let snap_loaded = ops.read(cx).sync_snapshot_loaded;
    let should_init = !ops.read(cx).import_initialized && info.known;
    if should_init {
        ops.update(cx, |o, _| {
            o.import_initialized = true;
            o.import_favs = info.favourites > 0 && !o.sync_snapshot.excluded_favourites;
            o.import_cols = info
                .collection_items
                .iter()
                .filter(|c| !o.sync_snapshot.excluded_collections.contains(&c.name))
                .map(|c| c.name.clone())
                .collect();
            if !snap_loaded {
                o.import_initialized = false;
            }
        });
    }
}

fn remove_result_text(s: &SteamCollectionsRemoveSummary) -> (bool, SharedString) {
    let cols = s.collections_deleted + s.collections_trimmed;
    if s.favourites_removed == 0 && cols == 0 {
        return (false, t("manage.steam_collections.remove_none"));
    }
    let fav = match s.favourites_removed {
        1 => t("manage.steam_collections.fav_one"),
        n => t_args(
            "manage.steam_collections.fav_other",
            &[("count", &n.to_string())],
        ),
    };
    let col = match cols {
        1 => t("manage.steam_collections.col_one"),
        n => t_args(
            "manage.steam_collections.col_other",
            &[("count", &n.to_string())],
        ),
    };
    (
        true,
        t_args(
            "manage.steam_collections.remove_done",
            &[("favourites", fav.as_ref()), ("collections", col.as_ref())],
        ),
    )
}

fn run_selected_import(selection: SteamCollectionsSelection, window: &mut Window, cx: &mut App) {
    let ops = steam_library_ops(cx);
    if ops.read(cx).importing_collections {
        return;
    }
    ops.update(cx, |o, cx| {
        o.importing_collections = true;
        cx.notify();
    });
    let task = irori_ui::deals_steam_hooks::import_steam_collections_selected(selection, cx);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = task.await;
        let _ = handle.update(cx, |_, window, cx| {
            ops.update(cx, |o, cx| {
                o.importing_collections = false;
                cx.notify();
            });
            match result {
                Ok(summary) => {
                    refresh_sync_snapshot(cx);
                    let (success, message) = import_result_text(&summary);
                    if success {
                        notify_success(message, window, cx);
                    } else {
                        Toast::info(message).push(window, cx);
                    }
                }
                Err(e) => notify_error(t("manage.steam_collections.import_failed"), &e, window, cx),
            }
        });
    })
    .detach();
}

fn run_selected_removal(selection: SteamCollectionsSelection, window: &mut Window, cx: &mut App) {
    let ops = steam_library_ops(cx);
    if ops.read(cx).removing_collections {
        return;
    }
    ops.update(cx, |o, cx| {
        o.removing_collections = true;
        cx.notify();
    });
    let task = irori_ui::deals_steam_hooks::remove_steam_collections(selection, cx);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = task.await;
        let _ = handle.update(cx, |_, window, cx| {
            ops.update(cx, |o, cx| {
                o.removing_collections = false;
                cx.notify();
            });
            match result {
                Ok(summary) => {
                    refresh_sync_snapshot(cx);
                    let (success, message) = remove_result_text(&summary);
                    if success {
                        notify_success(message, window, cx);
                    } else {
                        Toast::info(message).push(window, cx);
                    }
                }
                Err(e) => notify_error(t("manage.steam_collections.remove_failed"), &e, window, cx),
            }
        });
    })
    .detach();
}

fn checklist_row(
    id: ElementId,
    check_id: ElementId,
    label: SharedString,
    count: usize,
    checked: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let hover = hover_wash(cx);
    h_flex()
        .id(id)
        .w_full()
        .px_2()
        .py_1p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded_md()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, window, cx| on_toggle(window, cx))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(Checkbox::new(check_id).checked(checked))
                .child(div().flex_1().min_w_0().text_xs().truncate().child(label)),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(muted)
                .child(count.to_string()),
        )
        .into_any_element()
}

pub(crate) fn render_import_popover(
    info: &SteamCollectionsInfo,
    importing: bool,
    cx: &mut App,
) -> AnyElement {
    ensure_sync_snapshot(cx);
    sync_import_defaults(info, cx);
    let ops = steam_library_ops(cx);
    let can_pick = info.known && (info.favourites > 0 || !info.collection_items.is_empty());
    let disabled = importing || !info.steam_found;

    if !can_pick {
        return Button::new("steam-collections-import")
            .debug_selector(|| "steam-collections-import".into())
            .xsmall()
            .outline()
            .rounded_full()
            .icon(IconName::Download)
            .label(t("manage.steam_collections.import_now"))
            .loading(importing)
            .disabled(disabled)
            .on_click(|_, window, cx| {
                crate::steam_library::import_steam_collections(window, cx);
            })
            .into_any_element();
    }

    let items = info.collection_items.clone();
    let fav_count = info.favourites;
    let trigger = Button::new("steam-collections-import")
        .debug_selector(|| "steam-collections-import".into())
        .xsmall()
        .outline()
        .rounded_full()
        .icon(IconName::Download)
        .dropdown_caret(true)
        .label(t("manage.steam_collections.import_now"))
        .loading(importing)
        .disabled(disabled);

    Popover::new("steam-collections-import-popover")
        .anchor(Anchor::TopRight)
        .trigger(trigger)
        .content(move |_, _, cx| {
            let state = ops.read(cx);
            let import_favs = state.import_favs;
            let import_cols = state.import_cols.clone();
            let selected_count = usize::from(fav_count > 0 && import_favs) + import_cols.len();
            let all_names: BTreeSet<String> = items.iter().map(|i| i.name.clone()).collect();
            let hairline = hairline_color(cx);
            let muted = cx.theme().muted_foreground;

            let ops_all = ops.clone();
            let all_names_for_all = all_names.clone();
            let ops_none = ops.clone();
            let ops_confirm = ops.clone();
            let items_for_rows = items.clone();

            v_flex()
                .w(rems(18.5))
                .gap_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .child(t("manage.steam_collections.pick_title")),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new("steam-col-pick-all")
                                        .ghost()
                                        .xsmall()
                                        .label(t("manage.steam_collections.select_all"))
                                        .on_click(move |_, _, cx| {
                                            let names = all_names_for_all.clone();
                                            ops_all.update(cx, |o, cx| {
                                                o.import_favs = fav_count > 0;
                                                o.import_cols = names;
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("steam-col-pick-none")
                                        .ghost()
                                        .xsmall()
                                        .label(t("manage.steam_collections.select_none"))
                                        .on_click(move |_, _, cx| {
                                            ops_none.update(cx, |o, cx| {
                                                o.import_favs = false;
                                                o.import_cols.clear();
                                                cx.notify();
                                            });
                                        }),
                                ),
                        ),
                )
                .child(irori_ui::style::max_h_scroll(
                    "steam-col-import-list",
                    rems(14.0),
                    v_flex()
                        .w_full()
                        .gap_0p5()
                        .when(fav_count > 0, |list| {
                            let ops_fav = ops.clone();
                            list.child(checklist_row(
                                "steam-col-row-fav".into(),
                                "steam-col-chk-fav".into(),
                                t("manage.steam_collections.favourites_item"),
                                fav_count,
                                import_favs,
                                move |_, cx| {
                                    ops_fav.update(cx, |o, cx| {
                                        o.import_favs = !o.import_favs;
                                        cx.notify();
                                    });
                                },
                                cx,
                            ))
                        })
                        .children(items_for_rows.into_iter().enumerate().map(|(ix, col)| {
                            let checked = import_cols.contains(&col.name);
                            let name_toggle = col.name.clone();
                            let ops_row = ops.clone();
                            checklist_row(
                                ElementId::Name(format!("steam-col-row-{ix}").into()),
                                ElementId::Name(format!("steam-col-chk-{ix}").into()),
                                col.name.into(),
                                col.game_count,
                                checked,
                                move |_, cx| {
                                    let target = name_toggle.clone();
                                    ops_row.update(cx, |o, cx| {
                                        if !o.import_cols.remove(&target) {
                                            o.import_cols.insert(target);
                                        }
                                        cx.notify();
                                    });
                                },
                                cx,
                            )
                        })),
                ))
                .child(
                    h_flex()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(hairline)
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_xs().text_color(muted).child(t_args(
                            "manage.steam_collections.selected_count",
                            &[("count", &selected_count.to_string())],
                        )))
                        .child(
                            Button::new("steam-col-import-confirm")
                                .primary()
                                .xsmall()
                                .rounded_full()
                                .label(t("manage.steam_collections.import_selected"))
                                .disabled(selected_count == 0)
                                .on_click(move |_, window, cx| {
                                    let sel = {
                                        let r = ops_confirm.read(cx);
                                        SteamCollectionsSelection {
                                            favourites: fav_count > 0 && r.import_favs,
                                            collections: r.import_cols.clone(),
                                        }
                                    };
                                    run_selected_import(sel, window, cx);
                                }),
                        ),
                )
                .into_any_element()
        })
        .into_any_element()
}

pub(crate) fn render_remove_popover(cx: &mut App) -> Option<AnyElement> {
    let ops = steam_library_ops(cx);
    let (removing, snap): (bool, SteamCollectionsSyncSnapshot) = {
        let r = ops.read(cx);
        (r.removing_collections, r.sync_snapshot.clone())
    };
    if snap.imported_favourites == 0 && snap.imported_collections.is_empty() {
        return None;
    }

    let trigger = Button::new("steam-collections-remove")
        .debug_selector(|| "steam-collections-remove".into())
        .xsmall()
        .ghost()
        .rounded_full()
        .icon(IconName::Trash)
        .label(t("manage.steam_collections.remove_imported"))
        .loading(removing)
        .disabled(removing);

    Some(
        Popover::new("steam-collections-remove-popover")
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_, _, cx| {
                let state = ops.read(cx);
                let remove_favs = state.remove_favs;
                let remove_cols = state.remove_cols.clone();
                let imported_cols = state.sync_snapshot.imported_collections.clone();
                let imported_favs = state.sync_snapshot.imported_favourites;
                let selected_count =
                    usize::from(imported_favs > 0 && remove_favs) + remove_cols.len();
                let hairline = hairline_color(cx);
                let muted = cx.theme().muted_foreground;

                let all_names: BTreeSet<String> =
                    imported_cols.iter().map(|(n, _)| n.clone()).collect();
                let ops_all = ops.clone();
                let ops_none = ops.clone();
                let ops_confirm = ops.clone();

                v_flex()
                    .w(rems(18.5))
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(t("manage.steam_collections.remove_title")),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(
                                        Button::new("steam-col-rm-all")
                                            .ghost()
                                            .xsmall()
                                            .label(t("manage.steam_collections.select_all"))
                                            .on_click(move |_, _, cx| {
                                                let names = all_names.clone();
                                                ops_all.update(cx, |o, cx| {
                                                    o.remove_cols = names;
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("steam-col-rm-none")
                                            .ghost()
                                            .xsmall()
                                            .label(t("manage.steam_collections.select_none"))
                                            .on_click(move |_, _, cx| {
                                                ops_none.update(cx, |o, cx| {
                                                    o.remove_favs = false;
                                                    o.remove_cols.clear();
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.steam_collections.remove_hint")),
                    )
                    .child(irori_ui::style::max_h_scroll(
                        "steam-col-remove-list",
                        rems(14.0),
                        v_flex()
                            .w_full()
                            .gap_0p5()
                            .children(imported_cols.into_iter().enumerate().map(
                                |(ix, (name, count))| {
                                    let checked = remove_cols.contains(&name);
                                    let target = name.clone();
                                    let ops_row = ops.clone();
                                    checklist_row(
                                        ElementId::Name(format!("steam-col-rm-row-{ix}").into()),
                                        ElementId::Name(format!("steam-col-rm-chk-{ix}").into()),
                                        name.into(),
                                        count,
                                        checked,
                                        move |_, cx| {
                                            let key = target.clone();
                                            ops_row.update(cx, |o, cx| {
                                                if !o.remove_cols.remove(&key) {
                                                    o.remove_cols.insert(key);
                                                }
                                                cx.notify();
                                            });
                                        },
                                        cx,
                                    )
                                },
                            ))
                            .when(imported_favs > 0, |list| {
                                let ops_fav = ops.clone();
                                list.child(checklist_row(
                                    "steam-col-rm-row-fav".into(),
                                    "steam-col-rm-chk-fav".into(),
                                    t("manage.steam_collections.favourites_item"),
                                    imported_favs,
                                    remove_favs,
                                    move |_, cx| {
                                        ops_fav.update(cx, |o, cx| {
                                            o.remove_favs = !o.remove_favs;
                                            cx.notify();
                                        });
                                    },
                                    cx,
                                ))
                            }),
                    ))
                    .child(
                        h_flex()
                            .w_full()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().text_xs().text_color(muted).child(t_args(
                                "manage.steam_collections.selected_count",
                                &[("count", &selected_count.to_string())],
                            )))
                            .child(
                                Button::new("steam-col-remove-confirm")
                                    .danger()
                                    .xsmall()
                                    .rounded_full()
                                    .label(t("manage.steam_collections.remove_selected"))
                                    .disabled(selected_count == 0)
                                    .on_click(move |_, window, cx| {
                                        let sel = {
                                            let r = ops_confirm.read(cx);
                                            SteamCollectionsSelection {
                                                favourites: imported_favs > 0 && r.remove_favs,
                                                collections: r.remove_cols.clone(),
                                            }
                                        };
                                        run_selected_removal(sel, window, cx);
                                    }),
                            ),
                    )
                    .into_any_element()
            })
            .into_any_element(),
    )
}

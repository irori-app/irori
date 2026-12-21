//! Selective Steam collections import and bulk removal popovers for the
//! `Stores > Steam > Favourites & collections` card.

use std::collections::BTreeSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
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
use irori_ui::deals_steam_hooks::{
    SteamCollectionsRemoveSummary, SteamCollectionsSelection, SteamCollectionsSyncSnapshot,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::SteamCollectionsInfo;
use irori_ui::surface::hover_wash;
use irori_ui::theme::UiColors;
use irori_ui::toast::Toast;

use crate::common::{notify_error, notify_success};
use crate::steam_library::{fav_col_counts, import_result_text, steam_library_ops};

/// Ensure the imported/excluded sync snapshot is loaded once off the UI thread.
pub(crate) fn ensure_sync_snapshot(cx: &mut App) {
    let ops = steam_library_ops(cx);
    let r = ops.read(cx);
    if !r.sync_snapshot_loaded && !r.sync_snapshot_loading {
        refresh_sync_snapshot(cx);
    }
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
    if !ops.read(cx).import_initialized && info.known {
        ops.update(cx, |o, _| {
            o.import_initialized = snap_loaded;
            o.import_favs = info.favourites > 0 && !o.sync_snapshot.excluded_favourites;
            o.import_cols = info
                .collection_items
                .iter()
                .filter(|c| !o.sync_snapshot.excluded_collections.contains(&c.name))
                .map(|c| c.name.clone())
                .collect();
        });
    }
}

fn remove_result_text(s: &SteamCollectionsRemoveSummary) -> (bool, SharedString) {
    let cols = s.collections_deleted + s.collections_trimmed;
    if s.favourites_removed == 0 && cols == 0 {
        return (false, t("manage.steam_collections.remove_none"));
    }
    let (fav, col) = fav_col_counts(s.favourites_removed, cols);
    (
        true,
        t_args(
            "manage.steam_collections.remove_done",
            &[("favourites", fav.as_ref()), ("collections", col.as_ref())],
        ),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickerMode {
    Import,
    Remove,
}

fn run_selected_op(
    mode: PickerMode,
    selection: SteamCollectionsSelection,
    window: &mut Window,
    cx: &mut App,
) {
    let ops = steam_library_ops(cx);
    let busy = match mode {
        PickerMode::Import => ops.read(cx).importing_collections,
        PickerMode::Remove => ops.read(cx).removing_collections,
    };
    if busy {
        return;
    }
    ops.update(cx, |o, cx| {
        match mode {
            PickerMode::Import => o.importing_collections = true,
            PickerMode::Remove => o.removing_collections = true,
        }
        cx.notify();
    });
    let handle = window.window_handle();
    let task = match mode {
        PickerMode::Import => {
            let t = irori_ui::deals_steam_hooks::import_steam_collections_selected(selection, cx);
            cx.spawn(async move |_| t.await.map(|s| import_result_text(&s)))
        }
        PickerMode::Remove => {
            let t = irori_ui::deals_steam_hooks::remove_steam_collections(selection, cx);
            cx.spawn(async move |_| t.await.map(|s| remove_result_text(&s)))
        }
    };
    let err_title = match mode {
        PickerMode::Import => t("manage.steam_collections.import_failed"),
        PickerMode::Remove => t("manage.steam_collections.remove_failed"),
    };
    cx.spawn(async move |cx| {
        let result = task.await;
        let _ = handle.update(cx, |_, window, cx| {
            ops.update(cx, |o, cx| {
                match mode {
                    PickerMode::Import => o.importing_collections = false,
                    PickerMode::Remove => o.removing_collections = false,
                }
                cx.notify();
            });
            match result {
                Ok((true, msg)) => {
                    refresh_sync_snapshot(cx);
                    notify_success(msg, window, cx);
                }
                Ok((false, msg)) => {
                    refresh_sync_snapshot(cx);
                    Toast::info(msg).push(window, cx);
                }
                Err(e) => notify_error(err_title, &e, window, cx),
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

struct PickerChrome {
    popover_id: &'static str,
    title: SharedString,
    hint: Option<SharedString>,
    all_id: &'static str,
    none_id: &'static str,
    list_id: &'static str,
    row_prefix: &'static str,
    chk_prefix: &'static str,
    confirm_id: &'static str,
    confirm_label: SharedString,
    confirm_variant: ButtonVariant,
    fav_first: bool,
    select_all_includes_favs: bool,
}

fn render_picker_popover(
    mode: PickerMode,
    trigger: Button,
    chrome: PickerChrome,
    items: Option<(usize, Vec<(String, usize)>)>,
    cx: &mut App,
) -> AnyElement {
    let ops = steam_library_ops(cx);
    Popover::new(chrome.popover_id)
        .anchor(Anchor::TopRight)
        .trigger(trigger)
        .content(move |_, _, cx| {
            let state = ops.read(cx);
            let (fav_count, rows, sel_favs, sel_cols) = match (&items, mode) {
                (Some((favs, cols)), PickerMode::Import) => (
                    *favs,
                    cols.clone(),
                    state.import_favs,
                    state.import_cols.clone(),
                ),
                _ => (
                    state.sync_snapshot.imported_favourites,
                    state.sync_snapshot.imported_collections.clone(),
                    state.remove_favs,
                    state.remove_cols.clone(),
                ),
            };
            let selected_count = usize::from(fav_count > 0 && sel_favs) + sel_cols.len();
            let all_names: BTreeSet<String> = rows.iter().map(|(n, _)| n.clone()).collect();
            let c = UiColors::of(cx);

            let ops_all = ops.clone();
            let ops_none = ops.clone();
            let ops_confirm = ops.clone();
            let ops_fav = ops.clone();
            let include_favs = chrome.select_all_includes_favs;

            let fav_row = (fav_count > 0).then(|| {
                checklist_row(
                    ElementId::Name(format!("{}-fav", chrome.row_prefix).into()),
                    ElementId::Name(format!("{}-fav", chrome.chk_prefix).into()),
                    t("manage.steam_collections.favourites_item"),
                    fav_count,
                    sel_favs,
                    move |_, cx| {
                        ops_fav.update(cx, |o, cx| {
                            match mode {
                                PickerMode::Import => o.import_favs = !o.import_favs,
                                PickerMode::Remove => o.remove_favs = !o.remove_favs,
                            }
                            cx.notify();
                        });
                    },
                    cx,
                )
            });
            let col_rows: Vec<AnyElement> = rows
                .into_iter()
                .enumerate()
                .map(|(ix, (name, count))| {
                    let checked = sel_cols.contains(&name);
                    let target = name.clone();
                    let ops_row = ops.clone();
                    checklist_row(
                        ElementId::Name(format!("{}-{ix}", chrome.row_prefix).into()),
                        ElementId::Name(format!("{}-{ix}", chrome.chk_prefix).into()),
                        name.into(),
                        count,
                        checked,
                        move |_, cx| {
                            let key = target.clone();
                            ops_row.update(cx, |o, cx| {
                                let set = match mode {
                                    PickerMode::Import => &mut o.import_cols,
                                    PickerMode::Remove => &mut o.remove_cols,
                                };
                                if !set.remove(&key) {
                                    set.insert(key);
                                }
                                cx.notify();
                            });
                        },
                        cx,
                    )
                })
                .collect();

            v_flex()
                .w(rems(18.5))
                .gap_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_xs().font_semibold().child(chrome.title.clone()))
                        .child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new(chrome.all_id)
                                        .ghost()
                                        .xsmall()
                                        .label(t("manage.steam_collections.select_all"))
                                        .on_click(move |_, _, cx| {
                                            let names = all_names.clone();
                                            ops_all.update(cx, |o, cx| {
                                                match mode {
                                                    PickerMode::Import => {
                                                        if include_favs {
                                                            o.import_favs = fav_count > 0;
                                                        }
                                                        o.import_cols = names;
                                                    }
                                                    PickerMode::Remove => {
                                                        o.remove_cols = names;
                                                    }
                                                }
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    Button::new(chrome.none_id)
                                        .ghost()
                                        .xsmall()
                                        .label(t("manage.steam_collections.select_none"))
                                        .on_click(move |_, _, cx| {
                                            ops_none.update(cx, |o, cx| {
                                                match mode {
                                                    PickerMode::Import => {
                                                        o.import_favs = false;
                                                        o.import_cols.clear();
                                                    }
                                                    PickerMode::Remove => {
                                                        o.remove_favs = false;
                                                        o.remove_cols.clear();
                                                    }
                                                }
                                                cx.notify();
                                            });
                                        }),
                                ),
                        ),
                )
                .when_some(chrome.hint.clone(), |col, hint| {
                    col.child(div().text_xs().text_color(c.muted).child(hint))
                })
                .child(irori_ui::style::max_h_scroll(
                    chrome.list_id,
                    rems(14.0),
                    if chrome.fav_first {
                        v_flex()
                            .w_full()
                            .gap_0p5()
                            .children(fav_row)
                            .children(col_rows)
                    } else {
                        v_flex()
                            .w_full()
                            .gap_0p5()
                            .children(col_rows)
                            .children(fav_row)
                    },
                ))
                .child(
                    h_flex()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(c.hairline)
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_xs().text_color(c.muted).child(t_args(
                            "manage.steam_collections.selected_count",
                            &[("count", &selected_count.to_string())],
                        )))
                        .child(
                            Button::new(chrome.confirm_id)
                                .with_variant(chrome.confirm_variant)
                                .xsmall()
                                .rounded_full()
                                .label(chrome.confirm_label.clone())
                                .disabled(selected_count == 0)
                                .on_click(move |_, window, cx| {
                                    let sel = {
                                        let r = ops_confirm.read(cx);
                                        match mode {
                                            PickerMode::Import => SteamCollectionsSelection {
                                                favourites: fav_count > 0 && r.import_favs,
                                                collections: r.import_cols.clone(),
                                            },
                                            PickerMode::Remove => SteamCollectionsSelection {
                                                favourites: fav_count > 0 && r.remove_favs,
                                                collections: r.remove_cols.clone(),
                                            },
                                        }
                                    };
                                    run_selected_op(mode, sel, window, cx);
                                }),
                        ),
                )
                .into_any_element()
        })
        .into_any_element()
}

pub(crate) fn render_import_popover(
    info: &SteamCollectionsInfo,
    importing: bool,
    cx: &mut App,
) -> AnyElement {
    ensure_sync_snapshot(cx);
    sync_import_defaults(info, cx);
    let can_pick = info.known && (info.favourites > 0 || !info.collection_items.is_empty());
    let disabled = importing || !info.steam_found;
    let trigger = Button::new("steam-collections-import")
        .debug_selector(|| "steam-collections-import".into())
        .xsmall()
        .outline()
        .rounded_full()
        .icon(IconName::Download)
        .label(t("manage.steam_collections.import_now"))
        .loading(importing)
        .disabled(disabled);

    if !can_pick {
        return trigger
            .on_click(|_, window, cx| {
                crate::steam_library::import_steam_collections(window, cx);
            })
            .into_any_element();
    }

    let items: Vec<(String, usize)> = info
        .collection_items
        .iter()
        .map(|i| (i.name.clone(), i.game_count))
        .collect();
    render_picker_popover(
        PickerMode::Import,
        trigger.dropdown_caret(true),
        PickerChrome {
            popover_id: "steam-collections-import-popover",
            title: t("manage.steam_collections.pick_title"),
            hint: None,
            all_id: "steam-col-pick-all",
            none_id: "steam-col-pick-none",
            list_id: "steam-col-import-list",
            row_prefix: "steam-col-row",
            chk_prefix: "steam-col-chk",
            confirm_id: "steam-col-import-confirm",
            confirm_label: t("manage.steam_collections.import_selected"),
            confirm_variant: ButtonVariant::Primary,
            fav_first: true,
            select_all_includes_favs: true,
        },
        Some((info.favourites, items)),
        cx,
    )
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
    Some(render_picker_popover(
        PickerMode::Remove,
        trigger,
        PickerChrome {
            popover_id: "steam-collections-remove-popover",
            title: t("manage.steam_collections.remove_title"),
            hint: Some(t("manage.steam_collections.remove_hint")),
            all_id: "steam-col-rm-all",
            none_id: "steam-col-rm-none",
            list_id: "steam-col-remove-list",
            row_prefix: "steam-col-rm-row",
            chk_prefix: "steam-col-rm-chk",
            confirm_id: "steam-col-remove-confirm",
            confirm_label: t("manage.steam_collections.remove_selected"),
            confirm_variant: ButtonVariant::Danger,
            fav_first: false,
            select_all_includes_favs: false,
        },
        None,
        cx,
    ))
}

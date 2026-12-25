//! Concise Steam-style context menu for rows in the sidebar's Recent section:
//! mirrors the Library context menu (identity header, Play/Open/Game settings,
//! Favorites/Collections/Play status, a structured 3-group Manage > submenu,
//! and Remove from Recent + Uninstall footer).

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{App, Entity, SharedString, Styled as _, Window};
use irori_core::{ClientAction, GameId, GameInfo, StatusKind};
use irori_services::CategoryRef;
use irori_services::smart_categories::matches_rules_only;
use irori_ui::art::LruImageCache;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{MenuItemTone, danger_menu_item, styled_menu_item};
use irori_ui::{Route, backend, models, navigate};

use super::helpers::{self, MenuFlags, submenu};
use super::id_item_owned;
use super::recent_manage::{build_manage_submenu, identity_header};
use crate::ops;

fn readable_smart_categories(
    lib: &irori_ui::models::LibraryModel,
    id: &GameId,
) -> Vec<(String, String, IconName, bool)> {
    lib.user
        .categories_in_order()
        .into_iter()
        .filter_map(|(c, name)| {
            let CategoryRef::Smart(sid) = &c else {
                return None;
            };
            let cat = lib.user.smart_categories.get(sid)?;
            (!cat.is_unreadable()).then(|| {
                (
                    sid.clone(),
                    name,
                    irori_ui::categories::icon_for(&c, cat.look.icon.as_deref()),
                    irori_ui::categories::contains(&c, id, &lib.user, &lib.categories),
                )
            })
        })
        .collect()
}

/// Build the concise Steam-style context menu for a sidebar Recent game row.
pub(super) fn build_recent_menu(
    menu: PopupMenu,
    id: &GameId,
    images: Entity<LruImageCache>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let Some(game) = backend(cx).game(id) else {
        return menu;
    };
    let key = id.key();
    let (favourite, pinned, playtime_minutes, play_status, status_kind, collection_count) = {
        let lib = models(cx).library.read(cx);
        let status = models(cx).statuses.read(cx).kind(id);
        let smart_count = readable_smart_categories(lib, id)
            .into_iter()
            .filter(|(_, _, _, member)| *member)
            .count();
        let manual_count = lib
            .user
            .categories
            .values()
            .filter(|set| set.contains(&key))
            .count();
        (
            lib.is_favourite(id),
            lib.user.is_game_pinned(id, lib.snapshot.copies_of(id)),
            lib.playtime_minutes(id),
            lib.user.play_status(&key),
            status,
            smart_count + manual_count,
        )
    };
    let flags = MenuFlags::of(id, &game, cx);
    let playing = matches!(
        status_kind,
        Some(StatusKind::Playing | StatusKind::Launching)
    );
    let aid = Arc::new(id.clone());
    let rem = window.rem_size();
    let mut menu = menu
        .min_w(rem * 16.5)
        .max_w(rem * 21.5)
        .item(identity_header(
            game.clone(),
            favourite,
            playing,
            playtime_minutes,
            images,
        ))
        .separator();

    // 1. Primary actions: Play/Stop/Install, Open game page, Game settings.
    if !flags.viewer {
        menu = add_primary_action(menu, &aid, &game, playing, flags);
    }
    menu = menu.item(id_item_owned(
        &aid,
        t("game.menu.open_page"),
        IconName::Gamepad2,
        false,
        |id, _, cx| navigate(Route::Game(id), cx),
    ));
    if !flags.viewer
        && let Some(section) = ops::settings_section(id)
    {
        let i = Arc::clone(&aid);
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.game_settings"))
                .icon(IconName::Settings)
                .on_click(move |_, _, cx| ops::open_settings(&i, section, cx)),
        );
    }
    if helpers::offers_romm_sync(id, flags.viewer, irori_ui::hooks::romm_configured(cx)) {
        menu = menu.item(helpers::sync_romm_item());
    }

    // 2. Organize: Favorites, Collections >, Play status >.
    menu = menu.separator();
    let i = Arc::clone(&aid);
    let fav_label = t(if favourite {
        "game.menu.remove_favourite"
    } else {
        "game.hero.add_favourite"
    });
    let mut star = Icon::new(if favourite {
        IconName::StarFill
    } else {
        IconName::Star
    });
    if favourite {
        star = star.text_color(cx.theme().warning);
    }
    menu = menu.item(
        PopupMenuItem::new(fav_label)
            .icon(star)
            .on_click(move |_, _, cx| ops::set_favourite(&i, !favourite, cx)),
    );
    let pin_id = Arc::clone(&aid);
    menu = menu.item(
        PopupMenuItem::new(t(if pinned {
            "game.menu.unpin_sidebar"
        } else {
            "game.menu.pin_sidebar"
        }))
        .icon(if pinned {
            IconName::PinOff
        } else {
            IconName::Pin
        })
        .on_click(move |_, _, cx| {
            let (b, id) = (backend(cx), (*pin_id).clone());
            irori_ui::state::run_infallible(cx, async move {
                b.userdata.set_game_pinned(&id, !pinned);
            })
            .detach();
        }),
    );
    let col_id = Arc::clone(&aid);
    let collections_label = if collection_count > 0 {
        t_args(
            "game.menu.collections_count",
            &[("count", &collection_count.to_string())],
        )
    } else {
        t("game.menu.collections")
    };
    menu = submenu(
        menu,
        IconName::Layers,
        collections_label,
        window,
        cx,
        move |sub, _, cx| build_collections_submenu(sub, &col_id, cx),
    );
    let i = Arc::clone(&aid);
    let (status_label, status_icon) = match play_status {
        Some(st) => (
            t_args(
                "game.menu.play_status_current",
                &[("status", irori_ui::play_status::label(st).as_ref())],
            ),
            Icon::new(irori_ui::play_status::icon(st))
                .text_color(irori_ui::play_status::color(st, cx)),
        ),
        None => (irori_ui::play_status::title(), Icon::new(IconName::Flag)),
    };
    let sub = PopupMenu::build(window, cx, move |sub, _, cx| {
        irori_ui::play_status::menu(sub, &i, cx)
    });
    menu = menu.item(PopupMenuItem::submenu(status_label, sub).icon(status_icon));

    // 3. Manage > submenu matching Library's 3-group structure.
    let (manage_id, manage_game) = (Arc::clone(&aid), game.clone());
    menu = submenu(
        menu.separator(),
        IconName::Settings2,
        t("game.menu.manage"),
        window,
        cx,
        move |sub, window, cx| {
            build_manage_submenu(sub, &manage_id, &manage_game, flags, window, cx)
        },
    );

    // 4. Footer: Remove from Recent (unpinned rows only) + Uninstall (danger).
    let uninstall = helpers::uninstall_danger_item(&aid, &game, flags);
    if !pinned || uninstall.is_some() {
        menu = menu.separator();
    }
    if !pinned {
        let i = Arc::clone(&aid);
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.remove_from_recent"))
                .icon(IconName::Minus)
                .on_click(move |_, _, cx| {
                    let (b, id) = (backend(cx), (*i).clone());
                    irori_ui::state::run_infallible(cx, async move {
                        b.userdata.remove_recent(&id);
                    })
                    .detach();
                }),
        );
    }
    if let Some(item) = uninstall {
        menu = menu.item(item);
    }
    menu
}

fn primary_item(
    id: &Arc<GameId>,
    label: SharedString,
    icon: IconName,
    disabled: bool,
    on_click: fn(&GameId, &mut Window, &mut App),
) -> PopupMenuItem {
    let i = Arc::clone(id);
    styled_menu_item(label, icon, MenuItemTone::Primary, None, disabled)
        .on_click(move |_, window, cx| on_click(&i, window, cx))
}

fn add_primary_action(
    menu: PopupMenu,
    id: &Arc<GameId>,
    game: &GameInfo,
    playing: bool,
    flags: MenuFlags,
) -> PopupMenu {
    if playing {
        let i = Arc::clone(id);
        return menu.item(
            danger_menu_item(t("game.action.stop"), IconName::Square, false)
                .on_click(move |_, window, cx| ops::stop(&i, window, cx).detach()),
        );
    }
    if game.is_installed {
        return menu.item(primary_item(
            id,
            t("game.action.play"),
            IconName::Play,
            !flags.playable,
            |id, window, cx| irori_ui::hooks::play_game(id.clone(), window, cx),
        ));
    }
    if flags.client || flags.ubisoft_launcher {
        let store = helpers::client_store_name(&id.runner, flags.ubisoft_launcher);
        return menu.item(primary_item(
            id,
            t_args("game.menu.install_in_client", &[("store", store)]),
            IconName::Download,
            false,
            |id, window, cx| ops::client_action(id, ClientAction::Install, window, cx),
        ));
    }
    if flags.manages_installs && !flags.sideload {
        return menu.item(primary_item(
            id,
            t("game.common.install_ellipsis"),
            IconName::Download,
            !flags.idle,
            ops::install,
        ));
    }
    menu
}

fn build_collections_submenu(mut menu: PopupMenu, id: &GameId, cx: &App) -> PopupMenu {
    let key = id.key();
    let (smart_entries, manual_entries) = {
        let lib = models(cx).library.read(cx);
        let manual: Vec<(String, bool)> = lib
            .user
            .categories
            .iter()
            .map(|(name, set)| (name.clone(), set.contains(&key)))
            .collect();
        (readable_smart_categories(lib, id), manual)
    };

    if smart_entries.is_empty() && manual_entries.is_empty() {
        return menu.label(t("game.menu.no_collections"));
    }
    for (sid, name, icon, is_member) in smart_entries {
        let game_id = id.clone();
        menu = menu.item(
            PopupMenuItem::new(name)
                .icon(icon)
                .checked(is_member)
                .on_click(move |_, _, cx| {
                    let b = backend(cx);
                    let by_rules = {
                        let lib = models(cx).library.read(cx);
                        let inputs = b.category_inputs();
                        let today = chrono::Local::now().date_naive();
                        lib.user.smart_categories.get(&sid).is_some_and(|cat| {
                            matches_rules_only(
                                cat,
                                &lib.snapshot,
                                &lib.user,
                                &inputs,
                                &game_id,
                                today,
                                &chrono::Local,
                            )
                        })
                    };
                    let (ids, sid) = (vec![game_id.clone()], sid.clone());
                    irori_ui::state::run_infallible(cx, async move {
                        if is_member {
                            b.remove_from_smart_category_many(&sid, &ids, |_| by_rules);
                        } else {
                            b.add_to_smart_category_many(&sid, &ids, |_| !by_rules);
                        }
                    })
                    .detach();
                }),
        );
    }
    if !manual_entries.is_empty() {
        menu = menu.separator();
        for (name, is_member) in manual_entries {
            let (game_id, cat_name) = (id.clone(), name.clone());
            menu = menu.item(PopupMenuItem::new(name).checked(is_member).on_click(
                move |_, _, cx| {
                    let (b, ids, cat_name) = (backend(cx), vec![game_id.clone()], cat_name.clone());
                    irori_ui::state::run_infallible(cx, async move {
                        b.userdata.set_category_many(&ids, &cat_name, !is_member);
                    })
                    .detach();
                },
            ));
        }
    }
    menu
}

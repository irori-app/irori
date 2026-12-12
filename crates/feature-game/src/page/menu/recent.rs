//! Concise Steam-style context menu for rows in the sidebar's Recent section:
//! mirrors the Library context menu (identity header, Play/Open/Game settings,
//! Favorites/Collections/Play status, a structured 3-group Manage > submenu,
//! and Remove from Recent + Uninstall footer).

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{App, Entity, Styled as _, Window};
use irori_core::{ClientAction, GameId, GameInfo, Runner, StatusKind};
use irori_services::CategoryRef;
use irori_services::smart_categories::matches_rules_only;
use irori_ui::art::LruImageCache;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{MenuItemTone, danger_menu_item, styled_menu_item};
use irori_ui::{Route, backend, models, navigate};

use super::helpers::submenu;
use super::idle;
use super::recent_manage::{build_manage_submenu, identity_header};
use crate::state::{ActionInputs, PrimaryAction};
use crate::{manage, ops};

#[derive(Clone, Copy)]
pub(super) struct ManageFlags {
    pub(super) viewer: bool,
    pub(super) idle: bool,
    pub(super) playable: bool,
    pub(super) hidden: bool,
    pub(super) manages_installs: bool,
    pub(super) client: bool,
    pub(super) ubisoft_launcher: bool,
    pub(super) sideload: bool,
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
    let (favourite, hidden, playtime_minutes, play_status, status_kind, collection_count) = {
        let lib = models(cx).library.read(cx);
        let status = models(cx).statuses.read(cx).kind(id);
        let smart_count = lib
            .user
            .categories_in_order()
            .into_iter()
            .filter(|(c, _)| match c {
                CategoryRef::Smart(sid) => {
                    lib.user
                        .smart_categories
                        .get(sid)
                        .is_some_and(|cat| !cat.is_unreadable())
                        && irori_ui::categories::contains(c, id, &lib.user, &lib.categories)
                }
                CategoryRef::Manual(_) => false,
            })
            .count();
        let manual_count = lib
            .user
            .categories
            .values()
            .filter(|set| set.contains(&key))
            .count();
        (
            lib.is_favourite(id),
            lib.is_hidden(id),
            lib.playtime_minutes(id),
            lib.user.play_status(&key),
            status,
            smart_count + manual_count,
        )
    };
    let viewer = irori_ui::models::viewer_mode(cx);
    let is_idle = idle(&game, cx);
    let playing = matches!(
        status_kind,
        Some(StatusKind::Playing | StatusKind::Launching)
    );
    let playable = matches!(
        PrimaryAction::from_inputs(&ActionInputs::from_game(
            &game,
            status_kind,
            &models(cx).downloads.read(cx).queue,
            false,
        )),
        PrimaryAction::Play | PrimaryAction::Update
    );
    let manages_installs = backend(cx).store_manages_installs(id.runner);
    let client = id.runner == Runner::Steam && !manages_installs;
    let ubisoft_launcher = id.runner == Runner::Launchers && id.app_name.starts_with("ubisoft:");
    let sideload = id.runner == Runner::Sideload;
    let flags = ManageFlags {
        viewer,
        idle: is_idle,
        playable,
        hidden,
        manages_installs,
        client,
        ubisoft_launcher,
        sideload,
    };

    let rem = window.rem_size();
    let mut menu = menu.min_w(rem * 16.5).max_w(rem * 21.5);

    // 0. Identity mini-header.
    menu = menu
        .item(identity_header(
            game.clone(),
            favourite,
            playing,
            playtime_minutes,
            images,
        ))
        .separator();

    // 1. Primary actions: Play/Stop/Install, Open game page, Game settings.
    if !viewer {
        menu = add_primary_action(menu, id, &game, playing, flags);
    }
    {
        let i = id.clone();
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.open_page"))
                .icon(IconName::Gamepad2)
                .on_click(move |_, _, cx| navigate(Route::Game(i.clone()), cx)),
        );
    }
    if !viewer && let Some(section) = ops::settings_section(id) {
        let i = id.clone();
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.game_settings"))
                .icon(IconName::Settings)
                .on_click(move |_, _, cx| ops::open_settings(&i, section, cx)),
        );
    }
    if super::helpers::offers_romm_sync(id, viewer, irori_ui::hooks::romm_configured(cx)) {
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.sync_romm"))
                .icon(IconName::RefreshCw)
                .on_click(|_, window, cx| super::helpers::sync_romm(window, cx)),
        );
    }

    // 2. Organize: Favorites, Collections >, Play status >.
    menu = menu.separator();
    {
        let i = id.clone();
        let label = if favourite {
            t("game.menu.remove_favourite")
        } else {
            t("game.hero.add_favourite")
        };
        let mut star = Icon::new(if favourite {
            IconName::StarFill
        } else {
            IconName::Star
        });
        if favourite {
            star = star.text_color(cx.theme().warning);
        }
        menu = menu.item(
            PopupMenuItem::new(label)
                .icon(star)
                .on_click(move |_, _, cx| ops::set_favourite(&i, !favourite, cx)),
        );
    }
    {
        let col_id = id.clone();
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
    }
    {
        let i = id.clone();
        let status_label = match play_status {
            Some(st) => {
                let name = irori_ui::play_status::label(st);
                t_args(
                    "game.menu.play_status_current",
                    &[("status", name.as_ref())],
                )
            }
            None => irori_ui::play_status::title(),
        };
        let status_icon = match play_status {
            Some(st) => Icon::new(irori_ui::play_status::icon(st))
                .text_color(irori_ui::play_status::color(st, cx)),
            None => Icon::new(IconName::Flag),
        };
        let sub = PopupMenu::build(window, cx, move |sub, _, cx| {
            irori_ui::play_status::menu(sub, &i, cx)
        });
        menu = menu.item(PopupMenuItem::submenu(status_label, sub).icon(status_icon));
    }

    // 3. Manage > submenu matching Library's 3-group structure.
    let manage_id = id.clone();
    let manage_game = game.clone();
    menu = menu.separator();
    menu = submenu(
        menu,
        IconName::Settings2,
        t("game.menu.manage"),
        window,
        cx,
        move |sub, window, cx| {
            build_manage_submenu(sub, &manage_id, &manage_game, flags, window, cx)
        },
    );

    // 4. Footer: Remove from Recent + Uninstall (danger), matching Library.
    let i = id.clone();
    menu = menu.separator().item(
        PopupMenuItem::new(t("game.menu.remove_from_recent"))
            .icon(IconName::Minus)
            .on_click(move |_, _, cx| {
                let b = backend(cx);
                let id = i.clone();
                irori_ui::state::run_infallible(cx, async move { b.userdata.remove_recent(&id) })
                    .detach();
            }),
    );
    if !flags.viewer && game.is_installed && (flags.client || flags.ubisoft_launcher) {
        let i = id.clone();
        let store = if flags.ubisoft_launcher {
            "Ubisoft Connect"
        } else {
            id.runner.store_name()
        };
        menu = menu.item(
            danger_menu_item(
                t_args("game.menu.uninstall_in_client", &[("store", store)]),
                IconName::Trash,
                !flags.idle,
            )
            .on_click(move |_, window, cx| {
                ops::client_action(&i, ClientAction::Uninstall, window, cx)
            }),
        );
    } else if !flags.viewer
        && (game.is_installed || flags.sideload)
        && flags.manages_installs
        && (id.runner != Runner::Emulation || game.installable)
    {
        let i = id.clone();
        menu = menu.item(
            danger_menu_item(t("game.menu.uninstall"), IconName::Trash, !flags.idle).on_click(
                move |_, window, cx| manage::open_uninstall_dialog(i.clone(), window, cx),
            ),
        );
    }
    menu
}

fn add_primary_action(
    menu: PopupMenu,
    id: &GameId,
    game: &Arc<GameInfo>,
    playing: bool,
    flags: ManageFlags,
) -> PopupMenu {
    if playing {
        let i = id.clone();
        menu.item(
            danger_menu_item(t("game.action.stop"), IconName::Square, false)
                .on_click(move |_, window, cx| ops::stop(&i, window, cx).detach()),
        )
    } else if game.is_installed {
        let i = id.clone();
        menu.item(
            styled_menu_item(
                t("game.action.play"),
                IconName::Play,
                MenuItemTone::Primary,
                None,
                !flags.playable,
            )
            .on_click(move |_, window, cx| irori_ui::hooks::play_game(i.clone(), window, cx)),
        )
    } else if flags.client {
        let i = id.clone();
        menu.item(
            styled_menu_item(
                t_args(
                    "game.menu.install_in_client",
                    &[("store", id.runner.store_name())],
                ),
                IconName::Download,
                MenuItemTone::Primary,
                None,
                false,
            )
            .on_click(move |_, window, cx| {
                ops::client_action(&i, ClientAction::Install, window, cx)
            }),
        )
    } else if flags.ubisoft_launcher {
        let i = id.clone();
        menu.item(
            styled_menu_item(
                t_args(
                    "game.menu.install_in_client",
                    &[("store", "Ubisoft Connect")],
                ),
                IconName::Download,
                MenuItemTone::Primary,
                None,
                false,
            )
            .on_click(move |_, window, cx| {
                ops::client_action(&i, ClientAction::Install, window, cx)
            }),
        )
    } else if flags.manages_installs && !flags.sideload {
        let i = id.clone();
        menu.item(
            styled_menu_item(
                t("game.common.install_ellipsis"),
                IconName::Download,
                MenuItemTone::Primary,
                None,
                !flags.idle,
            )
            .on_click(move |_, window, cx| ops::install(&i, window, cx)),
        )
    } else {
        menu
    }
}

struct SmartMenuEntry {
    id: String,
    name: String,
    icon: IconName,
    member: bool,
}

fn build_collections_submenu(mut menu: PopupMenu, id: &GameId, cx: &App) -> PopupMenu {
    let key = id.key();
    let (smart_entries, manual_entries) = {
        let lib = models(cx).library.read(cx);
        let smart: Vec<SmartMenuEntry> = lib
            .user
            .categories_in_order()
            .into_iter()
            .filter_map(|(c, name)| {
                let CategoryRef::Smart(sid) = &c else {
                    return None;
                };
                let cat = lib.user.smart_categories.get(sid)?;
                if cat.is_unreadable() {
                    return None;
                }
                let member = irori_ui::categories::contains(&c, id, &lib.user, &lib.categories);
                let icon = irori_ui::categories::icon_for(&c, cat.look.icon.as_deref());
                Some(SmartMenuEntry {
                    id: sid.clone(),
                    name,
                    icon,
                    member,
                })
            })
            .collect();
        let manual: Vec<(String, bool)> = lib
            .user
            .categories
            .iter()
            .map(|(name, set)| (name.clone(), set.contains(&key)))
            .collect();
        (smart, manual)
    };

    if smart_entries.is_empty() && manual_entries.is_empty() {
        return menu.label(t("game.menu.no_collections"));
    }
    for SmartMenuEntry {
        id: sid,
        name,
        icon,
        member: is_member,
    } in smart_entries
    {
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
                    let ids = vec![game_id.clone()];
                    let sid = sid.clone();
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
            let game_id = id.clone();
            let cat_name = name.clone();
            menu = menu.item(PopupMenuItem::new(name).checked(is_member).on_click(
                move |_, _, cx| {
                    let b = backend(cx);
                    let ids = vec![game_id.clone()];
                    let cat_name = cat_name.clone();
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

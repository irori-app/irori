//! The game's "More actions" menu. The same builder serves the game page
//! dropdown and other features' context menus, so every entry point offers
//! the same commands with the same labels and enabled states.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Entity, Pixels, WeakEntity, Window};
use irori_core::{ClientAction, GameId, GameInfo, InstallPlatform, Runner};
use irori_services::LaunchParams;
use irori_ui::art::LruImageCache;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::{GamePage, GamePageEvent};
use crate::state::{ActionInputs, PrimaryAction};
use crate::{install, manage, ops, redmod};

/// Optional context for [`build_menu`].
#[derive(Default)]
pub(crate) struct MenuOptions {
    pub(crate) shortcuts_exist: Option<bool>,
    pub(crate) store_url: Option<String>,
    pub(crate) page: Option<WeakEntity<GamePage>>,
    pub(crate) anchor_bottom: Option<Pixels>,
}

/// Append every game command for `id` to `menu`. Use it as the builder of a
/// `DropdownMenu` or `ContextMenu` anywhere a game is shown.
pub fn game_menu(menu: PopupMenu, id: &GameId, window: &mut Window, cx: &mut App) -> PopupMenu {
    build_menu(menu, id, MenuOptions::default(), window, cx)
}

/// Concise Steam-style context menu for rows in the sidebar's Recent section.
pub fn recent_game_menu(
    menu: PopupMenu,
    id: &GameId,
    images: Entity<LruImageCache>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    recent::build_recent_menu(menu, id, images, window, cx)
}

/// One-off launch variants offered next to Play: label key, icon, params.
pub(super) const PLAY_VARIANTS: [(&str, IconName, LaunchParamsFn); 2] = [
    ("game.menu.play_verbose", IconName::ScrollText, verbose),
    (
        "game.menu.play_skip_update",
        IconName::FastForward,
        skip_update_check,
    ),
];

pub(super) type LaunchParamsFn = fn(LaunchParams) -> LaunchParams;

fn verbose(p: LaunchParams) -> LaunchParams {
    LaunchParams { verbose: true, ..p }
}

fn skip_update_check(p: LaunchParams) -> LaunchParams {
    LaunchParams {
        skip_version_check: true,
        ..p
    }
}

/// Launch through the page when there is one (so it shows "Launching…"),
/// else directly.
fn launch(
    page: Option<&WeakEntity<GamePage>>,
    id: &GameId,
    params: LaunchParams,
    window: &mut Window,
    cx: &mut App,
) {
    match page.and_then(|p| p.upgrade()) {
        Some(page) => page.update(cx, |p, cx| p.play_with(params, window, cx)),
        None => ops::play_with(id, params, window, cx).detach(),
    }
}

fn idle(game: &GameInfo, cx: &App) -> bool {
    let m = models(cx);
    let status = m.statuses.read(cx).kind(&game.id());
    let queue = &m.downloads.read(cx).queue;
    let inputs = ActionInputs::from_game(game, status, queue, false);
    PrimaryAction::from_inputs(&inputs).is_idle()
}

/// `page` is the game page the menu belongs to; page-only entries (edit,
/// categories) need it.
pub(crate) fn build_menu(
    mut menu: PopupMenu,
    id: &GameId,
    options: MenuOptions,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let MenuOptions {
        shortcuts_exist,
        store_url,
        page,
        anchor_bottom,
    } = options;
    let Some(game) = backend(cx).game(id) else {
        return menu;
    };
    let max_h = menu_max_height(
        irori_ui::style::visible_bounds(window),
        anchor_bottom,
        window.rem_size(),
    );
    // Grouped into submenus, the menu fits without scrolling; only the
    // Copies list, which can be long, scrolls.
    let idle = idle(&game, cx);
    let viewer = irori_ui::models::viewer_mode(cx);
    let sideload = id.runner == Runner::Sideload;
    let is_romm = crate::is_romm_game(id);
    let hidden = models(cx).library.read(cx).is_hidden(id);
    let item = |key: &str, icon: IconName| PopupMenuItem::new(t(key)).icon(icon);

    let manages_installs = backend(cx).store_manages_installs(id.runner);
    let client = id.runner == Runner::Steam && !manages_installs;
    let ubisoft_launcher = id.runner == Runner::Launchers && id.app_name.starts_with("ubisoft:");
    let in_client = |key: &str, icon: IconName| {
        PopupMenuItem::new(t_args(key, &[("store", id.runner.store_name())])).icon(icon)
    };
    // Folders and pages to open, gathered into one group.
    let mut open = Vec::new();
    let mut has_leading = false;
    if viewer {
        if game.is_installed {
            let i = id.clone();
            open.push(
                item("game.menu.open_install_folder", IconName::FolderOpen)
                    .disabled(game.install_path().is_none())
                    .on_click(move |_, window, cx| ops::open_install_folder(&i, window, cx)),
            );
            if id.runner.manages_installs() {
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.diagnostics", IconName::Stethoscope).on_click(
                        move |_, window, cx| crate::open_diagnostics(i.clone(), window, cx),
                    ),
                );
                has_leading = true;
            }
        }
    } else if !game.is_installed && client {
        if page.is_none() {
            has_leading = true;
            let i = id.clone();
            menu = menu.item(
                in_client("game.menu.install_in_client", IconName::Download).on_click(
                    move |_, window, cx| ops::client_action(&i, ClientAction::Install, window, cx),
                ),
            );
        }
        if super::prepare_strip::menu_offers_windows_bottle(&game, page.as_ref(), cx) {
            has_leading = true;
            let i = id.clone();
            menu = menu.item(
                item("game.menu.install_in_bottle", IconName::Package)
                    .on_click(move |_, window, cx| ops::install_in_bottle(&i, window, cx)),
            );
        }
    } else if !game.is_installed && ubisoft_launcher {
        if page.is_none() {
            has_leading = true;
            let i = id.clone();
            menu = menu.item(
                PopupMenuItem::new(t_args(
                    "game.menu.install_in_client",
                    &[("store", "Ubisoft Connect")],
                ))
                .icon(IconName::Download)
                .on_click(move |_, window, cx| {
                    ops::client_action(&i, ClientAction::Install, window, cx)
                }),
            );
        }
    } else if !game.is_installed {
        if sideload && game.browser_url.is_none() {
            has_leading = true;
            let i = id.clone();
            menu = menu.item(
                item("game.menu.locate_program", IconName::FolderSearch)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::locate_program(&i, window, cx)),
            );
        }
        if !sideload && manages_installs {
            let mut added_top = false;
            if page.is_none() {
                has_leading = true;
                added_top = true;
                let i = id.clone();
                menu = menu.item(
                    item("game.common.install_ellipsis", IconName::Download)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            install::open_install_sheet(i.clone(), window, cx)
                        }),
                );
            }
            if id.runner != Runner::Steam && !is_romm {
                has_leading = true;
                added_top = true;
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.import", IconName::FolderInput)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            manage::open_import_dialog(i.clone(), window, cx)
                        }),
                );
            }
            // Steam starts Irori for the shortcut, which offers the install.
            if game.installable {
                has_leading = true;
                if added_top {
                    menu = menu.separator();
                }
                let i = id.clone();
                menu = menu.item(item("game.menu.add_to_steam", IconName::Gamepad2).on_click(
                    move |_, window, cx| ops::add_shortcuts(&i, true, window, cx).detach(),
                ));
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.remove_from_steam", IconName::CircleMinus).on_click(
                        move |_, window, cx| ops::remove_from_steam(&i, window, cx).detach(),
                    ),
                );
            }
        }
    } else {
        has_leading = true;
        let playable = matches!(
            PrimaryAction::from_inputs(&ActionInputs::from_game(
                &game,
                models(cx).statuses.read(cx).kind(id),
                &models(cx).downloads.read(cx).queue,
                false,
            )),
            PrimaryAction::Play | PrimaryAction::Update
        );
        let page_entity = page.as_ref().and_then(|p| p.upgrade());
        let needs_prepare = page_entity
            .as_ref()
            .is_some_and(|p| p.read(cx).needs_prepare);
        if let Some(page_ent) = &page_entity {
            menu =
                helpers::append_play_with_submenu(menu, id, &game, page_ent, playable, window, cx);
        } else {
            // Context menus (library, sidebar): show launch variants flat at the top.
            // Steam starts its games itself: no Irori logs or update check.
            let variants = if id.runner.manages_installs() {
                &PLAY_VARIANTS[..]
            } else {
                &[]
            };
            for &(label, icon, params) in variants {
                let i = id.clone();
                let page = page.clone();
                menu = menu.item(item(label, icon).disabled(!playable).on_click(
                    move |_, window, cx| {
                        launch(
                            page.as_ref(),
                            &i,
                            params(LaunchParams::default()),
                            window,
                            cx,
                        )
                    },
                ));
            }
            if irori_runtime::sandbox::applies_to(id.runner) && game.browser_url.is_none() {
                let (i, page, cfg) = (id.clone(), page.clone(), backend(cx).sandbox_of(id));
                menu = menu.item(
                    item("game.menu.play_sandboxed", IconName::ShieldCheck)
                        .disabled(!playable)
                        .on_click(move |_, window, cx| {
                            let p = super::sandbox::run_sandboxed_params(cfg, None);
                            launch(page.as_ref(), &i, p, window, cx)
                        }),
                );
            }
            menu = irori_ui::user_actions::menu_items(menu, id, true, cx);
            if id.runner == Runner::Emulation {
                let i = id.clone();
                menu = menu.item(item("game.play_with.menu", IconName::Joystick).on_click(
                    move |_, window, cx| crate::open_play_with_dialog(i.clone(), window, cx),
                ));
            }
            menu = menu.separator();
        }

        let mut manage = Vec::new();
        if id.runner.manages_installs()
            && id.runner != Runner::Emulation
            && game.browser_url.is_none()
            && game
                .installed_platform()
                .is_none_or(|p| p == InstallPlatform::Windows)
        {
            let i = id.clone();
            let label = if needs_prepare {
                "game.menu.prepare_first_launch"
            } else {
                "game.menu.rerun_setup"
            };
            manage.push(item(label, IconName::Wrench).disabled(!idle).on_click(
                move |_, window, cx| {
                    ops::prepare_game(&i, window, cx).detach();
                },
            ));
            if matches!(
                id.runner,
                Runner::Itch | Runner::GameJolt | Runner::Zoom | Runner::Sideload
            ) {
                let i = id.clone();
                manage.push(
                    item("game.menu.bundled_prerequisites", IconName::Package)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            crate::prepare_sheet::open_bundled_redists_sheet(i.clone(), window, cx);
                        }),
                );
            }
        }
        // ROMs are the user's files: nothing to verify, update or move.
        let store_managed = !sideload
            && id.runner != Runner::Emulation
            && game.third_party_managed_app.is_none()
            && manages_installs;
        if store_managed {
            let i = id.clone();
            manage.push(
                item("game.menu.verify", IconName::ShieldCheck)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::verify(&i, window, cx).detach()),
            );
            if id.runner != Runner::Zoom {
                let i = id.clone();
                manage.push(
                    item("game.menu.update_now", IconName::CloudDownload)
                        .disabled(!idle)
                        .on_click(move |_, _, cx| ops::queue_update(&i, cx)),
                );
            }
            if matches!(
                id.runner,
                Runner::Legendary | Runner::Gog | Runner::Itch | Runner::GameJolt
            ) {
                let i = id.clone();
                manage.push(
                    item("game.menu.modify", IconName::Layers)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            install::open_modify_sheet(i.clone(), window, cx)
                        }),
                );
            }
            if redmod::applies(&game, cx) {
                let i = id.clone();
                manage.push(
                    item("game.menu.redmod", IconName::Puzzle)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            redmod::open_redmod_sheet(i.clone(), window, cx)
                        }),
                );
            }
            if id.runner != Runner::Steam {
                if id.runner != Runner::Zoom {
                    let i = id.clone();
                    manage.push(
                        item("game.menu.move", IconName::FolderInput)
                            .disabled(!idle)
                            .on_click(move |_, window, cx| {
                                manage::open_move_dialog(i.clone(), window, cx)
                            }),
                    );
                }
                let i = id.clone();
                manage.push(
                    item("game.menu.change_location", IconName::FolderSearch)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            ops::change_install_location(&i, window, cx)
                        }),
                );
            }
        }
        if client {
            let i = id.clone();
            manage.push(
                in_client("game.menu.verify_in_client", IconName::ShieldCheck)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| {
                        ops::client_action(&i, ClientAction::Verify, window, cx)
                    }),
            );
        }
        // The page has a Mods tab whenever mods apply.
        if page.is_none() && crate::mods::applies(&game) {
            let g = game.clone();
            manage.push(
                item("game.menu.mods", IconName::Puzzle).on_click(move |_, window, cx| {
                    crate::mods::open_mods_sheet(g.clone(), window, cx)
                }),
            );
        }
        menu = group(
            menu,
            IconName::Wrench,
            t("game.menu.group_manage"),
            manage,
            window,
            cx,
        );

        let offers_sync = crate::sync_saves::offers_sync(&game, cx);
        let offers_backups = irori_ui::save_backups::offers_backups(&game);
        if offers_sync || offers_backups {
            let saves_id = id.clone();
            let saves_game = game.clone();
            let include_sheet = page.is_none();
            menu = submenu(
                menu,
                IconName::DatabaseBackup,
                t("game.menu.group_saves"),
                window,
                cx,
                move |ssub, _, cx| {
                    let sync_cb =
                        offers_sync.then(|| -> irori_ui::save_backups_menu::SyncSavesCallback {
                            let i = saves_id.clone();
                            Box::new(move |window, cx| {
                                crate::sync_saves::sync_saves_now(&i, window, cx)
                            })
                        });
                    irori_ui::save_backups_menu::populate_saves_submenu(
                        ssub,
                        &saves_id,
                        &saves_game,
                        include_sheet,
                        sync_cb,
                        cx,
                    )
                },
            );
        }

        let i = id.clone();
        open.push(
            item("game.menu.open_install_folder", IconName::FolderOpen)
                .disabled(game.install_path().is_none())
                .on_click(move |_, window, cx| ops::open_install_folder(&i, window, cx)),
        );
        let uses_wine = offers_wine_submenu(
            id.runner,
            game.installed_platform(),
            irori_core::HostPlatform::current(),
        );
        let mut troubleshoot = Vec::new();
        if id.runner.manages_installs() {
            let i = id.clone();
            troubleshoot.push(
                item("game.menu.diagnostics", IconName::Stethoscope)
                    .on_click(move |_, window, cx| crate::open_diagnostics(i.clone(), window, cx)),
            );
        }
        if game.is_installed
            && game.browser_url.is_none()
            && backend(cx).supports_executable_picker(id.runner)
        {
            let i = id.clone();
            troubleshoot.push(
                item("game.menu.change_executable", IconName::AppWindow).on_click(
                    move |_, window, cx| {
                        irori_ui::exe_picker::open(i.clone(), None, window, cx);
                    },
                ),
            );
        }
        if client {
            let i = id.clone();
            troubleshoot.push(
                item("game.menu.launch_options", IconName::SquareTerminal).on_click(
                    move |_, window, cx| crate::open_launch_options_dialog(i.clone(), window, cx),
                ),
            );
        }
        menu = group(
            menu,
            IconName::Stethoscope,
            t("game.menu.group_troubleshoot"),
            troubleshoot,
            window,
            cx,
        );

        let mut wine = Vec::new();
        if uses_wine {
            let i = id.clone();
            wine.push(
                item("game.menu.open_prefix", IconName::Folder)
                    .on_click(move |_, window, cx| ops::open_prefix_folder(&i, window, cx)),
            );
            let i = id.clone();
            wine.push(
                item("game.menu.run_exe", IconName::Terminal)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::run_exe_in_prefix(&i, window, cx)),
            );
            let i = id.clone();
            wine.push(
                item("game.menu.winecfg", IconName::Wine)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::winecfg(&i, window, cx).detach()),
            );
            let i = id.clone();
            wine.push(
                PopupMenuItem::new("Winetricks")
                    .icon(IconName::Wrench)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::winetricks(&i, window, cx).detach()),
            );
        }
        // protontricks finds Steam's own Proton prefixes by app ID.
        if cfg!(target_os = "linux") && id.runner == Runner::Steam {
            let i = id.clone();
            wine.push(
                PopupMenuItem::new("Protontricks")
                    .icon(IconName::Wrench)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::protontricks(&i, window, cx).detach()),
            );
        }
        menu = group(menu, IconName::Wine, t("game.menu.wine"), wine, window, cx);

        let mut shortcuts = Vec::new();
        if shortcuts_exist != Some(true) {
            let i = id.clone();
            shortcuts.push(
                item("game.menu.add_shortcuts", IconName::Link).on_click(move |_, window, cx| {
                    ops::add_shortcuts(&i, false, window, cx).detach()
                }),
            );
        }
        if shortcuts_exist != Some(false) {
            let i = id.clone();
            shortcuts.push(
                item("game.menu.remove_shortcuts", IconName::Link2Off)
                    .on_click(move |_, window, cx| ops::remove_shortcuts(&i, window, cx).detach()),
            );
        }
        if id.runner != Runner::Steam {
            let i = id.clone();
            shortcuts.push(
                item("game.menu.add_to_steam", IconName::Gamepad2).on_click(
                    move |_, window, cx| ops::add_shortcuts(&i, true, window, cx).detach(),
                ),
            );
            let i = id.clone();
            shortcuts.push(
                item("game.menu.remove_from_steam", IconName::CircleMinus)
                    .on_click(move |_, window, cx| ops::remove_from_steam(&i, window, cx).detach()),
            );
        }
        menu = group(
            menu,
            IconName::FolderSymlink,
            t("game.menu.shortcuts"),
            shortcuts,
            window,
            cx,
        );
    }
    if helpers::offers_romm_sync(id, viewer, irori_ui::hooks::romm_configured(cx)) {
        has_leading = true;
        menu = menu.item(
            item("game.menu.sync_romm", IconName::RefreshCw)
                .on_click(|_, window, cx| helpers::sync_romm(window, cx)),
        );
    }

    let i = id.clone();
    open.push(
        item("game.menu.captures_folder", IconName::Images)
            .on_click(move |_, window, cx| ops::open_captures_folder(&i, window, cx)),
    );
    if let Some(url) = store_url.filter(|u| !u.is_empty()) {
        let runner = id.runner;
        open.push(
            item("game.menu.store_page", IconName::Store).on_click(move |_, window, cx| {
                irori_ui::hooks::open_store_page(runner, url.clone(), window, cx)
            }),
        );
    }
    if client {
        let i = id.clone();
        open.push(
            in_client("game.menu.show_in_client", IconName::Joystick).on_click(
                move |_, window, cx| ops::client_action(&i, ClientAction::Show, window, cx),
            ),
        );
    }
    // Xbox app games (`xbox:<package family>`) open their Microsoft Store
    // page, where the Xbox app's install and remove commands are.
    if id.runner == Runner::Launchers && id.app_name.starts_with("xbox:") {
        let i = id.clone();
        open.push(
            PopupMenuItem::new(t_args(
                "game.menu.show_in_client",
                &[("store", "Microsoft Store")],
            ))
            .icon(IconName::ExternalLink)
            .on_click(move |_, window, cx| ops::client_action(&i, ClientAction::Show, window, cx)),
        );
    }
    if has_leading {
        menu = menu.separator();
    }
    menu = group(
        menu,
        IconName::FolderOpen,
        t("game.menu.group_open"),
        open,
        window,
        cx,
    );

    let mut edit = Vec::new();
    if let Some(page) = page.clone() {
        let (i, p) = (id.clone(), page.clone());
        edit.push(
            item("game.menu.edit", IconName::Pencil).on_click(move |_, _, cx| {
                let _ = p.update(cx, |_, cx| cx.emit(GamePageEvent::RequestEdit(i.clone())));
            }),
        );
        edit.push(
            item("game.menu.categories", IconName::Tags).on_click(move |_, _, cx| {
                let _ = page.update(cx, |_, cx| cx.emit(GamePageEvent::RequestCategories));
            }),
        );
    }
    let i = id.clone();
    edit.push(
        item("game.menu.edit_playtime", IconName::Timer).on_click(move |_, window, cx| {
            crate::playtime_edit::open_playtime_dialog(i.clone(), window, cx)
        }),
    );
    if !matches!(id.runner, Runner::Steam | Runner::Emulation) {
        let i = id.clone();
        edit.push(
            item("game.menu.steam_link", IconName::Link).on_click(move |_, window, cx| {
                crate::steam_match::open_steam_link_dialog(i.clone(), window, cx)
            }),
        );
    }
    if id.runner == Runner::Emulation {
        let i = id.clone();
        edit.push(
            item("game.menu.ra_link", IconName::Trophy).on_click(move |_, window, cx| {
                crate::ra_link::open_ra_link_dialog(i.clone(), window, cx)
            }),
        );
    }
    if let Some(p) = page
        .clone()
        .filter(|_| !viewer && id.runner == Runner::Emulation)
    {
        let i = id.clone();
        edit.push(
            item("game.menu.play_as_pc_game", IconName::Monitor).on_click(move |_, _, cx| {
                let _ = p.update(cx, |_, cx| {
                    cx.emit(GamePageEvent::RequestPlayAsPcGame(i.clone()))
                });
            }),
        );
    }
    menu = group(
        menu,
        IconName::Pencil,
        t("game.menu.group_edit"),
        edit,
        window,
        cx,
    );
    if irori_ui::copies::of(id, cx).len() > 1 {
        let copy_id = id.clone();
        menu = submenu(
            menu,
            IconName::Layers,
            t("game.menu.copies"),
            window,
            cx,
            move |sub, _, cx| {
                irori_ui::copies::menu_items(sub.scrollable(true).max_h(max_h), &copy_id, cx)
            },
        );
    }
    // The page shows these as its Links row and the Details table's edit button.
    if page.is_none() {
        let i = id.clone();
        menu =
            menu.item(item("game.menu.links", IconName::ExternalLink).on_click(
                move |_, window, cx| crate::links::open_links_dialog(i.clone(), window, cx),
            ));
        menu = menu.item(
            item("game.menu.detail_rows", IconName::Settings2)
                .on_click(|_, window, cx| crate::detail_rows::open_detail_rows_dialog(window, cx)),
        );
    }
    let i = id.clone();
    menu = menu.item(
        item(
            if hidden {
                "game.menu.show_in_library"
            } else {
                "game.menu.hide_from_library"
            },
            if hidden {
                IconName::Eye
            } else {
                IconName::EyeOff
            },
        )
        .on_click(move |_, _, cx| ops::set_hidden(&i, !hidden, cx)),
    );
    if !viewer && game.is_installed && (client || ubisoft_launcher) {
        menu = menu.separator();
        let i = id.clone();
        let store = if ubisoft_launcher {
            "Ubisoft Connect"
        } else {
            id.runner.store_name()
        };
        menu = menu.item(
            irori_ui::style::danger_menu_item(
                t_args("game.menu.uninstall_in_client", &[("store", store)]),
                IconName::Trash,
                !idle,
            )
            .on_click(move |_, window, cx| {
                ops::client_action(&i, ClientAction::Uninstall, window, cx)
            }),
        );
    }
    // An added game whose program is gone can still leave the library.
    // Emulated games are kept out of Uninstall unless backed by a local
    // installable archive (such as eXo `.zip` packs) or RomM, where Uninstall
    // removes only the local copy and preserves the archive/server entry.
    let mut has_danger = false;
    if !viewer
        && (game.is_installed || sideload)
        && manages_installs
        && (id.runner != Runner::Emulation || game.installable)
    {
        menu = menu.separator();
        has_danger = true;
        let i = id.clone();
        menu = menu.item(
            irori_ui::style::danger_menu_item(t("game.menu.uninstall"), IconName::Trash, !idle)
                .on_click(move |_, window, cx| {
                    manage::open_uninstall_dialog(i.clone(), window, cx)
                }),
        );
    }
    if helpers::offers_romm_remove(id, viewer) {
        if !has_danger {
            menu = menu.separator();
        }
        let i = id.clone();
        menu = menu.item(
            irori_ui::style::danger_menu_item(
                t("game.menu.remove_from_library"),
                IconName::ListX,
                !idle,
            )
            .on_click(move |_, window, cx| manage::open_remove_romm_dialog(i.clone(), window, cx)),
        );
    }
    menu
}

mod helpers;
mod recent;
mod recent_manage;
pub(crate) use helpers::offers_wine_submenu;
use helpers::{group, menu_max_height, submenu};

#[cfg(test)]
mod tests;

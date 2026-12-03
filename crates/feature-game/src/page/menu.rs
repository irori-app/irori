//! The game's "More actions" menu. The same builder serves the game page
//! dropdown and other features' context menus, so every entry point offers
//! the same commands with the same labels and enabled states.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Bounds, Context, Pixels, SharedString, WeakEntity, Window};
use irori_core::{ClientAction, GameId, GameInfo, InstallPlatform, Runner};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::{GamePage, GamePageEvent};
use crate::state::{ActionInputs, PrimaryAction};
use crate::{install, manage, ops, redmod};

/// Vertical clearance between an anchored menu and the bottom of `visible`:
/// popover trigger gap (`0.25rem`), menu padding/border (`~0.75rem`), and
/// breathing room above the window edge.
const MENU_ANCHOR_CLEARANCE_REM: f32 = 1.75;
/// Total vertical clearance kept around a viewport-clamped menu.
const MENU_VIEWPORT_CLEARANCE_REM: f32 = 2.5;
/// Minimum comfortable height below a trigger before falling back to the full
/// visible viewport (which lets the popover clamp upward cleanly).
const MENU_MIN_COMFORTABLE_REM: f32 = 12.;

/// Maximum scrollable height for a game menu so it never overflows `visible`.
///
/// When opened from a trigger whose bottom edge is known (`anchor_bottom`),
/// sizes to the room below that trigger whenever at least
/// [`MENU_MIN_COMFORTABLE_REM`] fits, keeping the dropdown beneath the button
/// without upward viewport clamping. Falls back to the visible viewport height
/// for context menus or triggers near the bottom edge.
pub(super) fn menu_max_height(
    visible: Bounds<Pixels>,
    anchor_bottom: Option<Pixels>,
    rem: Pixels,
) -> Pixels {
    let viewport_cap = (visible.size.height - rem * MENU_VIEWPORT_CLEARANCE_REM)
        .max(rem * 8.)
        .min(visible.size.height);
    let min_comfortable = (rem * MENU_MIN_COMFORTABLE_REM).min(viewport_cap);
    let Some(bottom) = anchor_bottom else {
        return viewport_cap;
    };
    let room_below = visible.bottom() - bottom - rem * MENU_ANCHOR_CLEARANCE_REM;
    if room_below >= min_comfortable {
        room_below.min(viewport_cap)
    } else {
        viewport_cap
    }
}

/// Attach a submenu built via [`PopupMenu::build`]; `PopupMenu::render` wires
/// its parent chain and deferred paint priority automatically.
fn submenu(
    menu: PopupMenu,
    icon: IconName,
    label: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
) -> PopupMenu {
    let sub = PopupMenu::build(window, cx, f);
    menu.item(PopupMenuItem::submenu(label, sub).icon(icon))
}

/// Optional context for [`build_menu`].
#[derive(Default)]
pub(crate) struct MenuOptions {
    pub(crate) shortcuts_exist: Option<bool>,
    pub(crate) store_url: Option<String>,
    pub(crate) page: Option<WeakEntity<GamePage>>,
    pub(crate) in_recent: bool,
    pub(crate) anchor_bottom: Option<Pixels>,
}

/// Append every game command for `id` to `menu`. Use it as the builder of a
/// `DropdownMenu` or `ContextMenu` anywhere a game is shown.
pub fn game_menu(menu: PopupMenu, id: &GameId, window: &mut Window, cx: &mut App) -> PopupMenu {
    build_menu(menu, id, MenuOptions::default(), window, cx)
}

/// Append every game command for `id` to `menu`, plus "Remove from Recent" for
/// rows in the sidebar's Recent section.
pub fn recent_game_menu(
    menu: PopupMenu,
    id: &GameId,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    build_menu(
        menu,
        id,
        MenuOptions {
            in_recent: true,
            ..Default::default()
        },
        window,
        cx,
    )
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
        in_recent,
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
    menu = menu.scrollable(true).max_h(max_h);
    let idle = idle(&game, cx);
    let sideload = id.runner == Runner::Sideload;
    let hidden = models(cx).library.read(cx).is_hidden(id);
    let item = |key: &str, icon: IconName| PopupMenuItem::new(t(key)).icon(icon);

    // Steam's client installs, verifies and removes its games.
    let client = id.runner == Runner::Steam;
    let ubisoft_launcher = id.runner == Runner::Launchers && id.app_name.starts_with("ubisoft:");
    let in_client = |key: &str, icon: IconName| {
        PopupMenuItem::new(t_args(key, &[("store", id.runner.store_name())])).icon(icon)
    };
    if !game.is_installed && client {
        let i = id.clone();
        menu = menu.item(
            in_client("game.menu.install_in_client", IconName::Download).on_click(
                move |_, window, cx| ops::client_action(&i, ClientAction::Install, window, cx),
            ),
        );
    } else if !game.is_installed && ubisoft_launcher {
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
    } else if !game.is_installed {
        if sideload && game.browser_url.is_none() {
            let i = id.clone();
            menu = menu.item(
                item("game.menu.locate_program", IconName::FolderSearch)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::locate_program(&i, window, cx)),
            );
        }
        if !sideload && id.runner.manages_installs() {
            let i = id.clone();
            menu = menu.item(
                item("game.common.install_ellipsis", IconName::Download)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| {
                        install::open_install_sheet(i.clone(), window, cx)
                    }),
            );
            let i = id.clone();
            menu = menu.item(
                item("game.menu.import", IconName::FolderInput)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| {
                        manage::open_import_dialog(i.clone(), window, cx)
                    }),
            );
            // Steam starts Irori for the shortcut, which offers the install.
            if game.installable {
                let i = id.clone();
                menu = menu.separator().item(
                    item("game.menu.add_to_steam", IconName::Gamepad2).on_click(
                        move |_, window, cx| ops::add_shortcuts(&i, true, window, cx).detach(),
                    ),
                );
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.remove_from_steam", IconName::CircleMinus).on_click(
                        move |_, window, cx| ops::remove_from_steam(&i, window, cx).detach(),
                    ),
                );
            }
        }
    } else {
        let playable = matches!(
            PrimaryAction::from_inputs(&ActionInputs::from_game(
                &game,
                models(cx).statuses.read(cx).kind(id),
                &models(cx).downloads.read(cx).queue,
                false,
            )),
            PrimaryAction::Play | PrimaryAction::Update
        );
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
        if id.runner.manages_installs()
            && id.runner != Runner::Emulation
            && game.browser_url.is_none()
            && game
                .installed_platform()
                .is_none_or(|p| p == InstallPlatform::Windows)
        {
            let i = id.clone();
            let needs_prepare = page
                .as_ref()
                .and_then(|p| p.upgrade())
                .is_some_and(|p| p.read(cx).needs_prepare);
            let label = if needs_prepare {
                "game.menu.prepare_first_launch"
            } else {
                "game.menu.rerun_setup"
            };
            menu = menu.item(item(label, IconName::Wrench).disabled(!idle).on_click(
                move |_, window, cx| {
                    ops::prepare_game(&i, window, cx).detach();
                },
            ));
            if matches!(id.runner, Runner::Itch | Runner::Zoom | Runner::Sideload) {
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.bundled_prerequisites", IconName::Package)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            crate::prepare_sheet::open_bundled_redists_sheet(i.clone(), window, cx);
                        }),
                );
            }
        }
        // The user's own actions, then the way to add or edit them.
        menu = irori_ui::user_actions::menu_items(menu, id, true, cx);
        if id.runner == Runner::Emulation {
            let i = id.clone();
            menu = menu.item(item("game.play_with.menu", IconName::Joystick).on_click(
                move |_, window, cx| crate::open_play_with_dialog(i.clone(), window, cx),
            ));
        }
        menu = menu.separator();
        // ROMs are the user's files: nothing to verify, update or move.
        let store_managed = !sideload
            && id.runner != Runner::Emulation
            && game.third_party_managed_app.is_none()
            && id.runner.manages_installs();
        if store_managed {
            let i = id.clone();
            menu = menu.item(
                item("game.menu.verify", IconName::ShieldCheck)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::verify(&i, window, cx).detach()),
            );
            let i = id.clone();
            menu = menu.item(
                item("game.menu.update_now", IconName::CloudDownload)
                    .disabled(!idle || id.runner == Runner::Zoom)
                    .on_click(move |_, _, cx| ops::queue_update(&i, cx)),
            );
            if matches!(id.runner, Runner::Legendary | Runner::Gog | Runner::Itch) {
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.modify", IconName::Layers)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            install::open_modify_sheet(i.clone(), window, cx)
                        }),
                );
            }
            if redmod::applies(&game, cx) {
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.redmod", IconName::Puzzle)
                        .disabled(!idle)
                        .on_click(move |_, window, cx| {
                            redmod::open_redmod_sheet(i.clone(), window, cx)
                        }),
                );
            }
            let i = id.clone();
            menu = menu.item(
                item("game.menu.move", IconName::FolderInput)
                    .disabled(!idle || id.runner == Runner::Zoom)
                    .on_click(move |_, window, cx| manage::open_move_dialog(i.clone(), window, cx)),
            );
            let i = id.clone();
            menu = menu.item(
                item("game.menu.change_location", IconName::FolderSearch)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::change_install_location(&i, window, cx)),
            );
            menu = menu.separator();
        }
        if crate::mods::applies(&game) {
            let g = game.clone();
            menu = menu.item(item("game.menu.mods", IconName::Puzzle).on_click(
                move |_, window, cx| crate::mods::open_mods_sheet(g.clone(), window, cx),
            ));
        }
        let i = id.clone();
        menu = menu.item(
            item("game.menu.open_install_folder", IconName::FolderOpen)
                .disabled(game.install_path().is_none())
                .on_click(move |_, window, cx| ops::open_install_folder(&i, window, cx)),
        );
        if client {
            let i = id.clone();
            menu = menu.item(
                item("game.menu.launch_options", IconName::SquareTerminal).on_click(
                    move |_, window, cx| crate::open_launch_options_dialog(i.clone(), window, cx),
                ),
            );
            if ops::offers_steam_play(id) {
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.steam_play", IconName::Wine)
                        .on_click(move |_, _, cx| ops::open_steam_play(&i, cx)),
                );
            }
            let i = id.clone();
            menu = menu.item(
                in_client("game.menu.verify_in_client", IconName::ShieldCheck)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| {
                        ops::client_action(&i, ClientAction::Verify, window, cx)
                    }),
            );
        }
        if id.runner.manages_installs() {
            let i = id.clone();
            menu = menu.item(
                item("game.menu.open_log", IconName::ScrollText)
                    .on_click(move |_, window, cx| crate::open_log_sheet(i.clone(), window, cx)),
            );
            let i = id.clone();
            menu = menu.item(
                item("game.menu.troubleshoot", IconName::Stethoscope).on_click(
                    move |_, window, cx| crate::open_troubleshooter(i.clone(), window, cx),
                ),
            );
        }
        if crate::sync_saves::offers_sync(&game, cx) {
            let i = id.clone();
            menu =
                menu.item(item("game.menu.sync_saves", IconName::RefreshCw).on_click(
                    move |_, window, cx| crate::sync_saves::sync_saves_now(&i, window, cx),
                ));
        }
        if irori_ui::save_backups::offers_backups(&game) {
            let i = id.clone();
            menu = menu.item(
                item("game.menu.back_up_saves", IconName::DatabaseBackup).on_click(
                    move |_, window, cx| irori_ui::save_backups::back_up_now(&i, window, cx),
                ),
            );
            let i = id.clone();
            menu = menu.item(
                item("game.menu.save_backups", IconName::ArchiveRestore).on_click(
                    move |_, window, cx| {
                        irori_ui::save_backups::open_save_backups_sheet(i.clone(), window, cx)
                    },
                ),
            );
        }
        let uses_wine = game
            .installed_platform()
            .unwrap_or(InstallPlatform::Windows)
            .needs_wine();
        if uses_wine {
            let wine_id = id.clone();
            menu = submenu(
                menu.separator(),
                IconName::Wine,
                t("game.menu.wine"),
                window,
                cx,
                move |sub, _, _| {
                    let i_prefix = wine_id.clone();
                    let i_exe = wine_id.clone();
                    let i_cfg = wine_id.clone();
                    let i_tricks = wine_id;
                    sub.item(
                        PopupMenuItem::new(t("game.menu.open_prefix"))
                            .icon(IconName::Folder)
                            .on_click(move |_, window, cx| {
                                ops::open_prefix_folder(&i_prefix, window, cx)
                            }),
                    )
                    .item(
                        PopupMenuItem::new(t("game.menu.run_exe"))
                            .icon(IconName::Terminal)
                            .disabled(!idle)
                            .on_click(move |_, window, cx| {
                                ops::run_exe_in_prefix(&i_exe, window, cx)
                            }),
                    )
                    .item(
                        PopupMenuItem::new(t("game.menu.winecfg"))
                            .icon(IconName::Wine)
                            .disabled(!idle)
                            .on_click(move |_, window, cx| {
                                ops::winecfg(&i_cfg, window, cx).detach()
                            }),
                    )
                    .item(
                        PopupMenuItem::new("Winetricks")
                            .icon(IconName::Wrench)
                            .disabled(!idle)
                            .on_click(move |_, window, cx| {
                                ops::winetricks(&i_tricks, window, cx).detach()
                            }),
                    )
                },
            );
        }
        // protontricks finds Steam's own Proton prefixes by app ID.
        if cfg!(target_os = "linux") && id.runner == Runner::Steam {
            menu = menu.separator();
            let i = id.clone();
            menu = menu.item(
                PopupMenuItem::new("Protontricks")
                    .icon(IconName::Wrench)
                    .disabled(!idle)
                    .on_click(move |_, window, cx| ops::protontricks(&i, window, cx).detach()),
            );
        }
        if id.runner != Runner::Steam || shortcuts_exist.is_none() {
            let sc_id = id.clone();
            let offer_steam = id.runner != Runner::Steam;
            if !uses_wine {
                menu = menu.separator();
            }
            menu = submenu(
                menu,
                IconName::FolderSymlink,
                t("game.menu.shortcuts"),
                window,
                cx,
                move |mut sub, _, _| {
                    if shortcuts_exist != Some(true) {
                        let i = sc_id.clone();
                        sub = sub.item(
                            PopupMenuItem::new(t("game.menu.add_shortcuts"))
                                .icon(IconName::Link)
                                .on_click(move |_, window, cx| {
                                    ops::add_shortcuts(&i, false, window, cx).detach()
                                }),
                        );
                    }
                    if shortcuts_exist != Some(false) {
                        let i = sc_id.clone();
                        sub = sub.item(
                            PopupMenuItem::new(t("game.menu.remove_shortcuts"))
                                .icon(IconName::Link2Off)
                                .on_click(move |_, window, cx| {
                                    ops::remove_shortcuts(&i, window, cx).detach()
                                }),
                        );
                    }
                    if offer_steam {
                        let i = sc_id.clone();
                        sub = sub.item(
                            PopupMenuItem::new(t("game.menu.add_to_steam"))
                                .icon(IconName::Gamepad2)
                                .on_click(move |_, window, cx| {
                                    ops::add_shortcuts(&i, true, window, cx).detach()
                                }),
                        );
                        let i = sc_id;
                        sub = sub.item(
                            PopupMenuItem::new(t("game.menu.remove_from_steam"))
                                .icon(IconName::CircleMinus)
                                .on_click(move |_, window, cx| {
                                    ops::remove_from_steam(&i, window, cx).detach()
                                }),
                        );
                    }
                    sub
                },
            );
        } else {
            menu = menu.separator();
            if shortcuts_exist != Some(true) {
                let i = id.clone();
                menu = menu.item(item("game.menu.add_shortcuts", IconName::Link).on_click(
                    move |_, window, cx| ops::add_shortcuts(&i, false, window, cx).detach(),
                ));
            }
            if shortcuts_exist != Some(false) {
                let i = id.clone();
                menu = menu.item(
                    item("game.menu.remove_shortcuts", IconName::Link2Off).on_click(
                        move |_, window, cx| ops::remove_shortcuts(&i, window, cx).detach(),
                    ),
                );
            }
        }
    }

    if let Some(page) = page.clone() {
        menu = menu.separator();
        let i = id.clone();
        let p = page.clone();
        menu = menu.item(
            item("game.menu.edit", IconName::Pencil).on_click(move |_, _, cx| {
                let _ = p.update(cx, |_, cx| cx.emit(GamePageEvent::RequestEdit(i.clone())));
            }),
        );
        if id.runner == Runner::Emulation {
            let (i, p) = (id.clone(), page.clone());
            menu = menu.item(
                item("game.menu.play_as_pc_game", IconName::Monitor).on_click(move |_, _, cx| {
                    let _ = p.update(cx, |_, cx| {
                        cx.emit(GamePageEvent::RequestPlayAsPcGame(i.clone()))
                    });
                }),
            );
        }
        menu = menu.item(
            item("game.menu.categories", IconName::Tags).on_click(move |_, _, cx| {
                let _ = page.update(cx, |_, cx| cx.emit(GamePageEvent::RequestCategories));
            }),
        );
    }
    let i = id.clone();
    menu = menu.item(
        item("game.menu.links", IconName::ExternalLink)
            .on_click(move |_, window, cx| crate::links::open_links_dialog(i.clone(), window, cx)),
    );
    let i = id.clone();
    menu = menu.item(item("game.menu.edit_playtime", IconName::Timer).on_click(
        move |_, window, cx| crate::playtime_edit::open_playtime_dialog(i.clone(), window, cx),
    ));
    let i = id.clone();
    menu = menu.item(
        item("game.menu.captures_folder", IconName::Images)
            .on_click(move |_, window, cx| ops::open_captures_folder(&i, window, cx)),
    );
    menu = menu.item(
        item("game.menu.detail_rows", IconName::Settings2)
            .on_click(|_, window, cx| crate::detail_rows::open_detail_rows_dialog(window, cx)),
    );
    if !matches!(id.runner, Runner::Steam | Runner::Emulation) {
        let i = id.clone();
        menu = menu.item(item("game.menu.steam_link", IconName::Link).on_click(
            move |_, window, cx| crate::steam_match::open_steam_link_dialog(i.clone(), window, cx),
        ));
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
    if in_recent {
        let i = id.clone();
        menu = menu.item(
            item("game.menu.remove_from_recent", IconName::Minus).on_click(move |_, _, cx| {
                let b = backend(cx);
                let id = i.clone();
                irori_ui::state::run_infallible(cx, async move { b.userdata.remove_recent(&id) })
                    .detach();
            }),
        );
    }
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
    if client {
        let i = id.clone();
        menu = menu.item(
            in_client("game.menu.show_in_client", IconName::Joystick).on_click(
                move |_, window, cx| ops::client_action(&i, ClientAction::Show, window, cx),
            ),
        );
    }
    // Xbox app games (`xbox:<package family>`) open their Microsoft Store
    // page, where the Xbox app's install and remove commands are.
    if id.runner == Runner::Launchers && id.app_name.starts_with("xbox:") {
        let i = id.clone();
        menu = menu.item(
            PopupMenuItem::new(t_args(
                "game.menu.show_in_client",
                &[("store", "Microsoft Store")],
            ))
            .icon(IconName::ExternalLink)
            .on_click(move |_, window, cx| ops::client_action(&i, ClientAction::Show, window, cx)),
        );
    }
    if let Some(url) = store_url.filter(|u| !u.is_empty()) {
        let runner = id.runner;
        menu = menu.item(item("game.menu.store_page", IconName::Store).on_click(
            move |_, window, cx| irori_ui::hooks::open_store_page(runner, url.clone(), window, cx),
        ));
    }
    if let Some(page) = page
        .as_ref()
        .and_then(|p| p.upgrade())
        .filter(|p| p.read(cx).has_trailer(cx))
    {
        let page = page.downgrade();
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.play_trailer"))
                .icon(IconName::Clapperboard)
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, |p, cx| p.toggle_trailer(cx));
                }),
        );
    }
    if game.is_installed && (client || ubisoft_launcher) {
        menu = menu.separator();
        let i = id.clone();
        let store = if ubisoft_launcher {
            "Ubisoft Connect"
        } else {
            id.runner.store_name()
        };
        menu = menu.item(
            PopupMenuItem::new(t_args("game.menu.uninstall_in_client", &[("store", store)]))
                .icon(IconName::Trash)
                .disabled(!idle)
                .on_click(move |_, window, cx| {
                    ops::client_action(&i, ClientAction::Uninstall, window, cx)
                }),
        );
    }
    // An added game whose program is gone can still leave the library.
    // Emulated games are kept out of Uninstall unless backed by a local
    // installable archive (such as eXo `.zip` packs), where Uninstall removes
    // only the extracted folder and preserves the archive.
    if (game.is_installed || sideload)
        && id.runner.manages_installs()
        && (id.runner != Runner::Emulation || game.installable)
    {
        menu = menu.separator();
        let i = id.clone();
        menu = menu.item(
            item("game.menu.uninstall", IconName::Trash)
                .disabled(!idle)
                .on_click(move |_, window, cx| {
                    manage::open_uninstall_dialog(i.clone(), window, cx)
                }),
        );
    }
    menu
}

/// "Your rating" with the star counts and "Clear rating", for the page's own
/// menus (the rating's stars sit on the page too).
pub(crate) fn rating_submenu(
    menu: PopupMenu,
    id: &GameId,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let current = models(cx).library.read(cx).rating(id);
    let id = id.clone();
    menu.separator().submenu_with_icon(
        Some(IconName::Star.into()),
        t("game.rating.label"),
        window,
        cx,
        move |mut menu, _, _| {
            for stars in 1..=irori_services::userdata::MAX_RATING {
                let i = id.clone();
                menu = menu.item(
                    PopupMenuItem::new(super::hero::rate_label(stars))
                        .checked(current == Some(stars))
                        .on_click(move |_, _, cx| ops::set_rating(&i, Some(stars), cx)),
                );
            }
            let i = id.clone();
            menu.separator().item(
                PopupMenuItem::new(t("game.rating.clear"))
                    .disabled(current.is_none())
                    .on_click(move |_, _, cx| ops::set_rating(&i, None, cx)),
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::*;

    #[test]
    fn menu_max_height_fits_below_trigger_when_room_is_ample() {
        let visible = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1032.)));
        let rem = px(16.);
        let h = menu_max_height(visible, Some(px(290.)), rem);
        // 1032 - 290 - 1.75 * 16 = 714
        assert_eq!(h, px(714.));
        assert!(px(290.) + h < visible.bottom());
    }

    #[test]
    fn menu_max_height_respects_linux_csd_visible_origin() {
        let visible = Bounds::new(point(px(20.), px(20.)), size(px(1880.), px(1040.)));
        let rem = px(16.);
        let h = menu_max_height(visible, Some(px(310.)), rem);
        // visible.bottom() = 1060; 1060 - 310 - 28 = 722
        assert_eq!(h, px(722.));
        assert!(px(310.) + h < visible.bottom());
    }

    #[test]
    fn menu_max_height_falls_back_to_viewport_when_trigger_is_near_bottom() {
        let visible = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1032.)));
        let rem = px(16.);
        let h = menu_max_height(visible, Some(px(940.)), rem);
        // Room below (64px) is under 12rem (192px), so fall back to viewport cap (992px).
        assert_eq!(h, px(992.));
    }

    #[test]
    fn menu_max_height_caps_context_menus_to_visible_viewport() {
        let visible = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.)));
        let rem = px(16.);
        let h = menu_max_height(visible, None, rem);
        // 720 - 2.5 * 16 = 680
        assert_eq!(h, px(680.));
    }

    #[test]
    fn menu_max_height_never_exceeds_tiny_viewport() {
        let visible = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(100.)));
        let rem = px(16.);
        let h = menu_max_height(visible, Some(px(40.)), rem);
        assert!(h <= visible.size.height);
    }
}

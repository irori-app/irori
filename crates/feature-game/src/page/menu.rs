//! The game's "More actions" menu. The same builder serves the game page
//! dropdown and other features' context menus, so every entry point offers
//! the same commands with the same labels and enabled states.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Entity, Pixels, SharedString, WeakEntity, Window};
#[cfg(test)]
use irori_core::InstallPlatform;
use irori_core::{ClientAction, GameId, GameInfo, Runner};
use irori_services::LaunchParams;
use irori_ui::art::LruImageCache;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::{GamePage, GamePageEvent};
use crate::state::{ActionInputs, PrimaryAction};
use crate::{install, manage, ops};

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
pub(super) fn launch(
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

/// Non-generic menu item sharing `Arc<GameId>` for callbacks taking `&GameId`.
pub(super) fn id_item(
    id: &Arc<GameId>,
    label: SharedString,
    icon: IconName,
    disabled: bool,
    on_click: fn(&GameId, &mut Window, &mut App),
) -> PopupMenuItem {
    let id = Arc::clone(id);
    PopupMenuItem::new(label)
        .icon(icon)
        .disabled(disabled)
        .on_click(move |_, window, cx| on_click(&id, window, cx))
}

/// Non-generic menu item sharing `Arc<GameId>` for callbacks taking owned `GameId`.
pub(super) fn id_item_owned(
    id: &Arc<GameId>,
    label: SharedString,
    icon: IconName,
    disabled: bool,
    on_click: fn(GameId, &mut Window, &mut App),
) -> PopupMenuItem {
    let id = Arc::clone(id);
    PopupMenuItem::new(label)
        .icon(icon)
        .disabled(disabled)
        .on_click(move |_, window, cx| on_click((*id).clone(), window, cx))
}

/// Non-generic menu item for store-client actions (`Install`, `Verify`, `Show`).
pub(super) fn client_action_item(
    id: &Arc<GameId>,
    label: SharedString,
    icon: IconName,
    disabled: bool,
    action: ClientAction,
) -> PopupMenuItem {
    let id = Arc::clone(id);
    PopupMenuItem::new(label)
        .icon(icon)
        .disabled(disabled)
        .on_click(move |_, window, cx| ops::client_action(&id, action, window, cx))
}

/// Shared state computed once per `build_menu` invocation.
pub(super) struct MenuCtx {
    pub(super) id: Arc<GameId>,
    pub(super) game: Arc<GameInfo>,
    pub(super) idle: bool,
    pub(super) viewer: bool,
    pub(super) sideload: bool,
    pub(super) is_romm: bool,
    pub(super) manages_installs: bool,
    pub(super) client: bool,
    pub(super) ubisoft_launcher: bool,
    pub(super) shortcuts_exist: Option<bool>,
    pub(super) store_url: Option<String>,
    pub(super) page: Option<WeakEntity<GamePage>>,
    pub(super) max_h: Pixels,
    pub(super) hidden: bool,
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
    let manages_installs = backend(cx).store_manages_installs(id.runner);
    let idle_flag = idle(&game, cx);
    let ctx = MenuCtx {
        id: Arc::new(id.clone()),
        game,
        idle: idle_flag,
        viewer: irori_ui::models::viewer_mode(cx),
        sideload: id.runner == Runner::Sideload,
        is_romm: crate::is_romm_game(id),
        manages_installs,
        client: id.runner == Runner::Steam && !manages_installs,
        ubisoft_launcher: id.runner == Runner::Launchers && id.app_name.starts_with("ubisoft:"),
        shortcuts_exist,
        store_url,
        page,
        max_h,
        hidden: models(cx).library.read(cx).is_hidden(id),
    };
    // Folders and pages to open, gathered into one group.
    let mut open = Vec::new();
    let mut has_leading;

    if ctx.viewer {
        (menu, has_leading) = append_viewer_section(menu, &ctx, &mut open);
    } else if !ctx.game.is_installed {
        (menu, has_leading) = append_uninstalled_section(menu, &ctx, cx);
    } else {
        has_leading = true;
        menu = sections::append_installed_section(menu, &ctx, &mut open, window, cx);
    }

    if helpers::offers_romm_sync(&ctx.id, ctx.viewer, irori_ui::hooks::romm_configured(cx)) {
        has_leading = true;
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.sync_romm"))
                .icon(IconName::RefreshCw)
                .on_click(|_, window, cx| helpers::sync_romm(window, cx)),
        );
    }

    menu = append_open_and_edit_submenus(menu, &ctx, open, has_leading, window, cx);
    append_danger_items(menu, &ctx)
}

fn append_viewer_section(
    mut menu: PopupMenu,
    ctx: &MenuCtx,
    open: &mut Vec<PopupMenuItem>,
) -> (PopupMenu, bool) {
    let mut has_leading = false;
    if ctx.game.is_installed {
        open.push(id_item(
            &ctx.id,
            t("game.menu.open_install_folder"),
            IconName::FolderOpen,
            ctx.game.install_path().is_none(),
            ops::open_install_folder,
        ));
        if ctx.id.runner.manages_installs() {
            menu = menu.item(id_item_owned(
                &ctx.id,
                t("game.menu.diagnostics"),
                IconName::Stethoscope,
                false,
                crate::open_diagnostics,
            ));
            has_leading = true;
        }
    }
    (menu, has_leading)
}

fn append_uninstalled_section(mut menu: PopupMenu, ctx: &MenuCtx, cx: &App) -> (PopupMenu, bool) {
    let mut has_leading = false;
    if ctx.client {
        if ctx.page.is_none() {
            has_leading = true;
            menu = menu.item(client_action_item(
                &ctx.id,
                t_args(
                    "game.menu.install_in_client",
                    &[("store", ctx.id.runner.store_name())],
                ),
                IconName::Download,
                false,
                ClientAction::Install,
            ));
        }
        if super::prepare_strip::menu_offers_windows_bottle(&ctx.game, ctx.page.as_ref(), cx) {
            has_leading = true;
            menu = menu.item(id_item(
                &ctx.id,
                t("game.menu.install_in_bottle"),
                IconName::Package,
                false,
                ops::install_in_bottle,
            ));
        }
    } else if ctx.ubisoft_launcher {
        if ctx.page.is_none() {
            has_leading = true;
            menu = menu.item(client_action_item(
                &ctx.id,
                t_args(
                    "game.menu.install_in_client",
                    &[("store", "Ubisoft Connect")],
                ),
                IconName::Download,
                false,
                ClientAction::Install,
            ));
        }
    } else {
        if ctx.sideload && ctx.game.browser_url.is_none() {
            has_leading = true;
            menu = menu.item(id_item(
                &ctx.id,
                t("game.menu.locate_program"),
                IconName::FolderSearch,
                !ctx.idle,
                ops::locate_program,
            ));
        }
        if !ctx.sideload && ctx.manages_installs {
            let mut added_top = false;
            if ctx.page.is_none() {
                has_leading = true;
                added_top = true;
                menu = menu.item(id_item_owned(
                    &ctx.id,
                    t("game.common.install_ellipsis"),
                    IconName::Download,
                    !ctx.idle,
                    install::open_install_sheet,
                ));
            }
            if ctx.id.runner != Runner::Steam && !ctx.is_romm {
                has_leading = true;
                added_top = true;
                menu = menu.item(id_item_owned(
                    &ctx.id,
                    t("game.menu.import"),
                    IconName::FolderInput,
                    !ctx.idle,
                    manage::open_import_dialog,
                ));
            }
            // Steam starts Irori for the shortcut, which offers the install.
            if ctx.game.installable {
                has_leading = true;
                if added_top {
                    menu = menu.separator();
                }
                menu = menu.item(id_item(
                    &ctx.id,
                    t("game.menu.add_to_steam"),
                    IconName::Gamepad2,
                    false,
                    |id, w, cx| ops::add_shortcuts(id, true, w, cx).detach(),
                ));
                menu = menu.item(id_item(
                    &ctx.id,
                    t("game.menu.remove_from_steam"),
                    IconName::CircleMinus,
                    false,
                    |id, w, cx| ops::remove_from_steam(id, w, cx).detach(),
                ));
            }
        }
    }
    (menu, has_leading)
}

fn append_open_and_edit_submenus(
    mut menu: PopupMenu,
    ctx: &MenuCtx,
    mut open: Vec<PopupMenuItem>,
    has_leading: bool,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    open.push(id_item(
        &ctx.id,
        t("game.menu.captures_folder"),
        IconName::Images,
        false,
        ops::open_captures_folder,
    ));
    if let Some(url) = ctx.store_url.as_ref().filter(|u| !u.is_empty()).cloned() {
        let runner = ctx.id.runner;
        open.push(
            PopupMenuItem::new(t("game.menu.store_page"))
                .icon(IconName::Store)
                .on_click(move |_, window, cx| {
                    irori_ui::hooks::open_store_page(runner, url.clone(), window, cx)
                }),
        );
    }
    if ctx.client {
        open.push(client_action_item(
            &ctx.id,
            t_args(
                "game.menu.show_in_client",
                &[("store", ctx.id.runner.store_name())],
            ),
            IconName::Joystick,
            false,
            ClientAction::Show,
        ));
    }
    // Xbox app games (`xbox:<package family>`) open their Microsoft Store
    // page, where the Xbox app's install and remove commands are.
    if ctx.id.runner == Runner::Launchers && ctx.id.app_name.starts_with("xbox:") {
        open.push(client_action_item(
            &ctx.id,
            t_args("game.menu.show_in_client", &[("store", "Microsoft Store")]),
            IconName::ExternalLink,
            false,
            ClientAction::Show,
        ));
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
    if let Some(page) = ctx.page.clone() {
        let (i, p) = (Arc::clone(&ctx.id), page.clone());
        edit.push(
            PopupMenuItem::new(t("game.menu.edit"))
                .icon(IconName::Pencil)
                .on_click(move |_, _, cx| {
                    let _ = p.update(cx, |_, cx| {
                        cx.emit(GamePageEvent::RequestEdit((*i).clone()))
                    });
                }),
        );
        edit.push(
            PopupMenuItem::new(t("game.menu.categories"))
                .icon(IconName::Tags)
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, |_, cx| cx.emit(GamePageEvent::RequestCategories));
                }),
        );
    }
    edit.push(id_item_owned(
        &ctx.id,
        t("game.menu.edit_playtime"),
        IconName::Timer,
        false,
        crate::playtime_edit::open_playtime_dialog,
    ));
    if !matches!(ctx.id.runner, Runner::Steam | Runner::Emulation) {
        edit.push(id_item_owned(
            &ctx.id,
            t("game.menu.steam_link"),
            IconName::Link,
            false,
            crate::steam_match::open_steam_link_dialog,
        ));
    }
    if ctx.id.runner == Runner::Emulation {
        edit.push(id_item_owned(
            &ctx.id,
            t("game.menu.ra_link"),
            IconName::Trophy,
            false,
            crate::ra_link::open_ra_link_dialog,
        ));
    }
    if let Some(p) = ctx
        .page
        .clone()
        .filter(|_| !ctx.viewer && ctx.id.runner == Runner::Emulation)
    {
        let i = Arc::clone(&ctx.id);
        edit.push(
            PopupMenuItem::new(t("game.menu.play_as_pc_game"))
                .icon(IconName::Monitor)
                .on_click(move |_, _, cx| {
                    let _ = p.update(cx, |_, cx| {
                        cx.emit(GamePageEvent::RequestPlayAsPcGame((*i).clone()))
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
    if irori_ui::copies::of(&ctx.id, cx).len() > 1 {
        let copy_id = Arc::clone(&ctx.id);
        let max_h = ctx.max_h;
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
    if ctx.page.is_none() {
        menu = menu.item(id_item_owned(
            &ctx.id,
            t("game.menu.links"),
            IconName::ExternalLink,
            false,
            crate::links::open_links_dialog,
        ));
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.detail_rows"))
                .icon(IconName::Settings2)
                .on_click(|_, window, cx| crate::detail_rows::open_detail_rows_dialog(window, cx)),
        );
    }
    let hide_id = Arc::clone(&ctx.id);
    let hidden = ctx.hidden;
    let (hide_label, hide_icon) = if hidden {
        (t("game.menu.show_in_library"), IconName::Eye)
    } else {
        (t("game.menu.hide_from_library"), IconName::EyeOff)
    };
    menu.item(
        PopupMenuItem::new(hide_label)
            .icon(hide_icon)
            .on_click(move |_, _, cx| ops::set_hidden(&hide_id, !hidden, cx)),
    )
}

fn append_danger_items(mut menu: PopupMenu, ctx: &MenuCtx) -> PopupMenu {
    if !ctx.viewer && ctx.game.is_installed && (ctx.client || ctx.ubisoft_launcher) {
        menu = menu.separator();
        let i = Arc::clone(&ctx.id);
        let store = if ctx.ubisoft_launcher {
            "Ubisoft Connect"
        } else {
            ctx.id.runner.store_name()
        };
        menu = menu.item(
            irori_ui::style::danger_menu_item(
                t_args("game.menu.uninstall_in_client", &[("store", store)]),
                IconName::Trash,
                !ctx.idle,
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
    if !ctx.viewer
        && (ctx.game.is_installed || ctx.sideload)
        && ctx.manages_installs
        && (ctx.id.runner != Runner::Emulation || ctx.game.installable)
    {
        menu = menu.separator();
        has_danger = true;
        let i = Arc::clone(&ctx.id);
        menu = menu.item(
            irori_ui::style::danger_menu_item(t("game.menu.uninstall"), IconName::Trash, !ctx.idle)
                .on_click(move |_, window, cx| {
                    manage::open_uninstall_dialog((*i).clone(), window, cx)
                }),
        );
    }
    if helpers::offers_romm_remove(&ctx.id, ctx.viewer) {
        if !has_danger {
            menu = menu.separator();
        }
        let i = Arc::clone(&ctx.id);
        menu = menu.item(
            irori_ui::style::danger_menu_item(
                t("game.menu.remove_from_library"),
                IconName::ListX,
                !ctx.idle,
            )
            .on_click(move |_, window, cx| {
                manage::open_remove_romm_dialog((*i).clone(), window, cx)
            }),
        );
    }
    menu
}

mod helpers;
mod recent;
mod recent_manage;
mod sections;
pub(crate) use helpers::offers_wine_submenu;
use helpers::{group, menu_max_height, submenu};

#[cfg(test)]
mod tests;

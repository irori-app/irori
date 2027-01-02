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
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::{GamePage, GamePageEvent};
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
    pub(super) flags: helpers::MenuFlags,
    pub(super) is_romm: bool,
    pub(super) shortcuts_exist: Option<bool>,
    pub(super) store_url: Option<String>,
    pub(super) page: Option<WeakEntity<GamePage>>,
    pub(super) max_h: Pixels,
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
    let Some(game) = backend(cx).game(id) else {
        return menu;
    };
    let max_h = menu_max_height(
        irori_ui::style::visible_bounds(window),
        options.anchor_bottom,
        window.rem_size(),
    );
    let flags = helpers::MenuFlags::of(id, &game, cx);
    let ctx = MenuCtx {
        id: Arc::new(id.clone()),
        game,
        flags,
        is_romm: crate::is_romm_game(id),
        shortcuts_exist: options.shortcuts_exist,
        store_url: options.store_url,
        page: options.page,
        max_h,
    };
    let mut open = Vec::new();
    let mut has_leading;

    if ctx.flags.viewer {
        (menu, has_leading) = append_viewer_section(menu, &ctx, &mut open);
    } else if !ctx.game.is_installed {
        (menu, has_leading) = append_uninstalled_section(menu, &ctx, cx);
    } else {
        has_leading = true;
        menu = sections::append_installed_section(menu, &ctx, &mut open, window, cx);
    }

    if helpers::offers_romm_sync(
        &ctx.id,
        ctx.flags.viewer,
        irori_ui::hooks::romm_configured(cx),
    ) {
        has_leading = true;
        menu = menu.item(helpers::sync_romm_item());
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
    let f = ctx.flags;
    let mut has_leading = false;
    if f.client || f.ubisoft_launcher {
        if ctx.page.is_none() {
            has_leading = true;
            let store = helpers::client_store_name(&ctx.id.runner, f.ubisoft_launcher);
            menu = menu.item(client_action_item(
                &ctx.id,
                t_args("game.menu.install_in_client", &[("store", store)]),
                IconName::Download,
                false,
                ClientAction::Install,
            ));
        }
        if f.client
            && super::prepare_strip::menu_offers_windows_bottle(&ctx.game, ctx.page.as_ref(), cx)
        {
            has_leading = true;
            menu = menu.item(id_item(
                &ctx.id,
                t("game.menu.install_in_bottle"),
                IconName::Package,
                false,
                ops::install_in_bottle,
            ));
        }
        return (menu, has_leading);
    }
    // An added game has nothing to download, unless RomM lists it.
    let downloads = !f.sideload || ctx.game.installable;
    if f.manages_installs {
        let mut top = helpers::IdItems::new(&ctx.id, !f.idle);
        top.push_owned(
            downloads && ctx.page.is_none(),
            "game.common.install_ellipsis",
            IconName::Download,
            install::open_install_sheet,
        );
        top.push_owned(
            !f.sideload && ctx.id.runner != Runner::Steam && !ctx.is_romm,
            "game.menu.import",
            IconName::FolderInput,
            manage::open_import_dialog,
        );
        top.push_ref(
            f.sideload && ctx.game.browser_url.is_none(),
            "game.menu.locate_program",
            IconName::FolderSearch,
            ops::locate_program,
        );
        let top_items = top.into_vec();
        let added_top = !top_items.is_empty();
        has_leading |= added_top;
        menu = top_items.into_iter().fold(menu, |m, i| m.item(i));
        if ctx.game.installable {
            has_leading = true;
            if added_top {
                menu = menu.separator();
            }
            let mut st = helpers::IdItems::new(&ctx.id, false);
            st.push_ref(
                true,
                "game.menu.add_to_steam",
                IconName::Gamepad2,
                |id, w, cx| ops::add_shortcuts(id, true, w, cx).detach(),
            );
            st.push_ref(
                true,
                "game.menu.remove_from_steam",
                IconName::CircleMinus,
                |id, w, cx| ops::remove_from_steam(id, w, cx).detach(),
            );
            menu = st.into_vec().into_iter().fold(menu, |m, i| m.item(i));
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
    if let Some(page) = ctx.page.as_ref().and_then(|p| p.upgrade())
        && !page.read(cx).manuals.entries.is_empty()
    {
        let page_weak = page.downgrade();
        open.push(
            PopupMenuItem::new(t("game.menu.open_manual"))
                .icon(IconName::BookOpen)
                .on_click(move |_, window, cx| {
                    if let Some(p) = page_weak.upgrade() {
                        p.update(cx, |p, cx| p.open_manuals(window, cx));
                    }
                }),
        );
    }
    open.push(id_item(
        &ctx.id,
        t("game.menu.captures_folder"),
        IconName::Images,
        false,
        ops::open_captures_folder,
    ));
    if let Some(url) = ctx.store_url.as_ref().filter(|u| !u.is_empty()).cloned() {
        let runner = ctx.id.runner.clone();
        open.push(
            PopupMenuItem::new(t("game.menu.store_page"))
                .icon(IconName::Store)
                .on_click(move |_, window, cx| {
                    irori_ui::hooks::open_store_page(runner.clone(), url.clone(), window, cx)
                }),
        );
    }
    if ctx.flags.client {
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
    let emit_item =
        |page: WeakEntity<GamePage>, key: &'static str, icon: IconName, ev: GamePageEvent| {
            PopupMenuItem::new(t(key))
                .icon(icon)
                .on_click(move |_, _, cx| {
                    let ev = ev.clone();
                    let _ = page.update(cx, |_, cx| cx.emit(ev));
                })
        };
    if let Some(page) = ctx.page.clone() {
        edit.push(emit_item(
            page.clone(),
            "game.menu.edit",
            IconName::Pencil,
            GamePageEvent::RequestEdit((*ctx.id).clone()),
        ));
        if !ctx.flags.viewer {
            edit.push(emit_item(
                page.clone(),
                "game.menu.download_metadata",
                IconName::Sparkles,
                GamePageEvent::RequestMetadataFetch((*ctx.id).clone()),
            ));
        }
        edit.push(emit_item(
            page,
            "game.menu.categories",
            IconName::Tags,
            GamePageEvent::RequestCategories,
        ));
    }
    helpers::push_common_edit_items(&mut edit, &ctx.id, false);
    if let Some(p) = ctx
        .page
        .clone()
        .filter(|_| !ctx.flags.viewer && ctx.id.runner == Runner::Emulation)
    {
        edit.push(emit_item(
            p,
            "game.menu.play_as_pc_game",
            IconName::Monitor,
            GamePageEvent::RequestPlayAsPcGame((*ctx.id).clone()),
        ));
    }
    menu = group(
        menu,
        IconName::Pencil,
        t("game.menu.group_edit"),
        edit,
        window,
        cx,
    );
    if !ctx.flags.viewer {
        let transfer_id = Arc::clone(&ctx.id);
        menu = helpers::submenu(
            menu,
            IconName::SlidersHorizontal,
            irori_ui_dialogs::settings_transfer::submenu_label(),
            window,
            cx,
            move |sub, _, _| irori_ui_dialogs::settings_transfer::menu_items(sub, &transfer_id),
        );
    }
    menu = helpers::append_copies_submenu(menu, &ctx.id, Some(ctx.max_h), window, cx);
    if ctx.page.is_none() {
        menu = menu
            .item(id_item_owned(
                &ctx.id,
                t("game.menu.links"),
                IconName::ExternalLink,
                false,
                irori_ui_dialogs::links::open_links_dialog,
            ))
            .item(id_item_owned(
                &ctx.id,
                t("game.menu.detail_rows"),
                IconName::Settings2,
                false,
                crate::detail_rows::open_game_detail_rows_dialog,
            ));
    }
    let pinned = {
        let lib = irori_ui::models(cx).library.read(cx);
        lib.user
            .is_game_pinned(&ctx.id, lib.snapshot.copies_of(&ctx.id))
    };
    let pin_id = Arc::clone(&ctx.id);
    menu.item(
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
    )
    .item(helpers::hide_toggle_item(&ctx.id, ctx.flags.hidden))
}

fn append_danger_items(mut menu: PopupMenu, ctx: &MenuCtx) -> PopupMenu {
    let mut has_danger = false;
    if let Some(item) = helpers::uninstall_danger_item(&ctx.id, &ctx.game, ctx.flags) {
        menu = menu.separator().item(item);
        has_danger = true;
    }
    if helpers::offers_romm_remove(&ctx.id, ctx.game.is_installed, ctx.flags.viewer)
        || helpers::offers_store_remove(&ctx.id, &ctx.game, ctx.flags.viewer)
    {
        if !has_danger {
            menu = menu.separator();
        }
        let i = Arc::clone(&ctx.id);
        menu = menu.item(
            irori_ui::style::danger_menu_item(
                t("game.menu.remove_from_library"),
                IconName::ListX,
                !ctx.flags.idle,
            )
            .on_click(move |_, window, cx| {
                manage::open_remove_from_library_dialog((*i).clone(), window, cx)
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
use helpers::{group, menu_max_height};

#[cfg(test)]
mod tests;

//! Installed-game submenus for [`super::build_menu`]: launch variants,
//! Manage, Saves, Troubleshoot, Wine, and Shortcuts.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Entity, SharedString, Window};
use irori_core::{ClientAction, InstallPlatform, Runner};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::helpers::{self, group, offers_wine_submenu, submenu};
use super::{MenuCtx, PLAY_VARIANTS, client_action_item, id_item, id_item_owned, launch};
use crate::page::GamePage;
use crate::state::{ActionInputs, PrimaryAction};
use crate::{install, manage, ops, redmod};

pub(super) fn append_installed_section(
    mut menu: PopupMenu,
    ctx: &MenuCtx,
    open: &mut Vec<PopupMenuItem>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let playable = matches!(
        PrimaryAction::from_inputs(&ActionInputs::from_game(
            &ctx.game,
            models(cx).statuses.read(cx).kind(&ctx.id),
            &models(cx).downloads.read(cx).queue,
            false,
        )),
        PrimaryAction::Play | PrimaryAction::Update
    );
    let page_entity = ctx.page.as_ref().and_then(|p| p.upgrade());
    let needs_prepare = page_entity
        .as_ref()
        .is_some_and(|p| p.read(cx).needs_prepare);

    menu = append_installed_play_section(menu, ctx, page_entity.as_ref(), playable, window, cx);
    menu = append_manage_submenu(menu, ctx, needs_prepare, window, cx);

    let offers_sync = crate::sync_saves::offers_sync(&ctx.game, cx);
    let offers_backups = irori_ui::save_backups::offers_backups(&ctx.game);
    if offers_sync || offers_backups {
        let saves_id = Arc::clone(&ctx.id);
        let saves_game = Arc::clone(&ctx.game);
        let include_sheet = ctx.page.is_none();
        menu = submenu(
            menu,
            IconName::DatabaseBackup,
            t("game.menu.group_saves"),
            window,
            cx,
            move |ssub, _, cx| {
                let sync_cb =
                    offers_sync.then(|| -> irori_ui::save_backups_menu::SyncSavesCallback {
                        let i = Arc::clone(&saves_id);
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

    open.push(id_item(
        &ctx.id,
        t("game.menu.open_install_folder"),
        IconName::FolderOpen,
        ctx.game.install_path().is_none(),
        ops::open_install_folder,
    ));

    append_troubleshoot_wine_shortcuts(menu, ctx, window, cx)
}

fn append_installed_play_section(
    mut menu: PopupMenu,
    ctx: &MenuCtx,
    page_entity: Option<&Entity<GamePage>>,
    playable: bool,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    if let Some(page_ent) = page_entity {
        return helpers::append_play_with_submenu(
            menu,
            ctx.id.as_ref(),
            &ctx.game,
            page_ent,
            playable,
            window,
            cx,
        );
    }
    // Context menus (library, sidebar): show launch variants flat at the top.
    // Steam starts its games itself: no Irori logs or update check.
    let variants = if ctx.id.runner.manages_installs() {
        &PLAY_VARIANTS[..]
    } else {
        &[]
    };
    for &(label, icon, params) in variants {
        let i = Arc::clone(&ctx.id);
        let page = ctx.page.clone();
        menu = menu.item(
            PopupMenuItem::new(t(label))
                .icon(icon)
                .disabled(!playable)
                .on_click(move |_, window, cx| {
                    launch(
                        page.as_ref(),
                        &i,
                        params(LaunchParams::default()),
                        window,
                        cx,
                    )
                }),
        );
    }
    if irori_runtime::sandbox::applies_to(ctx.id.runner) && ctx.game.browser_url.is_none() {
        let (i, page, cfg) = (
            Arc::clone(&ctx.id),
            ctx.page.clone(),
            backend(cx).sandbox_of(&ctx.id),
        );
        menu = menu.item(
            PopupMenuItem::new(t("game.menu.play_sandboxed"))
                .icon(IconName::ShieldCheck)
                .disabled(!playable)
                .on_click(move |_, window, cx| {
                    let p = crate::page::sandbox::run_sandboxed_params(cfg, None);
                    launch(page.as_ref(), &i, p, window, cx)
                }),
        );
    }
    menu = irori_ui::user_actions::menu_items(menu, &ctx.id, true, cx);
    if ctx.id.runner == Runner::Emulation {
        menu = menu.item(id_item_owned(
            &ctx.id,
            t("game.play_with.menu"),
            IconName::Joystick,
            false,
            crate::open_play_with_dialog,
        ));
    }
    menu.separator()
}

fn append_manage_submenu(
    menu: PopupMenu,
    ctx: &MenuCtx,
    needs_prepare: bool,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let mut manage = Vec::new();
    if ctx.id.runner.manages_installs()
        && ctx.id.runner != Runner::Emulation
        && ctx.game.browser_url.is_none()
        && ctx
            .game
            .installed_platform()
            .is_none_or(|p| p == InstallPlatform::Windows)
    {
        let label = if needs_prepare {
            t("game.menu.prepare_first_launch")
        } else {
            t("game.menu.rerun_setup")
        };
        manage.push(id_item(
            &ctx.id,
            label,
            IconName::Wrench,
            !ctx.idle,
            |id, w, cx| ops::prepare_game(id, w, cx).detach(),
        ));
        if matches!(
            ctx.id.runner,
            Runner::Itch | Runner::GameJolt | Runner::Zoom | Runner::Sideload
        ) {
            manage.push(id_item_owned(
                &ctx.id,
                t("game.menu.bundled_prerequisites"),
                IconName::Package,
                !ctx.idle,
                crate::prepare_sheet::open_bundled_redists_sheet,
            ));
        }
    }
    // ROMs are the user's files: nothing to verify, update or move.
    let store_managed = !ctx.sideload
        && ctx.id.runner != Runner::Emulation
        && ctx.game.third_party_managed_app.is_none()
        && ctx.manages_installs;
    if store_managed {
        manage.push(id_item(
            &ctx.id,
            t("game.menu.verify"),
            IconName::ShieldCheck,
            !ctx.idle,
            |id, w, cx| ops::verify(id, w, cx).detach(),
        ));
        if ctx.id.runner != Runner::Zoom {
            manage.push(id_item(
                &ctx.id,
                t("game.menu.update_now"),
                IconName::CloudDownload,
                !ctx.idle,
                |id, _, cx| ops::queue_update(id, cx),
            ));
        }
        if matches!(
            ctx.id.runner,
            Runner::Legendary | Runner::Gog | Runner::Itch | Runner::GameJolt
        ) {
            manage.push(id_item_owned(
                &ctx.id,
                t("game.menu.modify"),
                IconName::Layers,
                !ctx.idle,
                install::open_modify_sheet,
            ));
        }
        if redmod::applies(&ctx.game, cx) {
            manage.push(id_item_owned(
                &ctx.id,
                t("game.menu.redmod"),
                IconName::Puzzle,
                !ctx.idle,
                redmod::open_redmod_sheet,
            ));
        }
        if ctx.id.runner != Runner::Steam {
            if ctx.id.runner != Runner::Zoom {
                manage.push(id_item_owned(
                    &ctx.id,
                    t("game.menu.move"),
                    IconName::FolderInput,
                    !ctx.idle,
                    manage::open_move_dialog,
                ));
            }
            manage.push(id_item(
                &ctx.id,
                t("game.menu.change_location"),
                IconName::FolderSearch,
                !ctx.idle,
                ops::change_install_location,
            ));
        }
    }
    if ctx.client {
        manage.push(client_action_item(
            &ctx.id,
            t_args(
                "game.menu.verify_in_client",
                &[("store", ctx.id.runner.store_name())],
            ),
            IconName::ShieldCheck,
            !ctx.idle,
            ClientAction::Verify,
        ));
    }
    // The page has a Mods tab whenever mods apply.
    if ctx.page.is_none() && crate::mods::applies(&ctx.game) {
        let g = Arc::clone(&ctx.game);
        manage.push(
            PopupMenuItem::new(t("game.menu.mods"))
                .icon(IconName::Puzzle)
                .on_click(move |_, window, cx| {
                    crate::mods::open_mods_sheet(Arc::clone(&g), window, cx)
                }),
        );
    }
    group(
        menu,
        IconName::Wrench,
        t("game.menu.group_manage"),
        manage,
        window,
        cx,
    )
}

fn append_troubleshoot_wine_shortcuts(
    mut menu: PopupMenu,
    ctx: &MenuCtx,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let uses_wine = offers_wine_submenu(
        ctx.id.runner,
        ctx.game.installed_platform(),
        irori_core::HostPlatform::current(),
    );
    let mut troubleshoot = Vec::new();
    if ctx.id.runner.manages_installs() {
        troubleshoot.push(id_item_owned(
            &ctx.id,
            t("game.menu.diagnostics"),
            IconName::Stethoscope,
            false,
            crate::open_diagnostics,
        ));
    }
    if ctx.game.is_installed
        && ctx.game.browser_url.is_none()
        && backend(cx).supports_executable_picker(ctx.id.runner)
    {
        troubleshoot.push(id_item_owned(
            &ctx.id,
            t("game.menu.change_executable"),
            IconName::AppWindow,
            false,
            |id, window, cx| irori_ui::exe_picker::open(id, None, window, cx),
        ));
    }
    if ctx.client {
        troubleshoot.push(id_item_owned(
            &ctx.id,
            t("game.menu.launch_options"),
            IconName::SquareTerminal,
            false,
            crate::open_launch_options_dialog,
        ));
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
        wine.push(id_item(
            &ctx.id,
            t("game.menu.open_prefix"),
            IconName::Folder,
            false,
            ops::open_prefix_folder,
        ));
        wine.push(id_item(
            &ctx.id,
            t("game.menu.run_exe"),
            IconName::Terminal,
            !ctx.idle,
            ops::run_exe_in_prefix,
        ));
        wine.push(id_item(
            &ctx.id,
            t("game.menu.winecfg"),
            IconName::Wine,
            !ctx.idle,
            |id, w, cx| ops::winecfg(id, w, cx).detach(),
        ));
        wine.push(id_item(
            &ctx.id,
            SharedString::new_static("Winetricks"),
            IconName::Wrench,
            !ctx.idle,
            |id, w, cx| ops::winetricks(id, w, cx).detach(),
        ));
    }
    // protontricks finds Steam's own Proton prefixes by app ID.
    if cfg!(target_os = "linux") && ctx.id.runner == Runner::Steam {
        wine.push(id_item(
            &ctx.id,
            SharedString::new_static("Protontricks"),
            IconName::Wrench,
            !ctx.idle,
            |id, w, cx| ops::protontricks(id, w, cx).detach(),
        ));
    }
    menu = group(menu, IconName::Wine, t("game.menu.wine"), wine, window, cx);

    let mut shortcuts = Vec::new();
    if ctx.shortcuts_exist != Some(true) {
        shortcuts.push(id_item(
            &ctx.id,
            t("game.menu.add_shortcuts"),
            IconName::Link,
            false,
            |id, w, cx| ops::add_shortcuts(id, false, w, cx).detach(),
        ));
    }
    if ctx.shortcuts_exist != Some(false) {
        shortcuts.push(id_item(
            &ctx.id,
            t("game.menu.remove_shortcuts"),
            IconName::Link2Off,
            false,
            |id, w, cx| ops::remove_shortcuts(id, w, cx).detach(),
        ));
    }
    if ctx.id.runner != Runner::Steam {
        shortcuts.push(id_item(
            &ctx.id,
            t("game.menu.add_to_steam"),
            IconName::Gamepad2,
            false,
            |id, w, cx| ops::add_shortcuts(id, true, w, cx).detach(),
        ));
        shortcuts.push(id_item(
            &ctx.id,
            t("game.menu.remove_from_steam"),
            IconName::CircleMinus,
            false,
            |id, w, cx| ops::remove_from_steam(id, w, cx).detach(),
        ));
    }
    group(
        menu,
        IconName::FolderSymlink,
        t("game.menu.shortcuts"),
        shortcuts,
        window,
        cx,
    )
}

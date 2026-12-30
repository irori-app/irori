//! Installed-game submenus for [`super::build_menu`]: launch variants,
//! Manage, Saves, Troubleshoot, Wine, and Shortcuts.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Entity, Window};
use irori_core::Runner;
use irori_ui::backend;
use irori_ui::i18n::t;

use super::helpers::{self, IdItems, group, offers_wine_submenu};
use super::{MenuCtx, id_item, id_item_owned};
use crate::page::GamePage;
use crate::{install, manage, ops, redmod};

pub(super) fn append_installed_section(
    mut menu: PopupMenu,
    ctx: &MenuCtx,
    open: &mut Vec<PopupMenuItem>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let page_entity = ctx.page.as_ref().and_then(|p| p.upgrade());
    let needs_prepare = page_entity
        .as_ref()
        .is_some_and(|p| p.read(cx).needs_prepare);

    menu = append_installed_play_section(
        menu,
        ctx,
        page_entity.as_ref(),
        ctx.flags.playable,
        window,
        cx,
    );
    menu = append_manage_submenu(menu, ctx, needs_prepare, window, cx);
    menu = helpers::append_saves_submenu(menu, &ctx.id, &ctx.game, ctx.page.is_none(), window, cx);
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
            menu, &ctx.id, &ctx.game, page_ent, playable, window, cx,
        );
    }
    for item in helpers::play_variant_items(&ctx.id, ctx.page.as_ref(), None, playable) {
        menu = menu.item(item);
    }
    if let Some(item) = helpers::sandbox_launch_item(
        &ctx.id,
        &ctx.game,
        ctx.page.as_ref(),
        None,
        None,
        playable,
        cx,
    ) {
        menu = menu.item(item);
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
    let (f, r) = (ctx.flags, ctx.id.runner.clone());
    let busy = !f.idle;
    let host = irori_core::HostPlatform::current();
    let can_prep = helpers::can_prepare_install(&ctx.id, &ctx.game, host);
    let prep_key = if needs_prepare {
        "game.menu.prepare_first_launch"
    } else {
        "game.menu.rerun_setup"
    };
    let sm = helpers::store_managed_install(f.sideload, r.clone(), &ctx.game, f.manages_installs);
    let mut items = IdItems::new(&ctx.id, busy);
    items.push_ref(can_prep, prep_key, IconName::Wrench, |id, w, cx| {
        ops::prepare_game(id, w, cx).detach()
    });
    items.push_owned(
        helpers::can_install_bundled_prerequisites(&ctx.id, &ctx.game),
        "game.menu.bundled_prerequisites",
        IconName::Package,
        crate::prepare_sheet::open_bundled_redists_sheet,
    );
    items.push_ref(
        sm,
        "game.menu.verify",
        IconName::ShieldCheck,
        |id, w, cx| ops::verify(id, w, cx).detach(),
    );
    items.push_ref(
        sm && r != Runner::Zoom,
        "game.menu.update_now",
        IconName::CloudDownload,
        |id, _, cx| ops::queue_update(id, cx),
    );
    items.push_owned(
        sm && matches!(
            r,
            Runner::Legendary | Runner::Gog | Runner::Itch | Runner::GameJolt | Runner::BattleNet
        ),
        "game.menu.modify",
        IconName::Layers,
        install::open_modify_sheet,
    );
    items.push_owned(
        sm && redmod::applies(&ctx.game, cx),
        "game.menu.redmod",
        IconName::Puzzle,
        redmod::open_redmod_sheet,
    );
    items.push_owned(
        sm && r != Runner::Steam && r != Runner::Zoom,
        "game.menu.move",
        IconName::FolderInput,
        manage::open_move_dialog,
    );
    items.push_ref(
        sm && r != Runner::Steam,
        "game.menu.change_location",
        IconName::FolderSearch,
        ops::change_install_location,
    );
    if f.client {
        items.push(helpers::verify_client_item(&ctx.id, busy));
    }
    if ctx.page.is_none()
        && irori_services_mods::supports_mods(&ctx.game)
        && irori_ui::hooks::mod_hooks(cx).sheet.is_some()
    {
        let g = Arc::clone(&ctx.game);
        items.push(
            PopupMenuItem::new(t("game.menu.mods"))
                .icon(IconName::Puzzle)
                .on_click(move |_, window, cx| {
                    if let Some(sheet) = irori_ui::hooks::mod_hooks(cx).sheet {
                        sheet(Arc::clone(&g), window, cx);
                    }
                }),
        );
    }
    group(
        menu,
        IconName::Wrench,
        t("game.menu.group_manage"),
        items.into_vec(),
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
    let (f, busy) = (ctx.flags, !ctx.flags.idle);
    let uses_wine = offers_wine_submenu(
        ctx.id.runner.clone(),
        ctx.game.installed_platform(),
        irori_core::HostPlatform::current(),
    );
    let mut ts = IdItems::new(&ctx.id, false);
    ts.push_owned(
        ctx.id.runner.manages_installs(),
        "game.menu.diagnostics",
        IconName::Stethoscope,
        crate::open_diagnostics,
    );
    ts.push_owned(
        ctx.game.is_installed
            && ctx.game.browser_url.is_none()
            && backend(cx).supports_executable_picker(&ctx.id.runner),
        "game.menu.change_executable",
        IconName::AppWindow,
        |id, w, cx| irori_ui_dialogs::exe_picker::open(id, None, w, cx),
    );
    ts.push_owned(
        f.client,
        "game.menu.launch_options",
        IconName::SquareTerminal,
        crate::open_launch_options_dialog,
    );
    menu = group(
        menu,
        IconName::Stethoscope,
        t("game.menu.group_troubleshoot"),
        ts.into_vec(),
        window,
        cx,
    );

    let mut wine = IdItems::new(&ctx.id, busy);
    if uses_wine {
        wine.push(id_item(
            &ctx.id,
            t("game.menu.open_prefix"),
            IconName::Folder,
            false,
            ops::open_prefix_folder,
        ));
    }
    wine.push_owned(
        uses_wine,
        "game.menu.move_to_prefix",
        IconName::FolderInput,
        irori_ui::hooks::open_move_to_prefix,
    );
    wine.push_ref(
        uses_wine,
        "game.menu.run_exe",
        IconName::Terminal,
        ops::run_exe_in_prefix,
    );
    wine.push_ref(
        uses_wine,
        "game.menu.winecfg",
        IconName::Wine,
        |id, w, cx| ops::winecfg(id, w, cx).detach(),
    );
    wine.push_ref(uses_wine, "Winetricks", IconName::Wrench, |id, w, cx| {
        ops::winetricks(id, w, cx).detach()
    });
    let linux_steam = cfg!(target_os = "linux")
        && ctx.id.runner == Runner::Steam
        && ctx.game.installed_platform() != Some(irori_core::InstallPlatform::Linux);
    wine.push_ref(
        linux_steam,
        "Protontricks",
        IconName::Wrench,
        |id, w, cx| ops::protontricks(id, w, cx).detach(),
    );
    let has_prefix = uses_wine || linux_steam;
    wine.push_owned(
        has_prefix,
        "game.menu.backup_prefix",
        IconName::FileArchive,
        irori_ui::prefix_backup::open_backup_game_prefix_dialog,
    );
    wine.push_owned(
        has_prefix,
        "game.menu.restore_prefix",
        IconName::ArchiveRestore,
        irori_ui::prefix_backup::open_restore_game_prefix_picker,
    );
    wine.push_owned(
        has_prefix,
        "game.menu.prefix_snapshots",
        IconName::Clock,
        irori_ui::prefix_backup::open_game_prefix_snapshots_dialog,
    );
    menu = group(
        menu,
        IconName::Wine,
        t("game.menu.wine"),
        wine.into_vec(),
        window,
        cx,
    );
    helpers::append_shortcuts_submenu(menu, &ctx.id, ctx.shortcuts_exist, window, cx)
}

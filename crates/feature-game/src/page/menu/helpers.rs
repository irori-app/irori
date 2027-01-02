use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Bounds, Context, Entity, Pixels, SharedString, WeakEntity, Window};
use irori_core::{ClientAction, GameId, GameInfo, InstallPlatform, LaunchOption, Runner};
use irori_services::LaunchParams;
use irori_settings_schema::SandboxSettings;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::danger_menu_item;
use irori_ui::{backend, models};

use super::{PLAY_VARIANTS, client_action_item, id_item, id_item_owned, launch};
use crate::page::GamePage;
use crate::state::{ActionInputs, PrimaryAction};
use crate::{manage, ops};

#[derive(Clone, Copy)]
pub(in crate::page) struct MenuFlags {
    pub(super) viewer: bool,
    pub(super) idle: bool,
    pub(super) playable: bool,
    pub(super) manages_installs: bool,
    pub(super) client: bool,
    pub(super) ubisoft_launcher: bool,
    pub(super) sideload: bool,
    pub(super) recomp_in_library: bool,
    pub(super) hidden: bool,
}

impl MenuFlags {
    pub(super) fn of(id: &GameId, game: &GameInfo, cx: &App) -> Self {
        let manages_installs = backend(cx).store_manages_installs(&id.runner);
        let m = models(cx);
        let action = PrimaryAction::from_inputs(&ActionInputs::from_game(
            game,
            m.statuses.read(cx).kind(id),
            &m.downloads.read(cx).queue,
            false,
        ));
        let lib = m.library.read(cx);
        Self {
            viewer: irori_ui::models::viewer_mode(cx),
            idle: action.is_idle(),
            playable: matches!(action, PrimaryAction::Play | PrimaryAction::Update),
            manages_installs,
            client: id.runner == Runner::Steam && !manages_installs,
            ubisoft_launcher: id.runner == Runner::Launchers && id.app_name.starts_with("ubisoft:"),
            sideload: id.runner == Runner::Sideload,
            recomp_in_library: id.runner == Runner::Recomp && lib.snapshot.get(id).is_some(),
            hidden: lib.is_hidden(id),
        }
    }
}

pub(super) fn client_store_name(runner: &Runner, ubisoft_launcher: bool) -> &str {
    if ubisoft_launcher {
        "Ubisoft Connect"
    } else {
        runner.store_name()
    }
}

pub(super) fn store_managed_install(
    sideload: bool,
    runner: Runner,
    game: &GameInfo,
    manages_installs: bool,
) -> bool {
    !sideload
        && runner != Runner::Emulation
        && game.third_party_managed_app.is_none()
        && manages_installs
}

/// Whether `game` supports checking and preparing a Wine/Proton prefix.
pub(super) fn can_prepare_prefix(
    id: &GameId,
    game: &GameInfo,
    host: irori_core::HostPlatform,
) -> bool {
    game.browser_url.is_none()
        && offers_wine_submenu(id.runner.clone(), game.installed_platform(), host)
}

/// Whether `game` supports running first-launch preparation (`ops::prepare_game`):
/// Wine/Proton prefix setup on non-Windows hosts, or native store prerequisites
/// (`Epic`, `GOG`, `Amazon`) on Windows.
pub(super) fn can_prepare_install(
    id: &GameId,
    game: &GameInfo,
    host: irori_core::HostPlatform,
) -> bool {
    if !id.runner.manages_installs() || id.runner == Runner::Emulation || game.browser_url.is_some()
    {
        return false;
    }
    let build = game
        .installed_platform()
        .unwrap_or(InstallPlatform::Windows);
    host.needs_wine(build) || (build == InstallPlatform::Windows && id.runner.has_store_prepare())
}

/// Whether `game` supports scanning and running bundled Windows redistributables
/// (`itch.io`, `Game Jolt`, `ZOOM Platform`, sideloaded) in a prefix or natively on Windows.
pub(super) fn can_install_bundled_prerequisites(id: &GameId, game: &GameInfo) -> bool {
    matches!(
        id.runner,
        Runner::Itch | Runner::GameJolt | Runner::Zoom | Runner::Sideload
    ) && game.browser_url.is_none()
        && game
            .installed_platform()
            .is_none_or(|p| p == InstallPlatform::Windows)
}

pub(super) fn sync_romm_item() -> PopupMenuItem {
    PopupMenuItem::new(t("game.menu.sync_romm"))
        .icon(IconName::RefreshCw)
        .on_click(|_, window, cx| sync_romm(window, cx))
}

pub(super) fn verify_client_item(id: &Arc<GameId>, disabled: bool) -> PopupMenuItem {
    client_action_item(
        id,
        t_args(
            "game.menu.verify_in_client",
            &[("store", id.runner.store_name())],
        ),
        IconName::ShieldCheck,
        disabled,
        ClientAction::Verify,
    )
}

pub(super) fn hide_toggle_item(id: &Arc<GameId>, hidden: bool) -> PopupMenuItem {
    let i = Arc::clone(id);
    let (label, icon) = if hidden {
        (t("game.menu.show_in_library"), IconName::Eye)
    } else {
        (t("game.menu.hide_from_library"), IconName::EyeOff)
    };
    PopupMenuItem::new(label)
        .icon(icon)
        .on_click(move |_, _, cx| ops::set_hidden(&i, !hidden, cx))
}

fn menu_label(key: &'static str) -> SharedString {
    if key.starts_with("game.") {
        t(key)
    } else {
        SharedString::new_static(key)
    }
}

/// Collects conditional game-id menu items sharing a common `Arc<GameId>` and disabled state.
pub(super) struct IdItems<'a> {
    id: &'a Arc<GameId>,
    disabled: bool,
    out: Vec<PopupMenuItem>,
}

impl<'a> IdItems<'a> {
    pub(super) fn new(id: &'a Arc<GameId>, disabled: bool) -> Self {
        Self {
            id,
            disabled,
            out: Vec::new(),
        }
    }

    pub(super) fn push_ref(
        &mut self,
        cond: bool,
        key: &'static str,
        icon: IconName,
        f: fn(&GameId, &mut Window, &mut App),
    ) {
        if cond {
            self.out
                .push(id_item(self.id, menu_label(key), icon, self.disabled, f));
        }
    }

    pub(super) fn push_owned(
        &mut self,
        cond: bool,
        key: &'static str,
        icon: IconName,
        f: fn(GameId, &mut Window, &mut App),
    ) {
        if cond {
            self.out.push(id_item_owned(
                self.id,
                menu_label(key),
                icon,
                self.disabled,
                f,
            ));
        }
    }

    pub(super) fn push(&mut self, item: PopupMenuItem) {
        self.out.push(item);
    }

    pub(super) fn into_vec(self) -> Vec<PopupMenuItem> {
        self.out
    }
}

pub(super) fn push_common_edit_items(
    items: &mut Vec<PopupMenuItem>,
    id: &Arc<GameId>,
    include_links: bool,
) {
    let mut b = IdItems::new(id, false);
    b.push_owned(
        true,
        "game.menu.edit_playtime",
        IconName::Timer,
        crate::playtime_edit::open_playtime_dialog,
    );
    b.push_owned(
        include_links,
        "game.menu.links",
        IconName::ExternalLink,
        irori_ui_dialogs::links::open_links_dialog,
    );
    b.push_owned(
        true,
        "game.menu.manual",
        IconName::BookOpen,
        irori_ui_dialogs::manuals::open_manuals_dialog,
    );
    b.push_owned(
        !matches!(id.runner, Runner::Steam | Runner::Emulation),
        "game.menu.steam_link",
        IconName::Link,
        crate::steam_match::open_steam_link_dialog,
    );
    b.push_owned(
        id.runner == Runner::Emulation,
        "game.menu.ra_link",
        IconName::Trophy,
        crate::ra_link::open_ra_link_dialog,
    );
    items.extend(b.into_vec());
}

pub(super) fn append_copies_submenu(
    menu: PopupMenu,
    id: &Arc<GameId>,
    max_h: Option<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    if irori_ui_dialogs::copies::of(id, cx).len() <= 1 {
        return menu;
    }
    let copy_id = Arc::clone(id);
    submenu(
        menu,
        IconName::Layers,
        t("game.menu.copies"),
        window,
        cx,
        move |mut sub, _, cx| {
            if let Some(h) = max_h {
                sub = sub.scrollable(true).max_h(h);
            }
            irori_ui_dialogs::copies::menu_items(sub, &copy_id, cx)
        },
    )
}

pub(super) fn append_saves_submenu(
    menu: PopupMenu,
    id: &Arc<GameId>,
    game: &Arc<GameInfo>,
    include_sheet: bool,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let offers_sync = crate::sync_saves::offers_sync(game, cx);
    let offers_backups = irori_ui::save_backups::offers_backups(game);
    if !offers_sync && !offers_backups {
        return menu;
    }
    let (saves_id, saves_game) = (Arc::clone(id), Arc::clone(game));
    submenu(
        menu,
        IconName::DatabaseBackup,
        t("game.menu.group_saves"),
        window,
        cx,
        move |ssub, _, cx| {
            let sync_cb = offers_sync.then(|| -> irori_ui::save_backups_menu::SyncSavesCallback {
                let i = Arc::clone(&saves_id);
                Box::new(move |window, cx| crate::sync_saves::sync_saves_now(&i, window, cx))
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
    )
}

pub(super) fn append_shortcuts_submenu(
    menu: PopupMenu,
    id: &Arc<GameId>,
    shortcuts_exist: Option<bool>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let non_steam = id.runner != Runner::Steam;
    let mut b = IdItems::new(id, false);
    b.push_ref(
        shortcuts_exist != Some(true),
        "game.menu.add_shortcuts",
        IconName::Link,
        |id, w, cx| ops::add_shortcuts(id, false, w, cx).detach(),
    );
    b.push_ref(
        shortcuts_exist != Some(false),
        "game.menu.remove_shortcuts",
        IconName::Link2Off,
        |id, w, cx| ops::remove_shortcuts(id, w, cx).detach(),
    );
    b.push_ref(
        non_steam,
        "game.menu.add_to_steam",
        IconName::Gamepad2,
        |id, w, cx| ops::add_shortcuts(id, true, w, cx).detach(),
    );
    b.push_ref(
        non_steam,
        "game.menu.remove_from_steam",
        IconName::CircleMinus,
        |id, w, cx| ops::remove_from_steam(id, w, cx).detach(),
    );
    group(
        menu,
        IconName::FolderSymlink,
        t("game.menu.shortcuts"),
        b.into_vec(),
        window,
        cx,
    )
}

pub(super) fn play_variant_items(
    id: &Arc<GameId>,
    page: Option<&WeakEntity<GamePage>>,
    option: Option<&LaunchOption>,
    playable: bool,
) -> Vec<PopupMenuItem> {
    if !id.runner.manages_installs() {
        return Vec::new();
    }
    PLAY_VARIANTS
        .iter()
        .map(|&(label, icon, params)| {
            let (i, page, opt) = (Arc::clone(id), page.cloned(), option.cloned());
            PopupMenuItem::new(t(label))
                .icon(icon)
                .disabled(!playable)
                .on_click(move |_, window, cx| {
                    let p = params(LaunchParams {
                        option: opt.clone(),
                        ..Default::default()
                    });
                    launch(page.as_ref(), &i, p, window, cx)
                })
        })
        .collect()
}

pub(super) fn sandbox_launch_item(
    id: &Arc<GameId>,
    game: &GameInfo,
    page: Option<&WeakEntity<GamePage>>,
    option: Option<&LaunchOption>,
    configured: Option<SandboxSettings>,
    playable: bool,
    cx: &App,
) -> Option<PopupMenuItem> {
    if !irori_runtime::sandbox::applies_to(&id.runner) || game.browser_url.is_some() {
        return None;
    }
    let cfg = configured.unwrap_or_else(|| backend(cx).sandbox_of(id));
    let (i, page, opt) = (Arc::clone(id), page.cloned(), option.cloned());
    Some(
        PopupMenuItem::new(t("game.menu.play_sandboxed"))
            .icon(IconName::ShieldCheck)
            .disabled(!playable)
            .on_click(move |_, window, cx| {
                let p = crate::page::sandbox::run_sandboxed_params(cfg, opt.clone());
                launch(page.as_ref(), &i, p, window, cx)
            }),
    )
}

pub(super) fn uninstall_danger_item(
    id: &Arc<GameId>,
    game: &GameInfo,
    flags: MenuFlags,
) -> Option<PopupMenuItem> {
    if flags.viewer || (!game.is_installed && crate::is_romm_pc_game(id)) {
        return None;
    }
    if game.is_installed && (flags.client || flags.ubisoft_launcher) {
        let i = Arc::clone(id);
        let store = client_store_name(&id.runner, flags.ubisoft_launcher);
        return Some(
            danger_menu_item(
                t_args("game.menu.uninstall_in_client", &[("store", store)]),
                IconName::Trash,
                !flags.idle,
            )
            .on_click(move |_, window, cx| {
                ops::client_action(&i, ClientAction::Uninstall, window, cx)
            }),
        );
    }
    if (game.is_installed || flags.sideload || flags.recomp_in_library)
        && flags.manages_installs
        && (id.runner != Runner::Emulation || game.installable)
    {
        let label = if !game.is_installed && (flags.sideload || flags.recomp_in_library) {
            t("game.menu.remove_from_library")
        } else {
            t("game.menu.uninstall")
        };
        let i = Arc::clone(id);
        return Some(
            danger_menu_item(label, IconName::Trash, !flags.idle).on_click(move |_, window, cx| {
                manage::open_uninstall_dialog((*i).clone(), window, cx)
            }),
        );
    }
    None
}

/// Build the `Play with >` submenu for the Game Page's unified `Play ▾` menu:
/// store launch options, emulator picker, user actions, sandbox, and one-off
/// launch variants. Returns `menu` unchanged if the game offers none.
pub(super) fn append_play_with_submenu(
    menu: PopupMenu,
    id: &Arc<GameId>,
    game: &GameInfo,
    page_entity: &Entity<GamePage>,
    playable: bool,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let (options, current, configured_sandbox) = {
        let p = page_entity.read(cx);
        let opts = if p.launch_options.len() > 1 {
            p.launch_options.clone()
        } else {
            Vec::new()
        };
        (opts, p.selected_option.clone(), p.sandbox)
    };
    let emulated = id.runner == Runner::Emulation;
    let weak = page_entity.downgrade();
    let sandbox_item = sandbox_launch_item(
        id,
        game,
        Some(&weak),
        current.as_ref(),
        Some(configured_sandbox),
        playable,
        cx,
    );
    let variant_items = play_variant_items(id, Some(&weak), current.as_ref(), playable);
    let has_user_actions = !irori_ui::user_actions::list(id, cx).is_empty();
    let has_tail = sandbox_item.is_some() || !variant_items.is_empty();
    if options.is_empty() && !emulated && !has_user_actions && !has_tail {
        return menu;
    }

    let (sub_id, sub_page) = (Arc::clone(id), page_entity.clone());
    submenu(
        menu,
        IconName::Play,
        t("game.hero.play_with"),
        window,
        cx,
        move |mut sub, _, cx| {
            for option in &options {
                let (page, chosen) = (sub_page.clone(), option.clone());
                sub = sub.item(
                    PopupMenuItem::new(option.label())
                        .checked(current.as_ref() == Some(option))
                        .disabled(!playable)
                        .on_click(move |_, window, cx| {
                            let chosen = chosen.clone();
                            page.update(cx, |p, cx| p.play(Some(chosen), window, cx));
                        }),
                );
            }
            if !options.is_empty() {
                sub = sub.separator();
            }
            if emulated {
                sub = sub
                    .item(id_item_owned(
                        &sub_id,
                        t("game.play_with.menu"),
                        IconName::Joystick,
                        false,
                        crate::open_play_with_dialog,
                    ))
                    .separator();
            }
            sub = irori_ui::user_actions::menu_items(sub, &sub_id, true, cx);
            if has_tail {
                sub = sub.separator();
            }
            if let Some(sb) = sandbox_item {
                sub = sub.item(sb);
            }
            variant_items.into_iter().fold(sub, |m, i| m.item(i))
        },
    )
    .separator()
}

/// Attach a submenu built via [`PopupMenu::build`]; `PopupMenu::render` wires
/// its parent chain and deferred paint priority automatically.
pub(super) fn submenu(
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

/// Attach `items` as a submenu, or inline when there is just one.
pub(super) fn group(
    menu: PopupMenu,
    icon: IconName,
    label: impl Into<SharedString>,
    items: Vec<PopupMenuItem>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    if items.len() < 2 {
        return items.into_iter().fold(menu, |m, i| m.item(i));
    }
    submenu(menu, icon, label, window, cx, move |sub, _, _| {
        items.into_iter().fold(sub, |m, i| m.item(i))
    })
}

/// Whether the game menu offers Irori's Wine entries (prefix folder, run exe,
/// winecfg, Winetricks). Only managed stores have Irori-managed Wine prefixes;
/// Steam manages Proton prefixes itself and emulated ROMs never use Wine.
pub(crate) fn offers_wine_submenu(
    runner: Runner,
    installed_platform: Option<InstallPlatform>,
    host: irori_core::HostPlatform,
) -> bool {
    runner.manages_installs()
        && runner != Runner::Emulation
        && host.needs_wine(installed_platform.unwrap_or(InstallPlatform::Windows))
}

/// Whether the actions menu offers `Sync RomM` for `id`.
pub(crate) fn offers_romm_sync(id: &GameId, viewer: bool, romm_configured: bool) -> bool {
    !viewer && crate::from_romm(id) && romm_configured
}

/// Whether the actions menu offers `Remove from library…` for a RomM game.
/// An installed PC game has "Uninstall…" instead, which can also remove it.
pub(crate) fn offers_romm_remove(id: &GameId, installed: bool, viewer: bool) -> bool {
    !viewer && crate::from_romm(id) && !(installed && crate::is_romm_pc_game(id))
}

/// Whether "Remove from library…" goes on the removed list for this copy: a
/// store's game (not added by hand, not a ROM) that is not installed.
pub(crate) fn offers_store_remove(id: &GameId, game: &GameInfo, viewer: bool) -> bool {
    !viewer
        && !game.is_dlc
        && !game.is_installed
        && !matches!(id.runner, Runner::Sideload | Runner::Emulation)
}

/// Trigger an on-demand RomM library sync and report the result with a toast.
pub(super) fn sync_romm(window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) {
        return;
    }
    let Some(task) = irori_ui::hooks::sync_romm(cx) else {
        return;
    };
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(summary) => {
                    let msg = if summary.games == 1 {
                        t("game.romm.sync_done_one")
                    } else {
                        t_args(
                            "game.romm.sync_done_other",
                            &[("count", &summary.games.to_string())],
                        )
                    };
                    ops::notify_success(msg, window, cx);
                }
                Err(e) => ops::notify_error(t("game.romm.sync_failed"), &e, window, cx),
            });
        })
        .detach();
}

const MENU_ANCHOR_CLEARANCE_REM: f32 = 1.75;
const MENU_VIEWPORT_CLEARANCE_REM: f32 = 2.5;
const MENU_MIN_COMFORTABLE_REM: f32 = 12.;

/// Maximum scrollable height for a game menu so it never overflows `visible`.
pub(in crate::page) fn menu_max_height(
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

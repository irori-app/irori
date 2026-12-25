//! Per-game context menus, collection/copy/manage submenus, and the "…" action button.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::{
    App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::CategoryRef;
use irori_services::smart_categories::matches_rules_only;
use irori_ui::components::context_game::{MenuShortcut, game_actions};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::LibraryView;
use crate::commands::{self, GameCommand, GameState};
use crate::dialogs::collection::open_collection_dialog_with_games;

/// Structured Steam-style game menu groups derived from [`commands::menu`].
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct MenuLayout {
    pub(crate) primary: Vec<GameCommand>,
    pub(crate) favourite: Option<GameCommand>,
    pub(crate) manage_edit: Vec<GameCommand>,
    pub(crate) manage_shortcuts: Vec<GameCommand>,
    pub(crate) manage_files: Vec<GameCommand>,
    pub(crate) danger: Vec<GameCommand>,
}

/// Partition `commands::menu(state)` into the 3-block + `Manage >` + footer layout
/// so every valid command stays reachable while keeping the top level concise.
pub(crate) fn layout_commands(state: &GameState) -> MenuLayout {
    use GameCommand::*;
    let mut out = MenuLayout::default();
    for cmd in commands::menu(state).into_iter().flatten() {
        match cmd {
            Play | Stop | BackToGame | Install | Update | RemoveFromQueue | OpenPage | Settings
            | SyncRomm => {
                out.primary.push(cmd);
            }
            ToggleFavourite => out.favourite = Some(cmd),
            Edit | DownloadMetadata | PlayAsPcGame | RemoveFromRecent | ToggleHidden => {
                out.manage_edit.push(cmd);
            }
            AddShortcut | RemoveShortcut | AddToSteam | RemoveFromSteam => {
                out.manage_shortcuts.push(cmd);
            }
            OpenFolder | Verify | Logs => out.manage_files.push(cmd),
            Uninstall | RemoveFromLibrary => out.danger.push(cmd),
            ToggleCategory(_) | NewCategory | Locate => {}
        }
    }
    out
}

struct ManageSubmenuInput {
    view: WeakEntity<LibraryView>,
    game: Arc<GameInfo>,
    state: GameState,
    edit: Vec<GameCommand>,
    shortcuts: Vec<GameCommand>,
    files: Vec<GameCommand>,
    show_mods: bool,
}

fn populate_manage_submenu(
    mut sub: PopupMenu,
    input: &ManageSubmenuInput,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let gid = input.game.id();
    let can_prepare = super::menu_header::can_prepare_prefix(&input.game, &input.state);
    let has_files_group = !input.files.is_empty() || can_prepare;
    if has_files_group {
        sub = add_commands(sub, &input.view, &gid, &input.files, &input.state, cx);
        if can_prepare {
            sub = sub.item(super::menu_header::prepare_prefix_item(gid.clone(), cx));
        }
    }
    let show_saves = !input.state.viewer_mode
        && input.game.is_installed
        && irori_ui::save_backups::offers_backups(&input.game);
    if input.show_mods || !input.shortcuts.is_empty() || show_saves {
        if has_files_group {
            sub = sub.separator();
        }
        if input.show_mods {
            sub = sub.item(super::menu_header::mods_item(gid.clone()));
        }
        if !input.shortcuts.is_empty() {
            let sc_view = input.view.clone();
            let sc_id = gid.clone();
            let sc_state = input.state.clone();
            let sc_cmds = input.shortcuts.clone();
            sub = sub.submenu_with_icon(
                Some(Icon::new(IconName::FolderSymlink)),
                t("library.menu.shortcuts"),
                window,
                cx,
                move |sc_sub, _, cx| {
                    add_commands(sc_sub, &sc_view, &sc_id, &sc_cmds, &sc_state, cx)
                },
            );
        }
        if show_saves {
            let saves_id = gid.clone();
            let saves_game = input.game.clone();
            sub = sub.submenu_with_icon(
                Some(Icon::new(IconName::DatabaseBackup)),
                t("game.menu.group_saves"),
                window,
                cx,
                move |ssub, _, cx| {
                    irori_ui::save_backups_menu::populate_saves_submenu(
                        ssub,
                        &saves_id,
                        &saves_game,
                        true,
                        None,
                        cx,
                    )
                },
            );
        }
    }
    let has_upper = has_files_group || input.show_mods || !input.shortcuts.is_empty() || show_saves;
    if !input.state.viewer_mode {
        let settings_id = gid.clone();
        if has_upper {
            sub = sub.separator();
        }
        sub = sub.submenu_with_icon(
            Some(Icon::new(IconName::SlidersHorizontal)),
            irori_ui::settings_transfer::submenu_label(),
            window,
            cx,
            move |ssub, _, _| irori_ui::settings_transfer::menu_items(ssub, &settings_id),
        );
    }
    if has_upper || !input.state.viewer_mode {
        sub = sub.separator();
    }
    for cmd in &input.edit {
        if *cmd != GameCommand::ToggleHidden {
            sub = sub.item(command_item(
                &input.view,
                &gid,
                cmd.clone(),
                &input.state,
                cx,
            ));
        }
    }
    sub = copies_menu(sub, &input.view, &input.game, window, cx);
    if let Some(hide_cmd) = input.edit.iter().find(|c| **c == GameCommand::ToggleHidden) {
        sub = sub.item(command_item(
            &input.view,
            &gid,
            hide_cmd.clone(),
            &input.state,
            cx,
        ));
    }
    sub
}

struct OrganizeCtx<'a> {
    view: &'a WeakEntity<LibraryView>,
    game: &'a Arc<GameInfo>,
    id: &'a GameId,
    collection_count: usize,
    play_status: Option<irori_services::PlayStatus>,
}

/// Append Pin-to-sidebar, Collections, active smart-collection toggle, and Play status items.
fn append_organize_items(
    mut menu: PopupMenu,
    ctx: OrganizeCtx<'_>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let OrganizeCtx {
        view,
        game,
        id,
        collection_count,
        play_status: current_play_status,
    } = ctx;
    let col_view = view.clone();
    let col_game = game.clone();
    let collections_label = if collection_count > 0 {
        t_args(
            "library.menu.collections_count",
            &[("count", &collection_count.to_string())],
        )
    } else {
        t("library.menu.collections")
    };
    menu = menu.submenu_with_icon(
        Some(Icon::new(IconName::Layers)),
        collections_label,
        window,
        cx,
        move |sub, _, cx| collections_menu(sub, &col_view, &col_game, cx),
    );
    let active_smart = view
        .upgrade()
        .map(|v| {
            v.read(cx)
                .filters
                .read(cx)
                .filter()
                .smart_categories
                .clone()
        })
        .unwrap_or_default();
    if let Some((sid, sname)) = smart_categories_of(id, cx)
        .into_iter()
        .find(|(sid, _)| active_smart.contains(sid))
    {
        menu = menu.item(toggle_collection_item(
            sid,
            sname,
            game.clone(),
            true,
            true,
            None,
        ));
    }
    let status_id = id.clone();
    let status_icon = super::menu_header::play_status_submenu_icon(current_play_status, cx);
    let status_label = match current_play_status {
        Some(st) => {
            let status_name = irori_ui::play_status::label(st);
            t_args(
                "library.menu.play_status_current",
                &[("status", status_name.as_ref())],
            )
        }
        None => irori_ui::play_status::title(),
    };
    menu.submenu_with_icon(
        Some(status_icon),
        status_label,
        window,
        cx,
        move |sub, _, cx| irori_ui::play_status::menu(sub, &status_id, cx),
    )
}

fn pin_shortcut(id: &GameId, cx: &App) -> MenuShortcut {
    let lib = models(cx).library.read(cx);
    let pinned = lib.user.is_game_pinned(id, lib.snapshot.copies_of(id));
    let pin_id = id.clone();
    MenuShortcut::new(
        t(if pinned {
            "library.categories.unpin"
        } else {
            "library.categories.pin"
        }),
        if pinned {
            IconName::PinOff
        } else {
            IconName::Pin
        },
        pinned,
        move |_, cx| crate::set_game_pinned(&pin_id, !pinned, cx),
    )
}

/// Build a game's menu (used by the context menu and the "…" button).
pub(super) fn game_menu(
    menu: PopupMenu,
    view: &WeakEntity<LibraryView>,
    game: &Arc<GameInfo>,
    in_recent: bool,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some((state, images)) = view.upgrade().map(|v| {
        let id = game.id();
        v.update(cx, |this, cx| this.check_shortcut(&id, cx));
        let lib = v.read(cx);
        (lib.state_for(game, in_recent, cx), lib.images.clone())
    }) else {
        return menu;
    };
    let id = game.id();
    let key = id.key();
    let (playtime_minutes, current_play_status, collection_count) = {
        let lib = models(cx).library.read(cx);
        let playtime = lib.playtime_minutes(&id);
        let status = lib.user.play_status(&key);
        (playtime, status, membership_count(&id, cx))
    };
    let plan = layout_commands(&state);
    let width = window.rem_size() * irori_ui::components::context_game::MENU_WIDTH_REM;
    let mut menu = menu.min_w(width).max_w(width);

    // 0. Identity mini-header (thumbnail, title, store/status/playtime).
    menu = menu.item(super::menu_header::game_menu_header(
        game.clone(),
        state.clone(),
        playtime_minutes,
        width,
        images,
    ));

    // 1. Primary actions: Play/Install, Open game page, Game settings…, user actions.
    let shortcut = |cmd: GameCommand, selected| {
        let v = view.clone();
        let gid = id.clone();
        MenuShortcut::new(
            cmd.label(&state),
            if selected && cmd == GameCommand::ToggleFavourite {
                IconName::StarFill
            } else {
                cmd.icon(&state)
            },
            selected,
            move |w, cx| {
                v.update(cx, |lib, cx| lib.run_command(&gid, cmd.clone(), w, cx))
                    .ok();
            },
        )
    };
    let mut quick = Vec::new();
    if let Some(cmd) = plan.favourite {
        quick.push(shortcut(cmd, state.favourite));
    }
    quick.push(pin_shortcut(&id, cx));
    if plan.primary.contains(&GameCommand::Settings) {
        quick.push(shortcut(GameCommand::Settings, false));
    }
    let primary = plan.primary.iter().find(|cmd| {
        matches!(
            cmd,
            GameCommand::Play
                | GameCommand::BackToGame
                | GameCommand::Stop
                | GameCommand::Install
                | GameCommand::Update
        )
    });
    let primary = primary.unwrap_or(&GameCommand::OpenPage);
    menu = menu.item(game_actions(
        shortcut(primary.clone(), false),
        quick.clone(),
    ));
    for cmd in &plan.primary {
        if cmd != primary && *cmd != GameCommand::Settings {
            menu = menu.item(command_item(view, &id, cmd.clone(), &state, cx));
        }
    }
    if game.is_installed && !irori_ui::user_actions::list(&id, cx).is_empty() {
        let actions_id = id.clone();
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::SquareTerminal)),
            t("library.menu.actions"),
            window,
            cx,
            move |sub, _, cx| irori_ui::user_actions::menu_items(sub, &actions_id, false, cx),
        );
    }

    // 2. Organize: Favorites, Pin to sidebar, Collections >, Play status >.
    menu = menu.separator();
    menu = append_organize_items(
        menu,
        OrganizeCtx {
            view,
            game,
            id: &id,
            collection_count,
            play_status: current_play_status,
        },
        window,
        cx,
    );

    // 3. Manage > submenu: Files & Prefix -> Mods & Shortcuts -> Settings -> Edit & Details.
    let manage = ManageSubmenuInput {
        view: view.clone(),
        game: game.clone(),
        state: state.clone(),
        edit: plan.manage_edit,
        shortcuts: plan.manage_shortcuts,
        files: plan.manage_files,
        show_mods: !state.browser && game.system.is_none(),
    };
    menu = menu.separator().submenu_with_icon(
        Some(Icon::new(IconName::Settings2)),
        t("library.menu.manage"),
        window,
        cx,
        move |sub, window, cx| {
            let mut sub = populate_manage_submenu(sub, &manage, window, cx);
            if !quick.is_empty() {
                sub = sub.separator();
            }
            for action in &quick {
                sub = sub.item(action.item());
            }
            sub
        },
    );

    // 4. Selection + Destructive footer (kept compact without extra slices).
    let is_selecting = view
        .upgrade()
        .is_some_and(|v| v.read(cx).selection.is_active());
    if !is_selecting {
        let select_view = view.clone();
        let select_id = id.clone();
        menu = menu.item(
            PopupMenuItem::element(move |_, _| {
                gpui_kit::component::h_flex()
                    .h(rems(1.85))
                    .items_center()
                    .child(t("library.menu.select_multiple"))
            })
            .icon(Icon::new(IconName::ListChecks))
            .on_click(move |_, _, cx| {
                select_view
                    .update(cx, |this, cx| {
                        this.selection.toggle(&select_id);
                        cx.notify();
                    })
                    .ok();
            }),
        );
    }
    let picked_removable = view.upgrade().and_then(|v| {
        let v = v.read(cx);
        (v.selection.is_active() && v.selection.contains(&id))
            .then(|| v.removal_plan(cx).remove.len())
            .filter(|n| *n > 0)
    });
    if let Some(count) = picked_removable {
        let view = view.clone();
        menu = menu.item(
            PopupMenuItem::new(t_args(
                "library.bulk.remove",
                &[("count", &count.to_string())],
            ))
            .icon(Icon::new(IconName::ListX))
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| this.remove_picked(window, cx))
                    .ok();
            }),
        );
    }
    for cmd in plan.danger {
        if cmd == GameCommand::RemoveFromLibrary && picked_removable.is_some() {
            continue;
        }
        menu = menu.item(command_item(view, &id, cmd, &state, cx));
    }
    menu
}

/// The game's copies on other stores: a submenu to open, prefer or
/// separate them, or, for a game of one copy, combining it with others
/// (picked in selection mode, then combined from the bar).
fn copies_menu(
    menu: PopupMenu,
    view: &WeakEntity<LibraryView>,
    game: &Arc<GameInfo>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let id = game.id();
    if irori_ui::copies::of(&id, cx).len() > 1 {
        return menu.submenu_with_icon(
            Some(Icon::new(IconName::Layers)),
            t("ui.copies.title"),
            window,
            cx,
            move |sub, _, cx| irori_ui::copies::menu_items(sub, &id, cx),
        );
    }
    let (view, title) = (view.clone(), game.title.clone());
    menu.item(
        PopupMenuItem::new(t("library.menu.combine"))
            .icon(Icon::new(IconName::Combine))
            .on_click(move |_, window, cx| {
                let _ = view.update(cx, |this, cx| this.start_combining(&id, cx));
                window.push_notification(
                    Notification::info(t_args("library.combine.hint", &[("title", &title)])),
                    cx,
                );
            }),
    )
}

/// Toggle `game` in or out of hybrid collection `smart_id` with atomic Undo.
fn toggle_collection_item(
    smart_id: String,
    collection_name: String,
    game: Arc<GameInfo>,
    is_member: bool,
    as_quick_remove: bool,
    icon: Option<IconName>,
) -> PopupMenuItem {
    let label = if as_quick_remove {
        t_args(
            "library.menu.remove_from_named_collection",
            &[("name", &collection_name)],
        )
    } else {
        collection_name.clone().into()
    };
    let mut item = PopupMenuItem::new(label);
    if as_quick_remove {
        item = item.icon(Icon::new(IconName::ListX));
    } else if is_member {
        item = item.checked(true);
    } else if let Some(glyph) = icon {
        item = item.icon(Icon::new(glyph));
    }
    let game_id = game.id();
    let game_title = game.title.clone();
    item.on_click(move |_, window, cx| {
        let b = backend(cx);
        let lib = models(cx).library.read(cx);
        let inputs = b.category_inputs();
        let today = chrono::Local::now().date_naive();
        let by_rules = lib.user.smart_categories.get(&smart_id).is_some_and(|cat| {
            matches_rules_only(
                cat,
                &lib.snapshot,
                &lib.user,
                &inputs,
                &game_id,
                today,
                &chrono::Local,
            )
        });
        let ids = vec![game_id.clone()];
        let before = b.userdata.capture(&ids);
        let sid = smart_id.clone();
        let b_run = b.clone();
        irori_ui::state::run_infallible(cx, async move {
            if is_member {
                b_run.remove_from_smart_category_many(&sid, &ids, |_| by_rules);
            } else {
                b_run.add_to_smart_category_many(&sid, &ids, |_| !by_rules);
            }
        })
        .detach();
        let msg = t_args(
            if is_member {
                "library.collection.game_removed"
            } else {
                "library.collection.game_added"
            },
            &[("title", &game_title), ("name", &collection_name)],
        );
        super::bulk::push_undo_notification(
            "undo-toggle-collection",
            Notification::info(msg),
            before,
            window,
            cx,
        );
    })
}

/// The `(id, name)` of the smart categories a game is in, pinned first.
fn smart_categories_of(id: &GameId, cx: &App) -> Vec<(String, String)> {
    let lib = models(cx).library.read(cx);
    lib.user
        .categories_in_order()
        .into_iter()
        .filter_map(|(c, name)| match &c {
            CategoryRef::Smart(sid)
                if irori_ui::categories::contains(&c, id, &lib.user, &lib.categories) =>
            {
                Some((sid.clone(), name))
            }
            _ => None,
        })
        .collect()
}

struct SmartMenuEntry {
    id: String,
    name: String,
    icon: IconName,
    member: bool,
}

/// Unified `Collections >` submenu: all top-bar hybrid collections with
/// checkmarks + "+ New collection…" pre-filling this game + any legacy manual
/// categories below a separator.
fn collections_menu(
    menu: PopupMenu,
    view: &WeakEntity<LibraryView>,
    game: &Arc<GameInfo>,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let id = game.id();
    let key = id.key();
    let (smart_entries, manual_entries): (Vec<SmartMenuEntry>, Vec<(String, bool)>) = {
        let lib = models(cx).library.read(cx);
        let smart = lib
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
                let member = irori_ui::categories::contains(&c, &id, &lib.user, &lib.categories);
                let icon = irori_ui::categories::icon_for(&c, cat.look.icon.as_deref());
                Some(SmartMenuEntry {
                    id: sid.clone(),
                    name,
                    icon,
                    member,
                })
            })
            .collect();
        let manual = lib
            .user
            .categories
            .iter()
            .map(|(name, set)| (name.clone(), set.contains(&key)))
            .collect();
        (smart, manual)
    };

    let mut menu = menu;
    if smart_entries.is_empty() && manual_entries.is_empty() {
        menu = menu.label(t("library.menu.no_collections"));
    }
    for entry in &smart_entries {
        menu = menu.item(toggle_collection_item(
            entry.id.clone(),
            entry.name.clone(),
            game.clone(),
            entry.member,
            false,
            Some(entry.icon),
        ));
    }
    if !smart_entries.is_empty() {
        menu = menu.separator();
    }
    let initial_key = key.clone();
    menu = menu.item(
        PopupMenuItem::new(t("library.collection.new_menu"))
            .icon(Icon::new(IconName::Plus))
            .on_click(move |_, window, cx| {
                open_collection_dialog_with_games(None, vec![initial_key.clone()], window, cx);
            }),
    );

    if !manual_entries.is_empty() {
        let state = GameState::default();
        menu = menu.separator().label(t("library.menu.manual_categories"));
        for (name, member) in manual_entries {
            menu = menu.item(
                command_item(view, &id, GameCommand::ToggleCategory(name), &state, cx)
                    .checked(member),
            );
        }
    }
    menu
}

fn add_commands(
    mut menu: PopupMenu,
    view: &WeakEntity<LibraryView>,
    id: &GameId,
    commands: &[GameCommand],
    state: &GameState,
    cx: &App,
) -> PopupMenu {
    for cmd in commands {
        menu = menu.item(command_item(view, id, cmd.clone(), state, cx));
    }
    menu
}

fn command_item(
    view: &WeakEntity<LibraryView>,
    id: &GameId,
    command: GameCommand,
    state: &GameState,
    cx: &App,
) -> PopupMenuItem {
    let view = view.clone();
    let id = id.clone();
    let label = command.label(state);
    let is_category = matches!(command, GameCommand::ToggleCategory(_));
    let tone = if matches!(
        command,
        GameCommand::Play | GameCommand::BackToGame | GameCommand::Install | GameCommand::Update
    ) {
        irori_ui::style::MenuItemTone::Primary
    } else if matches!(
        command,
        GameCommand::Uninstall | GameCommand::RemoveFromLibrary | GameCommand::Stop
    ) {
        irori_ui::style::MenuItemTone::Danger
    } else {
        irori_ui::style::MenuItemTone::Default
    };
    let item = if is_category {
        PopupMenuItem::new(label)
    } else {
        let theme = cx.theme();
        let mut icon = Icon::new(command.icon(state));
        if let Some(color) = tone.color(theme) {
            icon = icon.text_color(color);
        } else if command == GameCommand::ToggleFavourite && state.favourite {
            icon = icon.text_color(theme.warning);
        }
        irori_ui::style::styled_menu_item(label, icon, tone, Some(rems(1.85)), false)
    };
    item.on_click(move |_, window, cx| {
        let command = command.clone();
        view.update(cx, |this, cx| this.run_command(&id, command, window, cx))
            .ok();
    })
}

impl LibraryView {
    pub(super) fn attach_game_menu(
        &self,
        button: Button,
        game: &Arc<GameInfo>,
        in_recent: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let open_view = view.clone();
        let menu_game = game.clone();
        let open_id = game.id();
        button
            .dropdown_menu(move |menu, window, cx| {
                game_menu(menu, &view, &menu_game, in_recent, window, cx)
            })
            .on_open_change(move |open, _, cx| {
                let id = open_id.clone();
                let open = *open;
                open_view
                    .update(cx, |this, cx| {
                        this.menu_open = open.then_some(id);
                        cx.notify();
                    })
                    .ok();
            })
    }

    /// The visible "…" button opening the same menu as a right-click.
    pub(super) fn more_button(
        &self,
        game: &Arc<GameInfo>,
        in_recent: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = game.id().key();
        let button = Button::new(ElementId::Name(format!("tile-more:{key}").into()))
            .small()
            .icon(IconName::Ellipsis)
            .tooltip(t("library.tile.more_actions"));
        div()
            .id(ElementId::Name(format!("tile-more-wrap:{key}").into()))
            .flex_shrink_0()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(self.attach_game_menu(button, game, in_recent, cx))
    }

    /// Translucent circular "…" button paired with the hover action capsule on
    /// grid cover tiles (height matched to `tile-primary`).
    pub(super) fn cover_more_button(
        &self,
        game: &Arc<GameInfo>,
        in_recent: bool,
        large: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = game.id().key();
        let more_key = key.clone();
        let theme = cx.theme();
        let button = Button::new(ElementId::Name(format!("tile-more:{key}").into()))
            .ghost()
            .rounded_full()
            .tooltip(t("library.tile.more_actions"));
        let button = if large {
            button
                .size(rems(2.5))
                .p_0()
                .accessibility_label(t("library.tile.more_actions"))
                .child(Icon::new(IconName::Ellipsis).size_5())
        } else {
            button.icon(IconName::Ellipsis)
        };
        div()
            .id(ElementId::Name(format!("tile-more-wrap:{key}").into()))
            .debug_selector(move || format!("tile-more-wrap:{more_key}"))
            .flex_shrink_0()
            .rounded_full()
            .bg(theme.background.opacity(0.76))
            .border_1()
            .border_color(theme.foreground.opacity(0.2))
            .shadow_md()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(self.attach_game_menu(button, game, in_recent, cx))
    }
}

#[cfg(test)]
#[path = "menus_tests.rs"]
mod tests;

fn membership_count(id: &GameId, cx: &App) -> usize {
    let key = id.key();
    let lib = models(cx).library.read(cx);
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
    smart_count + manual_count
}

//! Collection membership and reversible changes in game menus.
use super::*;

/// Toggle `game` in or out of hybrid collection `smart_id` with atomic Undo.
pub(super) fn toggle_collection_item(
    smart_id: String,
    collection_name: String,
    game: Arc<GameInfo>,
    is_member: bool,
    as_quick_remove: bool,
    icon: Option<irori_ui::categories::CategoryIcon>,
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
        super::super::bulk::push_undo_notification(
            "undo-toggle-collection",
            Notification::info(msg),
            before,
            window,
            cx,
        );
    })
}

/// The `(id, name)` of the smart categories a game is in, pinned first.
pub(super) fn smart_categories_of(id: &GameId, cx: &App) -> Vec<(String, String)> {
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
    icon: irori_ui::categories::CategoryIcon,
    member: bool,
}

/// Unified `Collections >` submenu: all top-bar hybrid collections with
/// checkmarks + "+ New collection…" pre-filling this game + any legacy manual
/// categories below a separator.
pub(super) fn collections_menu(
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

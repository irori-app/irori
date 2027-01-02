//! Copies helpers.
use super::*;
/// The game's copies on other stores: a submenu to open, prefer or
/// separate them, or, for a game of one copy, combining it with others
/// (picked in selection mode, then combined from the bar).
pub(super) fn copies_menu(
    menu: PopupMenu,
    view: &WeakEntity<LibraryView>,
    game: &Arc<GameInfo>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let id = game.id();
    if irori_ui_dialogs::copies::of(&id, cx).len() > 1 {
        return menu.submenu_with_icon(
            Some(Icon::new(IconName::Layers)),
            t("ui.copies.title"),
            window,
            cx,
            move |s, w, cx| irori_ui_dialogs::copies::menu_items(scrollable_submenu(s, w), &id, cx),
        );
    }
    let (view, title) = (view.clone(), game.title.clone());
    menu.item(
        PopupMenuItem::new(t("library.menu.combine"))
            .icon(Icon::new(IconName::Combine))
            .on_click(move |_, window, cx| {
                if view
                    .update(cx, |this, cx| this.start_combining(&id, cx))
                    .is_err()
                {
                    return;
                }
                window.push_notification(
                    Notification::info(t_args("library.combine.hint", &[("title", &title)])),
                    cx,
                );
            }),
    )
}

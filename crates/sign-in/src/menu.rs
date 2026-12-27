//! The menu bar: on macOS a page only gets Cut, Copy, Paste and the other
//! editing keys through menu items that carry them.

use muda::{Menu, PredefinedMenuItem, Submenu};
use serde_json::{Map, Value};

/// Install the menu bar, with item names from `labels` where given.
/// Keep the menu alive while the window is.
pub fn install(labels: &Map<String, Value>) -> Option<Menu> {
    let label = |key: &str| labels.get(key).and_then(Value::as_str);
    let menu = Menu::new();
    let app = Submenu::with_items(
        "Irori",
        true,
        &[
            &PredefinedMenuItem::close_window(label("close_window")),
            &PredefinedMenuItem::quit(label("quit")),
        ],
    )
    .ok()?;
    let edit = Submenu::with_items(
        label("edit").unwrap_or("Edit"),
        true,
        &[
            &PredefinedMenuItem::undo(label("undo")),
            &PredefinedMenuItem::redo(label("redo")),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(label("cut")),
            &PredefinedMenuItem::copy(label("copy")),
            &PredefinedMenuItem::paste(label("paste")),
            &PredefinedMenuItem::select_all(label("select_all")),
        ],
    )
    .ok()?;
    menu.append_items(&[&app, &edit]).ok()?;
    menu.init_for_nsapp();
    Some(menu)
}

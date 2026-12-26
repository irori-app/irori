//! "Edit time played…" entry point delegated to `irori-stats` via [`irori_ui::hooks`].

use gpui_kit::{App, Window};
use irori_core::GameId;

/// Open "Edit time played…" (total adjustment + dated/monthly manual sessions) for `id`.
pub fn open_playtime_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    irori_ui::hooks::open_playtime_dialog(id, window, cx);
}

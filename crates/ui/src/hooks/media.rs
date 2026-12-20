//! ScreenScraper media download and scrape dialog hook wrappers.

use gpui_kit::{App, Window};
use irori_core::GameId;

use super::Hooks;

/// Download ScreenScraper media for `id` (or prompt for inline login if signed out).
pub fn download_media_for_game(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.download_media_for_game.clone())
    {
        open(id, window, cx);
    }
}

/// Open the ScreenScraper download dialog for `ids` (inline login or batch options).
pub fn open_scrape_dialog(ids: Vec<GameId>, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_scrape_dialog.clone())
    {
        open(ids, window, cx);
    }
}

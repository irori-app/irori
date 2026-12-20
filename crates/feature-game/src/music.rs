//! A game's own music on its page (`irori_services::music`): its folder,
//! and the "Music…" dialog to manage its songs ([`dialog`]).

mod dialog;

use gpui_kit::{App, Window};
use irori_core::GameId;
use irori_ui::backend;
use irori_ui::i18n::t;

use crate::ops;
pub use dialog::open_music_dialog;

/// Open the game's music folder, creating it the first time so the user
/// has somewhere to drop the songs.
pub(crate) fn open_music_folder(id: &GameId, window: &mut Window, cx: &mut App) {
    let (b, game) = (backend(cx), id.clone());
    ops::run_reporting(
        window,
        cx,
        t("game.ops.open_failed"),
        async move {
            b.spawn_blocking(move || irori_services::music::ensure_folder(&game))
                .await
                .map_err(anyhow::Error::from)?
        },
        ops::open_path,
    )
    .detach();
}

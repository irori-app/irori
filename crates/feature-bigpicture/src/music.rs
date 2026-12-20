//! The focused game's own music in Big Picture (`iroriBigPicture.gameMusic`,
//! `irori_services::music`). It follows the backdrop: when the focus rests
//! on a game, that game's music fades in and the previous one fades out.
//! Kept apart from the view, which holds nothing of it.

use gpui_kit::{App, Global};
use irori_core::GameId;
use irori_services::music::GameMusic;

/// What plays now, and for which game.
#[derive(Default)]
struct Playing(Option<(GameId, GameMusic)>);

impl Global for Playing {}

/// Play `game`'s music, or nothing for `None`. Leaves the music alone when
/// it is already that game's.
pub(crate) fn follow(game: Option<GameId>, cx: &mut App) {
    let (enabled, volume) = {
        let prefs = &irori_ui::models(cx).settings.read(cx).app.big_picture;
        (prefs.game_music, prefs.music_gain())
    };
    let wanted = game.filter(|_| enabled);
    let now = cx.default_global::<Playing>();
    if now.0.as_ref().map(|(id, _)| id) == wanted.as_ref() {
        return;
    }
    // Dropping what played fades it out while the next one fades in.
    now.0 = None;
    if cfg!(test) {
        // Tests never play sound on the computer running them.
        return;
    }
    if let Some(id) = wanted {
        let music = irori_ui::backend(cx).play_game_music(&id, volume);
        cx.default_global::<Playing>().0 = Some((id, music));
    }
}

/// Stop the music (Big Picture closed).
pub(crate) fn stop(cx: &mut App) {
    if let Some(playing) = cx.try_global::<Playing>()
        && playing.0.is_some()
    {
        cx.set_global(Playing::default());
    }
}

//! The focused game's own music in Big Picture (`iroriBigPicture.gameMusic`,
//! `irori_services::music`). It follows the backdrop: when the focus rests
//! on a game, that game's music fades in and the previous one fades out.
//!
//! It pauses (fades out and goes on from there later) while the window
//! isn't active and while the intro plays, and stops while a game launches
//! or runs, coming back once it ends. Volume and the setting apply as they
//! change. The view tells [`sync`] what it shows; the settings and the
//! games' statuses are watched here ([`install`]), so the view keeps
//! nothing of it.

use std::time::Duration;

use gpui_kit::{App, Global};
use irori_core::{GameId, StatusKind};
use irori_services::music::GameMusic;

/// How long a launch may hold the music without the game's status showing
/// it, in case the launch never got going.
const LAUNCH_HOLD_CAP: Duration = Duration::from_secs(60);

/// What Big Picture shows, as the music needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scene {
    /// The game the focus rests on (the backdrop's).
    pub focused: Option<GameId>,
    pub window_active: bool,
    pub intro: bool,
}

/// A launch asked for, until the game's status shows it ended or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Launch {
    id: GameId,
    /// The game's status was seen busy (launching, playing) since.
    seen_busy: bool,
}

#[derive(Default)]
struct Music {
    scene: Option<Scene>,
    launch: Option<Launch>,
    playing: Option<(GameId, GameMusic)>,
    /// A game whose songs are being changed: its music stays off until
    /// [`play_from`] brings it back.
    hushed: Option<GameId>,
    /// The song (a file name) the next music started for the game plays
    /// first.
    first: Option<(GameId, String)>,
}

impl Global for Music {}

/// What should be heard.
#[derive(Debug, PartialEq, Eq)]
enum Wanted {
    Nothing,
    /// The game's music, faded out for now.
    Paused(GameId),
    Playing(GameId),
}

/// What should be heard for `scene`, the music `enabled` or not, and a
/// game launching or running (`game_busy`).
fn wanted(scene: Option<&Scene>, enabled: bool, game_busy: bool) -> Wanted {
    let Some(scene) = scene else {
        return Wanted::Nothing;
    };
    match &scene.focused {
        Some(id) if enabled && !game_busy => {
            if scene.window_active && !scene.intro {
                Wanted::Playing(id.clone())
            } else {
                Wanted::Paused(id.clone())
            }
        }
        _ => Wanted::Nothing,
    }
}

/// Whether a launch is over, its game's status now `status`.
fn launch_over(launch: &mut Launch, status: Option<StatusKind>) -> bool {
    match status {
        Some(StatusKind::Error | StatusKind::Canceled) => true,
        Some(kind) if kind.is_busy() => {
            launch.seen_busy = true;
            false
        }
        _ => launch.seen_busy,
    }
}

/// Watch the settings and the games' statuses. Called once at start.
pub(crate) fn install(cx: &mut App) {
    let Some(models) = cx.try_global::<irori_ui::Models>() else {
        return;
    };
    let (settings, statuses) = (models.settings.clone(), models.statuses.clone());
    cx.observe(&settings, |_, cx| refresh(cx)).detach();
    cx.observe(&statuses, |_, cx| refresh(cx)).detach();
}

/// Big Picture shows `scene` now.
pub(crate) fn sync(scene: Scene, cx: &mut App) {
    let music = cx.default_global::<Music>();
    if music.scene.as_ref() == Some(&scene) {
        return;
    }
    music.scene = Some(scene);
    refresh(cx);
}

/// A game is being launched: stop the music until it ends.
pub(crate) fn hold_for_launch(id: GameId, cx: &mut App) {
    cx.default_global::<Music>().launch = Some(Launch {
        id: id.clone(),
        seen_busy: false,
    });
    refresh(cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(LAUNCH_HOLD_CAP).await;
        cx.update(|cx| {
            let music = cx.default_global::<Music>();
            if music
                .launch
                .as_ref()
                .is_some_and(|l| l.id == id && !l.seen_busy)
            {
                music.launch = None;
                refresh(cx);
            }
        });
    })
    .detach();
}

/// Start `id`'s music again from `song` (a file name), or from its main
/// song, if Big Picture is playing it or would be: to listen to a song, or
/// after its songs changed.
pub(crate) fn play_from(id: &GameId, song: Option<String>, cx: &mut App) {
    let music = cx.default_global::<Music>();
    if music.hushed.as_ref() == Some(id) {
        music.hushed = None;
    }
    if music.playing.as_ref().is_some_and(|(now, _)| now == id) {
        music.playing = None;
    }
    music.first = song.map(|song| (id.clone(), song));
    refresh(cx);
    cx.default_global::<Music>().first = None;
}

/// Fade `id`'s music out and keep it off, so its songs can be changed
/// without one of them being read, until [`play_from`].
pub(crate) fn hush(id: &GameId, cx: &mut App) {
    cx.default_global::<Music>().hushed = Some(id.clone());
    refresh(cx);
}

/// Big Picture closed: stop the music and forget what it showed.
pub(crate) fn stop(cx: &mut App) {
    if cx.has_global::<Music>() {
        cx.set_global(Music::default());
    }
}

/// Bring the music in line with what Big Picture shows, the settings and
/// the games.
fn refresh(cx: &mut App) {
    if !cx.has_global::<Music>() {
        return;
    }
    let (enabled, volume) = {
        let prefs = &irori_ui::models(cx).settings.read(cx).app.big_picture;
        (prefs.game_music, prefs.music_gain())
    };
    let backend = irori_ui::backend(cx);
    // The registry, not the status model, which catches up through batched
    // events.
    let launch_status = |id: &GameId| backend.statuses.get(id).map(|s| s.kind);
    let running = !backend.running_games().is_empty();
    let music = cx.default_global::<Music>();
    if let Some(launch) = &mut music.launch
        && launch_over(launch, launch_status(&launch.id.clone()))
    {
        music.launch = None;
    }
    let game_busy = running || music.launch.is_some();
    let (id, paused) = match wanted(music.scene.as_ref(), enabled, game_busy) {
        Wanted::Paused(id) | Wanted::Playing(id) if music.hushed.as_ref() == Some(&id) => {
            music.playing = None;
            return;
        }
        Wanted::Nothing => {
            // Dropping it fades it out.
            music.playing = None;
            return;
        }
        Wanted::Paused(id) => (id, true),
        Wanted::Playing(id) => (id, false),
    };
    if let Some((now, playing)) = &music.playing
        && *now == id
    {
        playing.set_volume(volume);
        playing.set_paused(paused);
        return;
    }
    // Another game: the previous one fades out while this one fades in. A
    // paused game's music waits to start until it is heard.
    music.playing = None;
    if paused || cfg!(test) {
        // Tests never play sound on the computer running them.
        return;
    }
    let first = music
        .first
        .take()
        .filter(|(game, _)| *game == id)
        .map(|(_, song)| song);
    let started = backend.play_game_music(&id, first, volume, false);
    cx.default_global::<Music>().playing = Some((id, started));
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;

    use super::*;

    fn scene(window_active: bool, intro: bool) -> Scene {
        Scene {
            focused: Some(GameId::new(Runner::Steam, "620")),
            window_active,
            intro,
        }
    }

    #[test]
    fn plays_the_focused_game_unless_something_silences_it() {
        let id = GameId::new(Runner::Steam, "620");
        let playing = scene(true, false);
        assert_eq!(
            wanted(Some(&playing), true, false),
            Wanted::Playing(id.clone())
        );
        assert_eq!(
            wanted(Some(&scene(false, false)), true, false),
            Wanted::Paused(id.clone())
        );
        assert_eq!(
            wanted(Some(&scene(true, true)), true, false),
            Wanted::Paused(id)
        );
        assert_eq!(
            wanted(Some(&playing), false, false),
            Wanted::Nothing,
            "setting off"
        );
        assert_eq!(
            wanted(Some(&playing), true, true),
            Wanted::Nothing,
            "a game runs"
        );
        assert_eq!(
            wanted(None, true, false),
            Wanted::Nothing,
            "Big Picture closed"
        );
        let nothing_focused = Scene {
            focused: None,
            ..playing
        };
        assert_eq!(wanted(Some(&nothing_focused), true, false), Wanted::Nothing);
    }

    #[test]
    fn a_launch_holds_until_the_game_was_busy_and_is_not_anymore() {
        let mut launch = Launch {
            id: GameId::new(Runner::Steam, "620"),
            seen_busy: false,
        };
        // A status left from an earlier run doesn't end the hold.
        assert!(!launch_over(&mut launch, Some(StatusKind::Done)));
        assert!(!launch_over(&mut launch, None));
        assert!(!launch_over(&mut launch, Some(StatusKind::Launching)));
        assert!(!launch_over(&mut launch, Some(StatusKind::Playing)));
        assert!(
            launch_over(&mut launch, Some(StatusKind::Done)),
            "the game ended"
        );

        let mut failed = Launch {
            id: GameId::new(Runner::Steam, "620"),
            seen_busy: false,
        };
        assert!(launch_over(&mut failed, Some(StatusKind::Error)));
    }
}

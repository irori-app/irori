//! A game's own music while its page is open (`iroriUi.gamePageMusic`, off
//! unless turned on; Big Picture plays it on its own). Opening the page of
//! a game with songs fades its music in, the main song first; leaving the
//! page fades it out.
//!
//! It pauses (and goes on from there later) while Irori's window isn't
//! active, while a trailer plays with its sound on, and while the user
//! paused it from the page. It stops while a game launches or runs and
//! while the game's "Music…" dialog is open, whose songs may change.
//!
//! The route, the settings and the games' statuses are watched here
//! ([`install`]); the page's music pill reports the window and the trailer
//! ([`set_window_active`], [`set_trailer_sounding`]) and shows the song.

use gpui_kit::{App, AppContext as _, Context, Entity, Global, Task};
use irori_core::{GameId, StatusKind};
use irori_services::music::GameMusic;
use irori_ui::Route;

/// What decides the music, read from the app at each change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Scene {
    /// The game whose page is open.
    page: Option<GameId>,
    enabled: bool,
    /// A game is launching or running.
    game_busy: bool,
    window_active: bool,
    trailer_sounding: bool,
    /// The game whose "Music…" dialog is open.
    dialog: Option<GameId>,
    /// The game the user paused on its page.
    user_paused: Option<GameId>,
}

/// What should be heard.
#[derive(Debug, PartialEq, Eq)]
enum Wanted {
    Nothing,
    /// The game's music, faded out for now.
    Paused(GameId),
    Playing(GameId),
}

fn wanted(scene: &Scene) -> Wanted {
    let Some(id) = scene.page.clone() else {
        return Wanted::Nothing;
    };
    if !scene.enabled || scene.game_busy || scene.dialog.as_ref() == Some(&id) {
        return Wanted::Nothing;
    }
    let quiet =
        !scene.window_active || scene.trailer_sounding || scene.user_paused.as_ref() == Some(&id);
    if quiet {
        Wanted::Paused(id)
    } else {
        Wanted::Playing(id)
    }
}

/// The music of the open page, as the pill shows it.
#[derive(Default)]
pub(crate) struct PageMusic {
    window_active: bool,
    trailer_sounding: bool,
    dialog: Option<GameId>,
    user_paused: Option<GameId>,
    playing: Option<(GameId, GameMusic)>,
    /// The song playing (its file name), once the music has started one.
    song: Option<String>,
    /// Follows the songs of [`Self::playing`].
    _song_watch: Option<Task<()>>,
}

struct Handle(Entity<PageMusic>);

impl Global for Handle {}

/// Watch the route, the settings and the games' statuses. Called once at
/// start.
pub(crate) fn install(cx: &mut App) {
    let Some(models) = cx.try_global::<irori_ui::Models>() else {
        return;
    };
    let (settings, statuses) = (models.settings.clone(), models.statuses.clone());
    let Some(navigator) = navigator(cx) else {
        return;
    };
    let music = cx.new(|_| PageMusic {
        window_active: true,
        ..PageMusic::default()
    });
    cx.set_global(Handle(music));
    cx.observe(&settings, |_, cx| refresh(cx)).detach();
    cx.observe(&statuses, |_, cx| refresh(cx)).detach();
    cx.observe(&navigator, |_, cx| refresh(cx)).detach();
}

fn navigator(cx: &App) -> Option<Entity<irori_ui::nav::Navigator>> {
    cx.try_global::<irori_ui::nav::NavigatorHandle>()
        .map(|nav| nav.0.clone())
}

/// The music's state, for the pill to show and watch.
pub(crate) fn model(cx: &App) -> Option<Entity<PageMusic>> {
    cx.try_global::<Handle>().map(|h| h.0.clone())
}

/// The song `id`'s page plays (its file name) and whether the user paused
/// it, while its music plays.
pub(crate) fn now_playing(id: &GameId, cx: &App) -> Option<(String, bool)> {
    let music = model(cx)?;
    let music = music.read(cx);
    let (playing, _) = music.playing.as_ref()?;
    if playing != id {
        return None;
    }
    let paused = music.user_paused.as_ref() == Some(id);
    music.song.clone().map(|song| (song, paused))
}

pub(crate) fn set_window_active(active: bool, cx: &mut App) {
    update(cx, |m| m.window_active = active);
}

pub(crate) fn set_trailer_sounding(sounding: bool, cx: &mut App) {
    update(cx, |m| m.trailer_sounding = sounding);
}

/// Pause `id`'s music for this visit of its page, or go on with it.
pub(crate) fn toggle_pause(id: &GameId, cx: &mut App) {
    update(cx, |m| {
        m.user_paused = match m.user_paused.take() {
            Some(paused) if paused == *id => None,
            _ => Some(id.clone()),
        };
    });
}

/// `id`'s "Music…" dialog opened: its music stops, so the songs can change
/// without one being read, until [`dialog_closed`].
pub(crate) fn dialog_opened(id: &GameId, cx: &mut App) {
    update(cx, |m| m.dialog = Some(id.clone()));
}

/// The dialog closed: the music starts again with the songs as they are now.
pub(crate) fn dialog_closed(id: &GameId, cx: &mut App) {
    update(cx, |m| {
        if m.dialog.as_ref() == Some(id) {
            m.dialog = None;
        }
    });
}

fn update(cx: &mut App, change: impl FnOnce(&mut PageMusic)) {
    if let Some(music) = model(cx) {
        music.update(cx, |m, _| change(m));
        refresh(cx);
    }
}

/// Bring the music in line with the page, the settings and the games.
fn refresh(cx: &mut App) {
    let Some(music) = model(cx) else {
        return;
    };
    let page = navigator(cx).and_then(|nav| match nav.read(cx).current() {
        Route::Game(id) => Some(id.clone()),
        _ => None,
    });
    let (enabled, volume) = {
        let app = &irori_ui::models(cx).settings.read(cx).app;
        (app.ui.game_page_music, app.big_picture.music_gain())
    };
    let backend = irori_ui::backend(cx);
    // The registry, not the status model, which catches up through batched
    // events.
    let launching = page
        .as_ref()
        .is_some_and(|id| backend.statuses.get(id).map(|s| s.kind) == Some(StatusKind::Launching));
    let game_busy = launching || !backend.running_games().is_empty();
    music.update(cx, |m, cx| {
        if m.user_paused.is_some() && m.user_paused != page {
            // Pausing lasts as long as the visit to the page.
            m.user_paused = None;
        }
        let scene = Scene {
            page,
            enabled,
            game_busy,
            window_active: m.window_active,
            trailer_sounding: m.trailer_sounding,
            dialog: m.dialog.clone(),
            user_paused: m.user_paused.clone(),
        };
        let (id, paused) = match wanted(&scene) {
            Wanted::Nothing => {
                m.stop(cx);
                return;
            }
            Wanted::Paused(id) => (id, true),
            Wanted::Playing(id) => (id, false),
        };
        if let Some((now, playing)) = &m.playing
            && *now == id
        {
            playing.set_volume(volume);
            playing.set_paused(paused);
            return;
        }
        m.stop(cx);
        // A paused game's music waits to start until it is heard. Tests
        // never play sound on the computer running them.
        if paused || cfg!(test) {
            return;
        }
        let started = backend.play_game_music(&id, None, volume, false);
        m.follow_songs(&started, cx);
        m.playing = Some((id, started));
    });
}

impl PageMusic {
    /// Fade the music out (dropping it does) and forget its song.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.playing.take().is_some() || self.song.is_some() {
            self.song = None;
            self._song_watch = None;
            cx.notify();
        }
    }

    fn follow_songs(&mut self, music: &GameMusic, cx: &mut Context<Self>) {
        let mut now = music.now_playing();
        self._song_watch = Some(cx.spawn(async move |this, cx| {
            while now.changed().await {
                let song = now.song();
                let shown = this.update(cx, |m, cx| {
                    m.song = song;
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;

    use super::*;

    fn game(name: &str) -> GameId {
        GameId::new(Runner::Sideload, name)
    }

    fn on_page(id: &GameId) -> Scene {
        Scene {
            page: Some(id.clone()),
            enabled: true,
            game_busy: false,
            window_active: true,
            trailer_sounding: false,
            dialog: None,
            user_paused: None,
        }
    }

    #[test]
    fn the_open_page_plays_its_game_music_when_turned_on() {
        let id = game("a");
        assert_eq!(wanted(&on_page(&id)), Wanted::Playing(id.clone()));
        let off = Scene {
            enabled: false,
            ..on_page(&id)
        };
        assert_eq!(wanted(&off), Wanted::Nothing);
        let elsewhere = Scene {
            page: None,
            ..on_page(&id)
        };
        assert_eq!(wanted(&elsewhere), Wanted::Nothing);
    }

    #[test]
    fn it_pauses_for_the_window_a_trailer_with_sound_and_the_user() {
        let id = game("a");
        for scene in [
            Scene {
                window_active: false,
                ..on_page(&id)
            },
            Scene {
                trailer_sounding: true,
                ..on_page(&id)
            },
            Scene {
                user_paused: Some(id.clone()),
                ..on_page(&id)
            },
        ] {
            assert_eq!(wanted(&scene), Wanted::Paused(id.clone()), "{scene:?}");
        }
        // Pausing another game's page doesn't pause this one.
        let other = Scene {
            user_paused: Some(game("b")),
            ..on_page(&id)
        };
        assert_eq!(wanted(&other), Wanted::Playing(id));
    }

    #[test]
    fn it_stops_while_a_game_runs_or_its_music_dialog_is_open() {
        let id = game("a");
        let busy = Scene {
            game_busy: true,
            ..on_page(&id)
        };
        assert_eq!(wanted(&busy), Wanted::Nothing);
        let dialog = Scene {
            dialog: Some(id.clone()),
            ..on_page(&id)
        };
        assert_eq!(wanted(&dialog), Wanted::Nothing);
        let other_dialog = Scene {
            dialog: Some(game("b")),
            ..on_page(&id)
        };
        assert_eq!(wanted(&other_dialog), Wanted::Playing(id));
    }
}

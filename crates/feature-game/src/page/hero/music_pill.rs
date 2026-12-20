//! The pill over the page's banner while the game's music plays
//! ([`crate::music::page_music`]): the song, which opens "Music…", and a
//! button to pause it for this visit. It also tells the music when the
//! window stops being active and when the trailer plays with sound.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, Context, Entity, EntityId, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, rems,
};
use irori_core::GameId;
use irori_ui::components::BackdropInk;
use irori_ui::i18n::t;
use irori_ui::trailer::TrailerPlayer;

use crate::music::page_music;

pub(super) struct MusicPill {
    id: GameId,
    ink: BackdropInk,
    hairline: gpui_kit::Hsla,
    /// The trailer watched, by entity, so a new player is watched once.
    trailer: Option<EntityId>,
    _trailer_watch: Option<Subscription>,
    _watches: Vec<Subscription>,
}

impl MusicPill {
    pub(super) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        page_music::set_window_active(window.is_window_active(), cx);
        let mut watches = vec![cx.observe_window_activation(window, |_, window, cx| {
            page_music::set_window_active(window.is_window_active(), cx);
        })];
        if let Some(music) = page_music::model(cx) {
            watches.push(cx.observe(&music, |_, _, cx| cx.notify()));
        }
        Self {
            id,
            ink: BackdropInk::of(None, cx),
            hairline: irori_ui::surface::hairline_color(cx),
            trailer: None,
            _trailer_watch: None,
            _watches: watches,
        }
    }

    /// Follow the page: its game, its colours, and its trailer player
    /// (made once the store page names trailers).
    pub(super) fn follow(
        &mut self,
        id: &GameId,
        ink: BackdropInk,
        trailer: Option<&Entity<TrailerPlayer>>,
        cx: &mut Context<Self>,
    ) {
        self.id = id.clone();
        self.ink = ink;
        self.hairline = irori_ui::surface::hairline_color(cx);
        let watched = trailer.map(Entity::entity_id);
        if watched == self.trailer {
            return;
        }
        self.trailer = watched;
        self._trailer_watch = trailer.map(|player| {
            cx.observe(player, |_, player, cx| {
                page_music::set_trailer_sounding(player.read(cx).sounding(), cx);
            })
        });
    }
}

impl Render for MusicPill {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((song, paused)) = page_music::now_playing(&self.id, cx) else {
            return div().into_any_element();
        };
        pill(self, &song, paused)
    }
}

fn pill(this: &MusicPill, song: &str, paused: bool) -> AnyElement {
    let (open_id, pause_id) = (this.id.clone(), this.id.clone());
    let (pause_label, pause_icon) = if paused {
        (t("game.music.resume"), IconName::Play)
    } else {
        (t("game.music.pause"), IconName::Pause)
    };
    let title = Button::new("game-music-pill-song")
        .ghost()
        .xsmall()
        .icon(Icon::new(IconName::Music))
        .label(crate::music::song_title(song).to_string())
        .tooltip(t("game.menu.music"))
        .on_click(move |_, window, cx: &mut App| {
            crate::music::open_music_dialog(open_id.clone(), window, cx);
        });
    let pause = Button::new("game-music-pill-pause")
        .ghost()
        .xsmall()
        .icon(Icon::new(pause_icon))
        .accessibility_label(pause_label.clone())
        .tooltip(pause_label)
        .on_click(move |_, _, cx: &mut App| page_music::toggle_pause(&pause_id, cx));
    crate::page::ui::pill_shell(this.ink.panel, this.hairline)
        .id("game-music-pill")
        .debug_selector(|| "game-music-pill".into())
        .max_w(rems(18.))
        .pl_1()
        .pr_0p5()
        .text_color(this.ink.text)
        .child(h_flex().min_w_0().overflow_hidden().child(title))
        .child(pause)
        .into_any_element()
}

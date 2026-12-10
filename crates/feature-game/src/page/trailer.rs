//! The page's trailer player ([`irori_ui::trailer`]), created once the store
//! page names trailers and kept alive across re-renders for the inline trailer
//! stage in [`super::focus_screenshots`].

use gpui_kit::{AppContext as _, Context, Window};
use irori_ui::trailer::TrailerPlayer;

use super::GamePage;

impl GamePage {
    /// Make or update the player from the store page's trailers.
    pub(super) fn sync_trailer(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let videos = self
            .extra
            .ready()
            .map(|e| e.videos.clone())
            .unwrap_or_default();
        self.trailer_index = 0;
        match &self.trailer {
            Some(player) => player.update(cx, |p, cx| p.set_videos(videos, window, cx)),
            None if !videos.is_empty() => {
                let id = self.id.clone();
                self.trailer = Some(cx.new(|cx| TrailerPlayer::new(id, videos, cx)));
            }
            None => {}
        }
    }

    /// Whether the page has a trailer to play.
    pub(crate) fn has_trailer(&self, cx: &gpui_kit::App) -> bool {
        self.trailer
            .as_ref()
            .is_some_and(|p| !p.read(cx).is_empty())
    }

    /// Play or pause the trailer (the palette, the keyboard), expanding the
    /// inline trailer stage when it is collapsed so playback is visible.
    pub(super) fn toggle_trailer(&mut self, cx: &mut Context<Self>) {
        if let Some(player) = &self.trailer {
            let expanding = !self.focus_trailer_expanded;
            if expanding {
                self.focus_trailer_expanded = true;
            }
            player.update(cx, |p, cx| p.toggle(cx));
            if expanding {
                cx.notify();
            }
        }
    }

    /// Pause playback when switching the unified stage to a screenshot.
    pub(super) fn pause_trailer(&mut self, cx: &mut Context<Self>) {
        if let Some(player) = &self.trailer {
            player.update(cx, |p, cx| p.pause(cx));
        }
    }

    /// Switch the trailer player to `index` and focus it in the media stage.
    pub(super) fn select_trailer(
        &mut self,
        index: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some(player) = &self.trailer {
            let delta = index as isize - self.trailer_index as isize;
            if delta != 0 {
                player.update(cx, |p, cx| p.step(delta, window, cx));
                self.trailer_index = index;
            }
        }
        cx.notify();
    }
}

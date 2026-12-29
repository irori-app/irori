//! The page's trailer player ([`irori_ui_dialogs::trailer`]), created once the store
//! page names trailers and kept alive across re-renders for the inline trailer
//! stage in [`super::focus_screenshots`].

use gpui_kit::{AppContext as _, Context, Window};
use irori_ui_dialogs::trailer::TrailerPlayer;

use super::GamePage;

impl GamePage {
    /// Make or update the player from the local preview video (first, if set)
    /// and the store page's trailers, and sync per-game theme music on Desktop.
    pub(super) fn sync_trailer(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.sync_ambient_audio(cx);
        let mut videos = self
            .extra
            .ready()
            .map(|e| e.videos.clone())
            .unwrap_or_default();
        let (local_video, thumb) = {
            let v = irori_ui::ambient_media::resolve_preview_media(&self.id, cx)
                .0
                .map(|p| p.to_string_lossy().into_owned());
            let lib = irori_ui::models(cx).library.read(cx);
            let t = lib
                .snapshot
                .get(&self.id)
                .and_then(|g| g.art_background.clone().or_else(|| g.art_wide.clone()));
            (v, t)
        };
        if let Some(path) = local_video {
            videos.insert(
                0,
                irori_core::Video {
                    name: irori_ui::i18n::t("game.trailer.local_preview").to_string(),
                    url: path,
                    thumbnail: thumb,
                },
            );
        }
        if self.trailer_index >= videos.len() {
            self.trailer_index = 0;
        }
        match &self.trailer {
            Some(player) => player.update(cx, |p, cx| p.set_videos(videos, window, cx)),
            None if !videos.is_empty() => {
                let id = self.id.clone();
                self.trailer = Some(cx.new(|cx| TrailerPlayer::new(id, videos, cx)));
            }
            None => {}
        }
    }

    /// Re-sync per-game local preview video and theme music after library overrides change.
    pub(super) fn sync_local_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_trailer(Some(window), cx);
    }

    pub(super) fn sync_ambient_audio(&self, cx: &mut Context<Self>) {
        let Some(ctrl) = irori_ui::ambient_media::try_controller(cx) else {
            return;
        };
        let audio = {
            let lib = irori_ui::models(cx).library.read(cx);
            let (_, path) = lib.preview_media(&self.id);
            path.map(|p| {
                let label = lib
                    .snapshot
                    .get(&self.id)
                    .map(|g| gpui_kit::SharedString::from(g.title.clone()))
                    .unwrap_or_else(|| gpui_kit::SharedString::from(self.id.app_name.clone()));
                (self.id.clone(), std::path::PathBuf::from(p), label)
            })
        };
        ctrl.update(cx, |c, cx| {
            c.set_game_page_audio(irori_ui::ambient_media::Surface::Desktop, audio, cx);
        });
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

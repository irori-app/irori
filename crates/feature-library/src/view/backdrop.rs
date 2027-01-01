//! Resolve a single background per frame. Static wallpaper suppresses both
//! the regular and focus-layout game artwork, including crossfade history.
use super::*;
use irori_ui::components::ArtBackdrop;
use irori_ui::motion::{BackdropCurve, BackdropFrame};
use irori_ui::pack_theme::{
    scene,
    scenes::{Kind, motion::Event},
};
use std::time::Duration;

pub(super) struct Layers {
    pub(super) background: Option<AnyElement>,
    pub(super) focus: Option<ArtBackdrop>,
}

impl LibraryView {
    pub(super) fn backdrop_layers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Layers {
        let paper = irori_ui::pack_theme::media::wallpaper(&self.ui_prefs, cx);
        let static_layer = paper.as_ref().and_then(|p| {
            let t = cx.theme();
            p.layer(
                t.background,
                &[t.foreground, t.muted_foreground],
                self.ui_prefs.library_background_strength.min(100) as f32 / 100.,
                window,
                cx,
            )
        });
        self.frame.muted_ink = None;
        let game = static_layer
            .is_none()
            .then(|| self.backdrop_game(cx))
            .flatten();
        let url = static_layer
            .is_none()
            .then(|| {
                irori_ui::components::library_backdrop_url(&self.ui_prefs, game.as_deref(), cx)
            })
            .flatten();
        let Some(url) = url else {
            self.backdrop_history.clear();
            irori_ui::surface::set_backdrop_path(None, cx);
            return Layers {
                background: static_layer,
                focus: None,
            };
        };
        let frame = self.backdrop_frame(&url, game.as_deref(), Instant::now(), window, cx);
        let focus = self.layout == LibraryLayout::Focus;
        if !focus {
            self.frame.muted_ink = Some(
                irori_ui::components::BackdropInk::of_library(&self.ui_prefs, Some(&url), cx).muted,
            );
        }
        let mut art = irori_ui::components::library_backdrop(&self.ui_prefs, Some(url))
            .crossfade(frame)
            .image_cache(&self.images);
        if let Some(irori_ui::pack_theme::media::Wallpaper::Art { blur, dim }) = &paper {
            if let Some(blur) = blur {
                art = art.blur(irori_ui::pack_theme::media::blur_level(*blur));
            }
            if let Some(dim) = dim {
                art = art.dim(dim.clamp(0., 0.95));
            }
        } else if self.layout == LibraryLayout::List && paper.is_none() {
            let list_dim = (self.ui_prefs.library_background_dim.min(100) as f32 / 100.).max(0.18);
            art = art.dim(list_dim);
        }
        if focus {
            Layers {
                background: None,
                focus: Some(art),
            }
        } else {
            Layers {
                background: Some(art.into_any_element()),
                focus: None,
            }
        }
    }

    /// Use the same selected game for the image and all author conditions.
    fn backdrop_game(&self, cx: &App) -> Option<Arc<GameInfo>> {
        if self.ui_prefs.library_background
            != irori_settings_schema::settings::LibraryBackground::GameArt
        {
            return None;
        }
        if self.layout == LibraryLayout::Focus {
            return self
                .panels
                .shown_game()
                .or(self.focused.as_ref())
                .and_then(|id| self.game(id, cx));
        }
        if self.board_active()
            && let Some(game) = &self.board.orbit_game
        {
            return Some(game.clone());
        }
        let b = backend(cx);
        self.focused
            .as_ref()
            .and_then(|id| b.game(id))
            .or_else(|| b.recent_games(false).into_iter().next())
            .or_else(|| self.frame.games.first().cloned())
    }

    pub(super) fn interrupt_backdrop(&mut self) -> bool {
        self.backdrop_history.clear_previous()
    }

    fn backdrop_frame(
        &mut self,
        url: &str,
        game: Option<&GameInfo>,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> BackdropFrame {
        let revision = irori_ui::pack_theme::active_pack_revision(cx);
        if self.backdrop_revision != revision {
            self.backdrop_revision = revision;
            self.backdrop_history.clear();
        }
        let safety = scene::safety(window, cx);
        let facts = self.card_facts(window);
        self.backdrop_history.transition(
            Some(url),
            now,
            safety.immediate(),
            cx,
            |cx| {
                let Some((s, p)) = scene::desktop("desktop.library", cx)
                    .filter(|(s, p)| p.motion && s.motion.is_some())
                else {
                    return Some(BackdropCurve::native());
                };
                let facts = game.map_or(facts, |g| {
                    Self::game_card_facts(facts, g, &g.id().key(), cx)
                });
                let play = s.playback(p, Some(Kind::Cards), Event::Switch, facts, safety)?;
                Some(BackdropCurve::new(
                    Duration::from_millis(u64::from(play.total_ms())),
                    move |elapsed| play.sample(elapsed.as_millis() as u64).opacity,
                ))
            },
            |this, cx| {
                if this.interrupt_backdrop() {
                    cx.notify();
                }
            },
        )
    }
}

#[cfg(test)]
#[path = "backdrop_tests.rs"]
mod tests;

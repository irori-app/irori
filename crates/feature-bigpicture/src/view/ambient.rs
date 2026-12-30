//! Big Picture ambient media integration: focused shelf collection music,
//! hover/focus video previews across all 6 Home layouts and the Library tab,
//! game-page continuity, compact top-bar music pill, and live Quick Access audio.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, IntoElement, Pixels, RenderImage, SharedString,
    Styled, Window, rems,
};
use irori_core::GameId;
use irori_settings_schema::settings::AmbientMediaPrefs;
use irori_ui::ambient_media::{self, PreviewTarget, Surface};
use irori_ui::components::physical_width;
use irori_ui::models;
pub(super) use irori_ui_bigpicture::preview_media::{
    THEATER_CHROME_OPACITY, THEATER_TILE_OPACITY, backdrop_preview_width,
    centered_stage_preview_overlay, frame_aspect, is_widescreen_frame, preview_card_element,
    should_theater_dim, theater_fade,
};
#[cfg(test)]
pub(super) use irori_ui_bigpicture::preview_media::{
    backdrop_qualifies_size, fit_box, proportional_card_size,
};

use super::file_picker::FilePickerTarget;
use super::{BigPictureView, HomeFocus, Tab};
use crate::layout::HomeLayout;
use crate::model::RowKind;
use crate::theme::Background;

/// Persist changes to `AppSettings::ambient_media` off the UI thread.
pub(crate) fn persist_ambient(cx: &App, f: impl FnOnce(&mut AmbientMediaPrefs) + Send + 'static) {
    let b = irori_ui::backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        b.settings.update_app(move |s| f(&mut s.ambient_media))
    })
    .detach();
}

pub(super) use super::ambient_prefetch::AmbientSyncKey;

impl BigPictureView {
    pub(super) fn init_ambient(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        irori_ui_bigpicture::pack_ambient::ensure_ambient_media_stop_hook_registered();
        let ctrl = ambient_media::controller(cx);
        let active = window.is_window_active();
        let handle = window.window_handle();
        ctrl.update(cx, |c, cx| {
            c.set_preview_window(handle);
            c.set_surface(Surface::BigPicture, cx);
            c.set_window_active(Surface::BigPicture, active, cx);
        });
        self._subscriptions
            .push(cx.observe(&ctrl, |_, _, cx| cx.notify()));
        cx.on_release(|_, cx| {
            super::ambient_prefetch::cancel_neighbor_warm();
            if let Some(c) = ambient_media::try_controller(cx) {
                c.update(cx, |c, cx| {
                    c.disarm_game_preview(cx);
                    c.set_game_page_audio(Surface::BigPicture, None, cx);
                    c.set_surface(Surface::Desktop, cx);
                });
            }
        })
        .detach();
    }

    /// True when the active layout and theme render `frame` in the full-bleed
    /// or right-anchored backdrop rather than a floating card. Preview videos
    /// only play on `Tab::Home` (never on Game Pages or the Library grid).
    pub(super) fn backdrop_handles_frame(&self, frame: &RenderImage) -> bool {
        let win = self.ambient_sync_key.as_ref().map(|k| k.window_phys);
        self.backdrop_allows_video(is_widescreen_frame(frame, win))
    }

    pub(super) fn backdrop_allows_video(&self, widescreen: bool) -> bool {
        if !matches!(self.look.theme().background, Background::Art)
            || self.page.is_some()
            || self.tab != Tab::Home
        {
            return false;
        }
        match self.look.layout() {
            HomeLayout::Wall
            | HomeLayout::Carousel
            | HomeLayout::Tiles
            | HomeLayout::Cinema
            | HomeLayout::Shelves
            | HomeLayout::Showcase
            | HomeLayout::Dock
            | HomeLayout::Crossbar => widescreen,
            HomeLayout::Spotlight | HomeLayout::Compact => false,
        }
    }

    pub(super) fn sync_ambient(&mut self, window: &Window, cx: &mut Context<Self>) {
        let metrics = self.metrics(window);
        let vis = irori_ui::style::visible_size(window);
        let scale = window.scale_factor();
        let window_phys = (
            (f32::from(vis.width) * scale).round().max(1.0) as u32,
            (f32::from(vis.height) * scale).round().max(1.0) as u32,
        );
        let width_rem = if self.page.is_some() {
            metrics.width
        } else {
            match (self.tab, self.look.layout()) {
                (Tab::Home, HomeLayout::Spotlight) => metrics.width * 0.38,
                (Tab::Home, HomeLayout::Compact) => {
                    (metrics.width - metrics.compact_layout().list_w - 3.0 * metrics.gutter)
                        .max(16.0)
                }
                _ => metrics.width,
            }
        };
        let width = physical_width(rems(width_rem), window).min(1920);
        let prefs = models(cx).settings.read(cx).app.ambient_media.clone();
        let key =
            self.build_ambient_sync_key(window.is_window_active(), width, window_phys, &prefs, cx);
        if self.ambient_sync_key.as_ref() == Some(&key) {
            return;
        }
        let (active, intro_active, blocking_overlay, steady) = (
            key.window_active,
            key.intro,
            key.blocking_overlay,
            key.preview_steady,
        );
        self.ambient_sync_key = Some(key);
        if !steady {
            super::ambient_prefetch::cancel_neighbor_warm();
        }

        let ctrl = ambient_media::controller(cx);
        let handle = window.window_handle();
        ctrl.update(cx, |c, cx| {
            c.set_preview_window(handle);
            c.set_surface(Surface::BigPicture, cx);
            c.set_intro_active(intro_active, cx);
            c.set_window_active(Surface::BigPicture, active, cx);
        });
        if !active {
            return;
        }

        // Update collection music only when not on a game page (continuity).
        if self.page.is_none() {
            let collection = self.focused_collection_music(cx);
            ctrl.update(cx, |c, cx| {
                c.set_collection(Surface::BigPicture, collection, cx);
            });
        }

        if let Some(page) = self.page.as_ref() {
            let id = page.id.clone();
            let audio = {
                let lib = models(cx).library.read(cx);
                let (_, path) = lib.preview_media(&id);
                path.map(|p| {
                    let label = lib
                        .snapshot
                        .get(&id)
                        .map(|g| SharedString::from(g.title.clone()))
                        .unwrap_or_else(|| SharedString::from(id.app_name.clone()));
                    (id.clone(), PathBuf::from(p), label)
                })
            };
            ctrl.update(cx, |c, cx| {
                c.set_game_page_audio(Surface::BigPicture, audio, cx);
                c.disarm_game_preview(cx);
            });
            return;
        }

        ctrl.update(cx, |c, cx| {
            c.set_game_page_audio(Surface::BigPicture, None, cx);
        });
        if self.tab != Tab::Home || blocking_overlay {
            ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
            return;
        }
        let Some(game) = self.tab_game().cloned() else {
            ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
            return;
        };
        let id = game.id();
        let (local_video, local_audio) = ambient_media::resolve_preview_media(&id, cx);
        let allow_visual = self.look.layout() != HomeLayout::Carousel
            || matches!(self.look.theme().background, Background::Art);
        let video_path = allow_visual.then_some(local_video).flatten();

        // Direct HTTPS store trailer fallback when no local video exists.
        let remote_url = if allow_visual && video_path.is_none() && prefs.store_trailer_fallback {
            self.prefetch_neighbor_trailers(width, cx);
            if steady {
                self.warm_steady_neighbors(
                    width,
                    prefs.preview_sound && !ctrl.read(cx).is_muted(),
                    cx,
                );
            }
            self.extra_trailer_url(&id, width, cx)
        } else {
            None
        };

        let target = PreviewTarget {
            id,
            label: SharedString::from(game.title.clone()),
            video_path,
            audio_path: local_audio,
            remote_url,
            width,
        };
        ctrl.update(cx, |c, cx| c.arm_game_preview(target, cx));
    }

    fn focused_collection_music(
        &self,
        cx: &App,
    ) -> Option<(irori_services::CategoryRef, PathBuf, SharedString)> {
        if self.tab != Tab::Home {
            return None;
        }
        let (row_ix, _) = self.home_focused()?;
        let RowKind::Category(cat, name) = &self.rows.get(row_ix)?.kind else {
            return None;
        };
        let user = &models(cx).library.read(cx).user;
        let look = user.category_look(cat);
        let path = look
            .music
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        Some((cat.clone(), PathBuf::from(path), name.clone()))
    }

    pub(crate) fn focused_category_ref(
        &self,
    ) -> Option<(irori_services::CategoryRef, SharedString)> {
        let (row_ix, _) = self.home_focused()?;
        match &self.rows.get(row_ix)?.kind {
            RowKind::Category(cat, name) => Some((cat.clone(), name.clone())),
            _ => None,
        }
    }

    pub(super) fn preview_frame_for(&self, id: &GameId, cx: &App) -> Option<Arc<RenderImage>> {
        #[cfg(test)]
        if let Some(frame) = tests::test_preview_frame(id) {
            return Some(frame);
        }
        ambient_media::try_controller(cx)?
            .read(cx)
            .frame_for(id, cx)
    }

    pub(super) fn preview_reveal_gen(&self, id: &GameId, cx: &App) -> Option<u64> {
        ambient_media::try_controller(cx)?
            .read(cx)
            .preview_reveal_gen(id, cx)
    }

    /// Native-aspect rounded preview box for `Spotlight` and `Compact` layouts.
    pub(super) fn render_preview_box(
        &self,
        id: &GameId,
        max_w: f32,
        max_h: f32,
        radius: Pixels,
        border: Hsla,
        cx: &App,
    ) -> Option<AnyElement> {
        let frame = self.preview_frame_for(id, cx)?;
        Some(preview_card_element(frame, max_w, max_h, radius, border))
    }

    /// Floating preview card when the current frame is not handled by the backdrop.
    pub(super) fn hybrid_preview_card(
        &self,
        id: &GameId,
        max_w: f32,
        max_h: f32,
        radius: Pixels,
        border: Hsla,
        cx: &App,
    ) -> Option<AnyElement> {
        let frame = self.preview_frame_for(id, cx)?;
        if self.backdrop_handles_frame(&frame) {
            return None;
        }
        Some(preview_card_element(frame, max_w, max_h, radius, border))
    }

    /// Centered stage preview overlay for `Shelves`, `Wall`, and `Tiles` when
    /// playing `< 720p` or non-widescreen clips over the dimmed shelves/grid.
    pub(super) fn centered_stage_preview_card(
        &self,
        c: super::Colors,
        m: crate::layout::Metrics,
        cx: &App,
    ) -> Option<AnyElement> {
        let game = self.tab_game()?;
        let max_w = ((m.width - 2.0 * m.gutter) * 0.72).max(12.0);
        let max_h = (m.area() * 0.72).max(8.0);
        let card = self.hybrid_preview_card(
            &game.id(),
            max_w,
            max_h,
            c.radius_lg,
            c.foreground.opacity(0.22),
            cx,
        )?;
        let veil = matches!(self.look.layout(), HomeLayout::Wall | HomeLayout::Tiles)
            .then(|| c.background.opacity(0.42));
        Some(centered_stage_preview_overlay(card, veil))
    }

    /// True when unfocused covers and secondary chrome should gently dim while
    /// an HD backdrop video or a centered stage preview card is playing.
    pub(super) fn theater_dim_active(&self, cx: &App) -> bool {
        let has_blocking_ui = self.page.is_some()
            || self.overlay.is_some()
            || self
                .tuning
                .as_ref()
                .is_some_and(|t| t.picker_ix(cx).is_some())
            || self.look.editor.is_some()
            || self.home_search.searching
            || self.home_search.osk.is_some()
            || self.idle.showing
            || self.welcome.is_some();
        let frame = self
            .tab_game()
            .and_then(|g| self.preview_frame_for(&g.id(), cx));
        let backdrop_video = frame
            .as_ref()
            .is_some_and(|f| self.backdrop_handles_frame(f));
        let stage_overlay = !has_blocking_ui
            && self.tab == Tab::Home
            && self.home_focus == HomeFocus::Games
            && matches!(
                self.look.layout(),
                HomeLayout::Shelves | HomeLayout::Wall | HomeLayout::Tiles
            )
            && frame
                .as_ref()
                .is_some_and(|f| !self.backdrop_handles_frame(f));
        stage_overlay
            || should_theater_dim(
                self.tab,
                self.look.layout(),
                self.home_focus,
                has_blocking_ui,
                backdrop_video,
            )
    }

    pub(super) fn theater_chrome<E: Styled + IntoElement + 'static>(
        &self,
        el: E,
        id: impl Into<ElementId>,
        cx: &App,
    ) -> AnyElement {
        theater_fade(
            el,
            self.theater_dim_active(cx),
            THEATER_CHROME_OPACITY,
            id,
            cx,
        )
    }

    pub(crate) fn open_game_media_picker(
        &mut self,
        id: GameId,
        is_video: bool,
        cx: &mut Context<Self>,
    ) {
        let prefs = &models(cx).settings.read(cx).app.ambient_media;
        let (raw, key, target) = if is_video {
            (
                prefs.last_video_dir.as_deref(),
                "bigpicture.media.preview_video",
                FilePickerTarget::PreviewVideo(id),
            )
        } else {
            (
                prefs.last_music_dir.as_deref(),
                "bigpicture.media.theme_music",
                FilePickerTarget::ThemeMusic(id),
            )
        };
        let start = raw
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_default();
        self.open_file_picker(irori_ui::i18n::t(key), start, target, cx);
    }

    fn set_sound_pack(&mut self, val: Option<String>, cx: &App) {
        if let Some(ed) = &mut self.look.editor {
            ed.sound_pack = val.clone();
        }
        self.look.custom_sound_pack = val.clone();
        irori_ui_bigpicture::nav_sound_pack::invalidate_sound_pack_cache();
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.settings
                .update_app(|a| a.big_picture.custom_sound_pack = val);
        })
        .detach();
    }

    pub(super) fn clear_media_picker_target(
        &mut self,
        target: &FilePickerTarget,
        cx: &mut Context<Self>,
    ) {
        match target {
            FilePickerTarget::PreviewVideo(id) => {
                set_game_media_override(id.clone(), true, None, cx)
            }
            FilePickerTarget::ThemeMusic(id) => {
                set_game_media_override(id.clone(), false, None, cx);
                self.reload_page_theme_tracks(id, None, cx);
            }
            FilePickerTarget::CollectionMusic(cat) => set_category_music(cat.clone(), None, cx),
            FilePickerTarget::LibraryMusic => persist_ambient(cx, |p| p.global_music = None),
            FilePickerTarget::SoundPack => self.set_sound_pack(None, cx),
            _ => {}
        }
    }

    pub(super) fn finish_media_picker_target(
        &mut self,
        chosen: PathBuf,
        target: FilePickerTarget,
        cx: &mut Context<Self>,
    ) {
        self.overlay = None;
        let dir = if chosen.is_dir() {
            Some(chosen.to_string_lossy().into_owned())
        } else {
            chosen.parent().map(|p| p.to_string_lossy().into_owned())
        };
        let val = chosen.to_string_lossy().into_owned();
        match target {
            FilePickerTarget::PreviewVideo(id) => {
                if let Some(s) = dir {
                    persist_ambient(cx, move |p| p.last_video_dir = Some(s));
                }
                set_game_media_override(id, true, Some(val), cx);
            }
            FilePickerTarget::ThemeMusic(id) => {
                if let Some(s) = dir {
                    persist_ambient(cx, move |p| p.last_music_dir = Some(s));
                }
                set_game_media_override(id.clone(), false, Some(val.clone()), cx);
                self.reload_page_theme_tracks(&id, Some(val), cx);
            }
            FilePickerTarget::CollectionMusic(cat) => {
                if let Some(s) = dir {
                    persist_ambient(cx, move |p| p.last_music_dir = Some(s));
                }
                set_category_music(cat, Some(val), cx);
            }
            FilePickerTarget::LibraryMusic => persist_ambient(cx, move |p| {
                p.global_music = Some(val);
                if let Some(s) = dir {
                    p.last_music_dir = Some(s);
                }
            }),
            FilePickerTarget::SoundPack => self.set_sound_pack(Some(val), cx),
            _ => {}
        }
    }
}

pub(super) fn has_existing_media_target(target: &FilePickerTarget, cx: &App) -> bool {
    let non_empty = |s: Option<&str>| s.is_some_and(|s| !s.trim().is_empty());
    let app = &models(cx).settings.read(cx).app;
    match target {
        FilePickerTarget::PreviewVideo(id) => {
            models(cx).library.read(cx).preview_media(id).0.is_some()
        }
        FilePickerTarget::ThemeMusic(id) => {
            models(cx).library.read(cx).preview_media(id).1.is_some()
        }
        FilePickerTarget::CollectionMusic(cat) => non_empty(
            models(cx)
                .library
                .read(cx)
                .user
                .category_look(cat)
                .music
                .as_deref(),
        ),
        FilePickerTarget::LibraryMusic => app.ambient_media.global_music_path().is_some(),
        FilePickerTarget::SoundPack => non_empty(app.big_picture.custom_sound_pack.as_deref()),
        _ => false,
    }
}

fn set_game_media_override(id: GameId, is_video: bool, val: Option<String>, cx: &App) {
    let mut o = models(cx)
        .library
        .read(cx)
        .user
        .overrides
        .get(&id.key())
        .cloned()
        .unwrap_or_default();
    if is_video {
        o.preview_video = val;
    } else {
        o.set_preview_audio(val);
    }
    let b = irori_ui::backend(cx);
    irori_ui::state::run_infallible(cx, async move { b.set_game_overrides(&id, o).await }).detach();
}

fn set_category_music(cat: irori_services::CategoryRef, val: Option<String>, cx: &App) {
    let mut look = models(cx).library.read(cx).user.category_look(&cat);
    look.music = val;
    let (b, writer) = (irori_ui::backend(cx), irori_ui::backend(cx));
    irori_ui::state::run_infallible(cx, async move {
        if let Err(err) = b
            .spawn_blocking(move || writer.userdata.set_category_look(&cat, look))
            .await
        {
            tracing::warn!(%err, "failed to save collection music");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests;

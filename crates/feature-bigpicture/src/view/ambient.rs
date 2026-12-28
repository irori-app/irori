//! Big Picture ambient media integration: focused shelf collection music,
//! hover/focus video previews across all 6 Home layouts and the Library tab,
//! game-page continuity, compact top-bar music pill, and live Quick Access audio.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Context, ElementId, Hsla, IntoElement,
    ObjectFit, ParentElement as _, Pixels, RenderImage, SharedString, Styled, StyledImage as _,
    Window, div, img, rems,
};
use irori_core::GameId;
use irori_core::settings::AmbientMediaPrefs;
use irori_ui::ambient_media::{self, PreviewTarget, Surface};
use irori_ui::components::physical_width;
use irori_ui::models;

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

/// Widescreen threshold: 16:10 (1.6) and wider qualify for full-bleed or
/// right-anchored backdrop playback; 4:3, 3:2, 10:9, and vertical clips render
/// inside a native-aspect floating card in `Cinema` and `Shelves`.
const WIDESCREEN_ASPECT: f32 = 1.55;

/// Unfocused cover opacity while a backdrop preview video plays in Cinema or Shelves.
pub(super) const THEATER_TILE_OPACITY: f32 = 0.30;

/// Shelf heading and bottom hints opacity while a backdrop preview video plays.
pub(super) const THEATER_CHROME_OPACITY: f32 = 0.50;

pub(super) fn should_theater_dim(
    tab: Tab,
    layout: HomeLayout,
    home_focus: HomeFocus,
    has_blocking_ui: bool,
    backdrop_video_active: bool,
) -> bool {
    backdrop_video_active
        && !has_blocking_ui
        && tab == Tab::Home
        && home_focus == HomeFocus::Games
        && matches!(
            layout,
            HomeLayout::Cinema
                | HomeLayout::Shelves
                | HomeLayout::Showcase
                | HomeLayout::Dock
                | HomeLayout::Crossbar
        )
}

pub(super) fn theater_fade<E: Styled + IntoElement + 'static>(
    el: E,
    dim: bool,
    target: f32,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    if !dim {
        return el.into_any_element();
    }
    if irori_ui::style::reduce_motion(cx) {
        return el.opacity(target).into_any_element();
    }
    el.with_animation(
        id.into(),
        Animation::new(irori_ui::motion::STANDARD * 2).with_easing(gpui_kit::ease_in_out),
        move |el, t| el.opacity(1.0 - (1.0 - target) * t),
    )
    .into_any_element()
}

/// Aspect ratio (`width / height`) of a decoded preview frame, defaulting to 16:9.
pub(super) fn frame_aspect(frame: &RenderImage) -> f32 {
    let sz = frame.size(0);
    let w = u32::from(sz.width) as f32;
    let h = u32::from(sz.height) as f32;
    if w > 0.0 && h > 0.0 {
        w / h
    } else {
        16.0 / 9.0
    }
}

/// Widescreen backdrop check: 16:10+ clips at >= 360p qualify for backdrop
/// playback; narrow (4:3, 3:2, 10:9, vertical) retro clips stay in a crisp
/// native-aspect floating card instead of stretching across 1080p/4K screens.
pub(super) fn is_widescreen_frame(frame: &RenderImage) -> bool {
    let sz = frame.size(0);
    let h = u32::from(sz.height);
    frame_aspect(frame) >= WIDESCREEN_ASPECT && h >= 360
}

/// Fit a `video_aspect` rectangle inside `(max_w, max_h)` without distortion.
pub(super) fn fit_box(max_w: f32, max_h: f32, video_aspect: f32) -> (f32, f32) {
    if max_w <= 0.0 || max_h <= 0.0 || video_aspect <= 0.0 {
        return (0.0, 0.0);
    }
    let w = max_w.min(max_h * video_aspect);
    (w, w / video_aspect)
}

/// Width in logical pixels for a right-anchored full-height backdrop video when
/// the screen is wider than the video (e.g. 21:9 playing 16:9). Returns `None`
/// when full-bleed cover fits the viewport directly.
pub(super) fn backdrop_preview_width(
    screen_w: f32,
    screen_h: f32,
    video_aspect: f32,
) -> Option<f32> {
    if screen_w <= 0.0 || screen_h <= 0.0 || video_aspect <= 0.0 {
        return None;
    }
    let screen_aspect = screen_w / screen_h;
    if screen_aspect > video_aspect * 1.01 {
        Some((screen_h * video_aspect).min(screen_w))
    } else {
        None
    }
}

pub(super) use super::ambient_prefetch::AmbientSyncKey;

impl BigPictureView {
    pub(super) fn init_ambient(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        irori_ui_bigpicture::pack_ambient::ensure_ambient_media_stop_hook_registered();
        let ctrl = ambient_media::controller(cx);
        let active = window.is_window_active() && !self.hidden;
        let handle = window.window_handle();
        ctrl.update(cx, |c, cx| {
            c.set_preview_window(handle);
            c.set_surface(Surface::BigPicture, cx);
            c.set_window_active(Surface::BigPicture, active, cx);
        });
        self._subscriptions
            .push(cx.observe(&ctrl, |this, _, cx| this.notify_visible(cx)));
        cx.on_release(|_, cx| {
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
    /// or right-anchored backdrop rather than a floating card.
    pub(super) fn backdrop_handles_frame(&self, frame: &RenderImage) -> bool {
        if !matches!(self.look.theme().background, Background::Art) {
            return false;
        }
        if let Some(page) = self.page.as_ref() {
            return page.view == super::PageView::Hero && is_widescreen_frame(frame);
        }
        match self.tab {
            Tab::Library => true,
            Tab::Home => match self.look.layout() {
                HomeLayout::Wall | HomeLayout::Carousel | HomeLayout::Tiles => true,
                HomeLayout::Cinema
                | HomeLayout::Shelves
                | HomeLayout::Showcase
                | HomeLayout::Dock
                | HomeLayout::Crossbar => is_widescreen_frame(frame),
                HomeLayout::Spotlight | HomeLayout::Compact => false,
            },
        }
    }

    pub(super) fn sync_ambient(&mut self, window: &Window, cx: &mut Context<Self>) {
        let metrics = self.metrics(window);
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
        let key = self.build_ambient_sync_key(window.is_window_active(), width, &prefs, cx);
        if self.ambient_sync_key.as_ref() == Some(&key) {
            return;
        }
        let (active, intro_active, blocking_overlay, steady) = (
            key.window_active,
            key.intro,
            key.blocking_overlay,
            key.preview_steady,
        );
        let allow_remote = active
            && !key.reduce_motion
            && !blocking_overlay
            && !intro_active
            && prefs.game_previews
            && prefs.store_trailer_fallback
            && !irori_ui::backend(cx).working_offline();
        if !allow_remote
            || self
                .ambient_sync_key
                .as_ref()
                .is_some_and(|old| old.revision != key.revision)
        {
            self.trailers.cancel();
        }
        self.ambient_sync_key = Some(key);

        let ctrl = ambient_media::controller(cx);
        let handle = window.window_handle();
        ctrl.update(cx, |c, cx| {
            c.set_preview_window(handle);
            c.set_surface(Surface::BigPicture, cx);
            c.set_intro_active(intro_active, cx);
            c.set_window_active(Surface::BigPicture, active, cx);
        });
        if !active || intro_active {
            ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
            return;
        }

        // Update collection music only when not on a game page (continuity).
        if self.page.is_none() {
            let collection = self.focused_collection_music(cx);
            ctrl.update(cx, |c, cx| {
                c.set_collection(Surface::BigPicture, collection, cx);
            });
        }

        let game = if let Some(page) = self.page.as_ref() {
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
            });
            let allow_page_video = page.view == super::PageView::Hero
                && !self.show_log
                && page.screenshot_lightbox.is_none()
                && !blocking_overlay;
            if !allow_page_video {
                self.trailers.cancel();
                ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
                return;
            }
            let Some(game) = self.page_game(cx) else {
                self.trailers.cancel();
                ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
                return;
            };
            game
        } else {
            ctrl.update(cx, |c, cx| {
                c.set_game_page_audio(Surface::BigPicture, None, cx);
            });
            if blocking_overlay {
                self.trailers.cancel();
                ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
                return;
            }
            let Some(game) = self.tab_game().cloned() else {
                self.trailers.cancel();
                ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
                return;
            };
            game
        };
        let id = game.id();
        let (local_video, local_audio) = ambient_media::resolve_preview_media(&id, cx);
        let allow_visual = if self.page.is_some() {
            matches!(self.look.theme().background, Background::Art)
        } else {
            !self.always_backdrop_layout()
                || matches!(self.look.theme().background, Background::Art)
        };
        let video_path = allow_visual.then_some(local_video).flatten();

        // Direct HTTPS store trailer fallback when no local video exists.
        let remote_url = if allow_remote && allow_visual && video_path.is_none() {
            let neighbors = if self.page.is_none() {
                self.visible_shelf_game_ids()
            } else {
                Default::default()
            };
            self.trailers.sync(
                &id,
                neighbors,
                width,
                steady.then(|| prefs.preview_sound && !ctrl.read(cx).is_muted()),
                |view| &mut view.trailers,
                cx,
            )
        } else {
            self.trailers.cancel();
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

    fn always_backdrop_layout(&self) -> bool {
        match self.tab {
            Tab::Library => true,
            Tab::Home => matches!(
                self.look.layout(),
                HomeLayout::Wall | HomeLayout::Carousel | HomeLayout::Tiles
            ),
        }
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
        ambient_media::try_controller(cx)?
            .read(cx)
            .frame_for(id, cx)
    }

    pub(super) fn preview_reveal_gen(&self, id: &GameId, cx: &App) -> Option<u64> {
        ambient_media::try_controller(cx)?
            .read(cx)
            .preview_reveal_gen(id, cx)
    }

    /// Native-aspect rounded preview card fitted inside `(max_w, max_h)` rems.
    pub(super) fn preview_card_element(
        frame: Arc<RenderImage>,
        max_w: f32,
        max_h: f32,
        radius: Pixels,
        border: Hsla,
    ) -> AnyElement {
        let (w, h) = fit_box(max_w, max_h, frame_aspect(&frame));
        div()
            .flex_shrink_0()
            .w(rems(w))
            .h(rems(h))
            .rounded(radius)
            .overflow_hidden()
            .border_1()
            .border_color(border)
            .shadow_lg()
            .child(
                img(frame)
                    .size_full()
                    .rounded(radius)
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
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
        Some(Self::preview_card_element(
            frame, max_w, max_h, radius, border,
        ))
    }

    /// Floating preview card for `Cinema` and `Shelves` when the current frame
    /// is not handled by the backdrop (e.g. 4:3, 3:2, 10:9, or 3:4 retro clips).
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
        Some(Self::preview_card_element(
            frame, max_w, max_h, radius, border,
        ))
    }

    /// Wrap the `Shelves` hero title block beside an optional hybrid preview card.
    pub(super) fn shelves_hero_row(
        &self,
        game: Option<&irori_core::GameInfo>,
        info: Option<gpui_kit::Div>,
        c: super::Colors,
        m: crate::layout::Metrics,
        cx: &App,
    ) -> gpui_kit::Div {
        let card = game.and_then(|g| {
            self.hybrid_preview_card(
                &g.id(),
                (m.width * 0.36).max(10.0),
                (m.hero - 1.5).max(5.0),
                c.radius_lg,
                c.foreground.opacity(0.16),
                cx,
            )
        });
        use gpui_kit::component::{h_flex, v_flex};
        use gpui_kit::prelude::FluentBuilder as _;
        h_flex()
            .w_full()
            .h(rems(m.hero))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .pb_4()
            .gap(rems(m.gutter))
            .items_end()
            .justify_between()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .when_some(info, |d, el| d.child(el)),
            )
            .when_some(card, |d, el| d.child(el))
    }

    /// True when unfocused covers and secondary chrome in `Cinema` / `Shelves`
    /// should gently dim while a widescreen backdrop preview video is playing.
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
        let backdrop_video = self
            .tab_game()
            .and_then(|g| self.preview_frame_for(&g.id(), cx))
            .is_some_and(|f| self.backdrop_handles_frame(&f));
        should_theater_dim(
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

    pub(super) fn has_hybrid_card(&self, game: Option<&irori_core::GameInfo>, cx: &App) -> bool {
        game.and_then(|g| self.preview_frame_for(&g.id(), cx))
            .is_some_and(|f| !self.backdrop_handles_frame(&f))
    }

    pub(crate) fn open_game_media_picker(
        &mut self,
        id: GameId,
        is_video: bool,
        cx: &mut Context<Self>,
    ) {
        let prefs = &models(cx).settings.read(cx).app.ambient_media;
        let raw = if is_video {
            prefs.last_video_dir.as_deref()
        } else {
            prefs.last_music_dir.as_deref()
        };
        let start = raw
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_default();
        let (key, target) = if is_video {
            (
                "bigpicture.media.preview_video",
                FilePickerTarget::PreviewVideo(id),
            )
        } else {
            (
                "bigpicture.media.theme_music",
                FilePickerTarget::ThemeMusic(id),
            )
        };
        self.open_file_picker(irori_ui::i18n::t(key), start, target, cx);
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
            FilePickerTarget::SoundPack => {
                if let Some(ed) = &mut self.look.editor {
                    ed.sound_pack = None;
                }
                self.look.custom_sound_pack = None;
                irori_ui_bigpicture::nav_sound_pack::invalidate_sound_pack_cache();
                let b = irori_ui::backend(cx);
                irori_ui::state::run_infallible(cx, async move {
                    b.settings
                        .update_app(|a| a.big_picture.custom_sound_pack = None);
                })
                .detach();
            }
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
            Some(chosen.clone())
        } else {
            chosen.parent().map(Path::to_path_buf)
        };
        let val = chosen.to_string_lossy().into_owned();
        match target {
            FilePickerTarget::PreviewVideo(id) => {
                if let Some(d) = dir {
                    let s = d.to_string_lossy().into_owned();
                    persist_ambient(cx, move |p| p.last_video_dir = Some(s));
                }
                set_game_media_override(id, true, Some(val), cx);
            }
            FilePickerTarget::ThemeMusic(id) => {
                if let Some(d) = dir {
                    let s = d.to_string_lossy().into_owned();
                    persist_ambient(cx, move |p| p.last_music_dir = Some(s));
                }
                set_game_media_override(id.clone(), false, Some(val.clone()), cx);
                self.reload_page_theme_tracks(&id, Some(val), cx);
            }
            FilePickerTarget::CollectionMusic(cat) => {
                if let Some(d) = dir {
                    let s = d.to_string_lossy().into_owned();
                    persist_ambient(cx, move |p| p.last_music_dir = Some(s));
                }
                set_category_music(cat, Some(val), cx);
            }
            FilePickerTarget::LibraryMusic => {
                persist_ambient(cx, move |p| {
                    p.global_music = Some(val);
                    if let Some(d) = dir {
                        p.last_music_dir = Some(d.to_string_lossy().into_owned());
                    }
                });
            }
            FilePickerTarget::SoundPack => {
                if let Some(ed) = &mut self.look.editor {
                    ed.sound_pack = Some(val.clone());
                }
                self.look.custom_sound_pack = Some(val.clone());
                irori_ui_bigpicture::nav_sound_pack::invalidate_sound_pack_cache();
                let b = irori_ui::backend(cx);
                irori_ui::state::run_infallible(cx, async move {
                    b.settings
                        .update_app(|a| a.big_picture.custom_sound_pack = Some(val));
                })
                .detach();
            }
            _ => {}
        }
    }
}

pub(super) fn has_existing_media_target(target: &FilePickerTarget, cx: &App) -> bool {
    match target {
        FilePickerTarget::PreviewVideo(id) => {
            models(cx).library.read(cx).preview_media(id).0.is_some()
        }
        FilePickerTarget::ThemeMusic(id) => {
            models(cx).library.read(cx).preview_media(id).1.is_some()
        }
        FilePickerTarget::CollectionMusic(cat) => models(cx)
            .library
            .read(cx)
            .user
            .category_look(cat)
            .music
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
        FilePickerTarget::LibraryMusic => models(cx)
            .settings
            .read(cx)
            .app
            .ambient_media
            .global_music_path()
            .is_some(),
        FilePickerTarget::SoundPack => models(cx)
            .settings
            .read(cx)
            .app
            .big_picture
            .custom_sound_pack
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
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

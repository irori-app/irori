//! Big Picture ambient media integration: focused shelf collection music,
//! hover/focus video previews across all 6 Home layouts and the Library tab,
//! game-page continuity, compact top-bar music pill, and live Quick Access audio.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Context, IntoElement, ObjectFit, ParentElement as _, Pixels, RenderImage,
    SharedString, Styled as _, StyledImage as _, Window, div, img, rems,
};
use irori_core::GameId;
use irori_core::settings::AmbientMediaPrefs;
use irori_ui::ambient_media::{self, PreviewTarget, Surface};
use irori_ui::components::physical_width;
use irori_ui::models;

use super::file_picker::FilePickerTarget;
use super::{BigPictureView, Overlay, Tab};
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

/// Whether `url` is a direct HTTPS video (never a YouTube page link).
fn is_direct_https_video(url: &str) -> bool {
    url.starts_with("https://") && !url.contains("youtube.com") && !url.contains("youtu.be")
}

impl BigPictureView {
    pub(super) fn init_ambient(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ctrl = ambient_media::controller(cx);
        let active = window.is_window_active();
        ctrl.update(cx, |c, cx| {
            c.set_surface(Surface::BigPicture, cx);
            c.set_window_active(Surface::BigPicture, active, cx);
        });
        self._subscriptions
            .push(cx.observe(&ctrl, |_, _, cx| cx.notify()));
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

    /// True when the active layout displays preview video in the full-bleed backdrop.
    pub(super) fn uses_backdrop_preview(&self) -> bool {
        if self.page.is_some() || matches!(self.look.theme().background, Background::Solid) {
            return false;
        }
        match self.tab {
            Tab::Library => true,
            Tab::Home => matches!(
                self.look.layout(),
                HomeLayout::Shelves | HomeLayout::Wall | HomeLayout::Carousel
            ),
        }
    }

    pub(super) fn sync_ambient(&mut self, window: &Window, cx: &mut Context<Self>) {
        let ctrl = ambient_media::controller(cx);
        let idle = self.idle.showing || self.welcome.is_some();
        let active = window.is_window_active() && !idle;
        let intro_active = self.intro.is_some();
        ctrl.update(cx, |c, cx| {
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
                c.disarm_game_preview(cx);
                c.set_game_page_audio(Surface::BigPicture, audio, cx);
            });
            return;
        }

        ctrl.update(cx, |c, cx| {
            c.set_game_page_audio(Surface::BigPicture, None, cx);
        });

        let blocking_overlay = self.overlay.is_some()
            && !matches!(self.overlay, Some(Overlay::Menu { .. }))
            || self.picker.is_some()
            || self.look.editor.is_some();
        if blocking_overlay {
            ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
            return;
        }

        let Some(game) = self.tab_game().cloned() else {
            ctrl.update(cx, |c, cx| c.disarm_game_preview(cx));
            return;
        };
        let id = game.id();
        let (local_video, local_audio) = ambient_media::resolve_preview_media(&id, cx);
        let prefs = models(cx).settings.read(cx).app.ambient_media.clone();
        let allow_visual = !(self.uses_backdrop_preview_layout()
            && matches!(self.look.theme().background, Background::Solid));
        let video_path = allow_visual.then_some(local_video).flatten();
        let metrics = self.metrics(window);
        let width_rem = match (self.tab, self.look.layout()) {
            (Tab::Home, HomeLayout::Spotlight) => metrics.width * 0.38,
            (Tab::Home, HomeLayout::Compact) => {
                (metrics.width - metrics.compact_layout().list_w - 3.0 * metrics.gutter).max(16.0)
            }
            _ => metrics.width,
        };
        let width = physical_width(rems(width_rem), window).min(1280);

        // Opt-in direct HTTPS store trailer fallback when no local video exists.
        let remote_url = if allow_visual && video_path.is_none() && prefs.store_trailer_fallback {
            self.extra_trailer_url(&id, cx)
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

    fn uses_backdrop_preview_layout(&self) -> bool {
        match self.tab {
            Tab::Library => true,
            Tab::Home => matches!(
                self.look.layout(),
                HomeLayout::Shelves | HomeLayout::Wall | HomeLayout::Carousel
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

    fn extra_trailer_url(&self, id: &GameId, cx: &mut Context<Self>) -> Option<String> {
        use parking_lot::Mutex;
        use std::collections::HashMap;
        use std::sync::OnceLock;
        static CACHE: OnceLock<Mutex<HashMap<GameId, Option<String>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        {
            let guard = cache.lock();
            if let Some(entry) = guard.get(id) {
                return entry.clone();
            }
        }
        {
            let mut guard = cache.lock();
            if guard.len() >= 128 {
                guard.clear();
            }
            guard.insert(id.clone(), None);
        }
        let b = irori_ui::backend(cx);
        let id_for_cache = id.clone();
        let id = id.clone();
        let task = irori_ui::run(cx, async move { b.extra_info(&id).await.map(|e| e.videos) });
        cx.spawn(async move |this, cx| {
            if let Ok(videos) = task.await
                && let Some(url) = videos
                    .into_iter()
                    .map(|v| v.url)
                    .find(|u| is_direct_https_video(u))
            {
                CACHE
                    .get_or_init(|| Mutex::new(HashMap::new()))
                    .lock()
                    .insert(id_for_cache, Some(url));
                this.update(cx, |_, cx| cx.notify()).ok();
            }
        })
        .detach();
        None
    }

    pub(super) fn preview_frame_for(&self, id: &GameId, cx: &App) -> Option<Arc<RenderImage>> {
        ambient_media::try_controller(cx)?
            .read(cx)
            .frame_for(id, cx)
    }

    /// Rounded `16:9` preview box for `Spotlight` and `Compact` layouts.
    pub(super) fn render_preview_box(
        &self,
        id: &GameId,
        w_rem: f32,
        h_rem: f32,
        radius: Pixels,
        cx: &App,
    ) -> Option<AnyElement> {
        let frame = self.preview_frame_for(id, cx)?;
        Some(
            div()
                .flex_shrink_0()
                .w(rems(w_rem))
                .h(rems(h_rem))
                .rounded(radius)
                .overflow_hidden()
                .shadow_lg()
                .child(img(frame).size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
        )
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
                set_game_media_override(id.clone(), false, None, cx)
            }
            FilePickerTarget::CollectionMusic(cat) => set_category_music(cat.clone(), None, cx),
            FilePickerTarget::LibraryMusic => persist_ambient(cx, |p| p.global_music = None),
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
                set_game_media_override(id, false, Some(val), cx);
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
        o.preview_audio = val;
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

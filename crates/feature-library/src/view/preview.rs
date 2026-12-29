//! Desktop ambient music coordination for [`LibraryView`].
//!
//! Desktop never auto-plays hover video previews; it only coordinates
//! collection music, optional library-wide background music, and per-game
//! theme music while browsing in `Focus` layout (or when `GamePage` opens).
//! Observes `navigator(cx)` so music suspends immediately on routes outside
//! `Route::Library` and `Route::Game` even while `LibraryView` remains cached.

use std::path::PathBuf;

use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, Window};
use irori_core::settings::LibraryLayout;
use irori_services::CategoryRef;
use irori_ui::ambient_media::{self, Surface};
use irori_ui::models;
use irori_ui::nav::{Route, navigator};

use super::{LibraryView, slider_value};
use crate::dialogs::media_picker::persist_ambient;
use crate::filter::{CategoryFilter, ViewFilter};

pub(super) struct DesktopAmbient {
    pub(super) music_slider: Entity<SliderState>,
    _subs: Vec<Subscription>,
}

fn route_allows_desktop(route: &Route) -> bool {
    matches!(route, Route::Library | Route::Game(_))
}

/// Extract the single active collection when `filter` narrows to exactly one
/// manual or smart category.
pub(super) fn single_category(filter: &ViewFilter) -> Option<CategoryRef> {
    let manual_count = filter.categories.len();
    let smart_count = filter.smart_categories.len();
    if manual_count + smart_count != 1 {
        return None;
    }
    if let Some(CategoryFilter::Named(name)) = filter.categories.iter().next() {
        return Some(CategoryRef::Manual(name.clone()));
    }
    filter
        .smart_categories
        .iter()
        .next()
        .map(|id| CategoryRef::Smart(id.clone()))
}

impl LibraryView {
    pub(super) fn init_ambient(window: &mut Window, cx: &mut Context<Self>) -> DesktopAmbient {
        let initial_vol = models(cx).settings.read(cx).app.ambient_media.music_volume as f32;
        let music_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(100.0)
                .step(1.0)
                .default_value(initial_vol)
        });
        let ctrl = ambient_media::controller(cx);
        let nav = navigator(cx);
        let allowed = route_allows_desktop(nav.read(cx).current());
        let active = window.is_window_active();
        ctrl.update(cx, |c, cx| {
            c.set_surface(Surface::Desktop, cx);
            c.set_window_active(Surface::Desktop, active, cx);
            c.set_desktop_route_allowed(allowed, cx);
        });
        let subs = vec![
            cx.observe(&ctrl, |_, _, cx| cx.notify()),
            cx.observe(&nav, |this, nav, cx| {
                let cur = nav.read(cx).current().clone();
                if !matches!(cur, Route::Library) {
                    this.night_clock = None;
                }
                let ok = route_allows_desktop(&cur);
                if matches!(cur, Route::Library) {
                    ambient_media::controller(cx).update(cx, |c, cx| {
                        c.set_surface(Surface::Desktop, cx);
                        c.set_desktop_route_allowed(true, cx);
                        c.set_game_page_audio(Surface::Desktop, None, cx);
                    });
                } else {
                    ambient_media::controller(cx).update(cx, |c, cx| {
                        c.set_desktop_route_allowed(ok, cx);
                    });
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                if !active {
                    this.night_clock = None;
                } else if irori_ui::theme::is_irori_night(cx) {
                    cx.notify();
                }
                if let Some(c) = ambient_media::try_controller(cx) {
                    c.update(cx, |c, cx| {
                        c.set_window_active(Surface::Desktop, active, cx)
                    });
                }
            }),
            cx.subscribe(&music_slider, |_, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(v) => {
                    let pct = slider_value(v).round().clamp(0.0, 100.0) as u32;
                    if let Some(c) = ambient_media::try_controller(cx) {
                        c.read(cx).set_live_music_volume(pct as f32 / 100.0);
                    }
                    persist_ambient(cx, move |p| p.music_volume = pct);
                }
                SliderEvent::Release(v) => {
                    let pct = slider_value(v).round().clamp(0.0, 100.0) as u32;
                    persist_ambient(cx, move |p| p.music_volume = pct);
                }
            }),
        ];
        DesktopAmbient {
            music_slider,
            _subs: subs,
        }
    }

    pub(super) fn sync_music_slider(&self, vol: u32, window: &mut Window, cx: &mut App) {
        let cur = match self.ambient.music_slider.read(cx).value() {
            SliderValue::Single(v) => v.round() as u32,
            SliderValue::Range(_, v) => v.round() as u32,
        };
        if cur != vol {
            self.ambient
                .music_slider
                .update(cx, |s, cx| s.set_value(vol as f32, window, cx));
        }
    }

    pub(super) fn sync_ambient(&self, filter: &ViewFilter, cx: &mut App) {
        let Some(ctrl) = ambient_media::try_controller(cx) else {
            return;
        };
        if !matches!(navigator(cx).read(cx).current(), Route::Library) {
            return;
        }
        let lib = models(cx).library.read(cx);
        let collection = single_category(filter).and_then(|cat| {
            let look = lib.user.category_look(&cat);
            let path = look
                .music
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let label = match &cat {
                CategoryRef::Manual(n) => SharedString::from(n.clone()),
                CategoryRef::Smart(id) => lib
                    .user
                    .smart_categories
                    .get(id)
                    .map(|s| SharedString::from(s.name.clone()))
                    .unwrap_or_else(|| SharedString::from(id.clone())),
            };
            Some((cat, PathBuf::from(path), label))
        });
        let focus_theme = if self.layout == LibraryLayout::Focus {
            self.focused.as_ref().and_then(|id| {
                let (_, audio) = lib.preview_media(id);
                let path = audio?;
                let title = lib
                    .snapshot
                    .games
                    .iter()
                    .find(|g| g.id() == *id)
                    .map(|g| SharedString::from(g.title.clone()))
                    .unwrap_or_else(|| SharedString::from(id.app_name.clone()));
                Some((id.clone(), PathBuf::from(path), title))
            })
        } else {
            None
        };
        ctrl.update(cx, |c, cx| {
            c.set_collection(Surface::Desktop, collection, cx);
            c.set_game_page_audio(Surface::Desktop, focus_theme, cx);
        });
    }
}

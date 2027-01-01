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
use irori_services::CategoryRef;
use irori_settings_schema::settings::LibraryLayout;
use irori_ui::ambient_media::{self, Surface};
use irori_ui::models;
use irori_ui::nav::{Route, navigator};

use super::LibraryView;
use crate::dialogs::media_picker::persist_ambient;
use crate::filter::{CategoryFilter, ViewFilter};

pub(crate) struct DesktopAmbient {
    pub(crate) music_slider: Entity<SliderState>,
    pub(super) music_volume_draft: Option<u32>,
    pub(super) music_slider_dragging: bool,
    last_synced_music_volume: u32,
    _subs: Vec<Subscription>,
}

/// Convert a `0..=100` slider reading into an integer volume percentage
/// (distinct from `slider_value`, which clamps to cover tile rem bounds).
pub(crate) fn music_volume_pct(v: &SliderValue) -> u32 {
    v.end().round().clamp(0.0, 100.0) as u32
}

fn route_allows_desktop(route: &Route) -> bool {
    matches!(route, Route::Library | Route::Game(_))
}

/// Extract the single active collection and its display label when `filter`
/// narrows to exactly one manual or smart category.
pub(super) fn single_category_named(
    filter: &ViewFilter,
    user: &irori_services::UserData,
) -> Option<(CategoryRef, String)> {
    if filter.categories.len() + filter.smart_categories.len() != 1 {
        return None;
    }
    let cat = match filter.categories.iter().next() {
        Some(CategoryFilter::Named(name)) => CategoryRef::Manual(name.clone()),
        _ => CategoryRef::Smart(filter.smart_categories.iter().next()?.clone()),
    };
    let name = match &cat {
        CategoryRef::Manual(n) => n.clone(),
        CategoryRef::Smart(id) => user
            .smart_categories
            .get(id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| id.clone()),
    };
    Some((cat, name))
}

impl LibraryView {
    pub(super) fn init_ambient(window: &mut Window, cx: &mut Context<Self>) -> DesktopAmbient {
        let initial_vol = models(cx).settings.read(cx).app.ambient_media.music_volume;
        let music_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(100.0)
                .step(1.0)
                .default_value(initial_vol as f32)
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
            cx.observe(&nav, |_, nav, cx| {
                let cur = nav.read(cx).current().clone();
                let ok = route_allows_desktop(&cur);
                ambient_media::controller(cx).update(cx, |c, cx| {
                    if matches!(cur, Route::Library) {
                        c.set_surface(Surface::Desktop, cx);
                        c.set_desktop_route_allowed(true, cx);
                        c.set_game_page_audio(Surface::Desktop, None, cx);
                    } else {
                        c.set_desktop_route_allowed(ok, cx);
                    }
                });
            }),
            cx.observe_window_activation(window, |_, window, cx| {
                let active = window.is_window_active();
                if let Some(c) = ambient_media::try_controller(cx) {
                    c.update(cx, |c, cx| {
                        c.set_window_active(Surface::Desktop, active, cx)
                    });
                }
            }),
            cx.subscribe(&music_slider, |this, _, event: &SliderEvent, cx| {
                let (v, commit) = match event {
                    SliderEvent::Change(v) => (v, false),
                    SliderEvent::Release(v) => (v, true),
                };
                let pct = music_volume_pct(v);
                this.ambient.music_slider_dragging = !commit;
                this.ambient.music_volume_draft =
                    (!commit || pct != this.ambient.last_synced_music_volume).then_some(pct);
                if let Some(c) = ambient_media::try_controller(cx) {
                    c.read(cx).set_live_music_volume(pct as f32 / 100.0);
                }
                if commit {
                    persist_ambient(cx, move |p| p.music_volume = pct);
                }
                cx.notify();
            }),
        ];
        DesktopAmbient {
            music_slider,
            music_volume_draft: None,
            music_slider_dragging: false,
            last_synced_music_volume: initial_vol,
            _subs: subs,
        }
    }

    pub(super) fn sync_music_slider(&mut self, vol: u32, window: &mut Window, cx: &mut App) -> u32 {
        let vol = vol.min(100);
        if vol != self.ambient.last_synced_music_volume {
            self.ambient.last_synced_music_volume = vol;
            if !self.ambient.music_slider_dragging {
                self.ambient.music_volume_draft = None;
            }
        }
        if let Some(draft) = self.ambient.music_volume_draft {
            return draft;
        }
        if music_volume_pct(&self.ambient.music_slider.read(cx).value()) != vol {
            self.ambient
                .music_slider
                .update(cx, |s, cx| s.set_value(vol as f32, window, cx));
        }
        vol
    }

    pub(super) fn sync_ambient(&self, filter: &ViewFilter, cx: &mut App) {
        let Some(ctrl) = ambient_media::try_controller(cx) else {
            return;
        };
        if !matches!(navigator(cx).read(cx).current(), Route::Library) {
            return;
        }
        let lib = models(cx).library.read(cx);
        let collection = single_category_named(filter, &lib.user).and_then(|(cat, name)| {
            let look = lib.user.category_look(&cat);
            let path = look
                .music
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            Some((cat, PathBuf::from(path), SharedString::from(name)))
        });
        let focus_theme = if self.layout == LibraryLayout::Focus {
            self.focused.as_ref().and_then(|id| {
                let path = lib.preview_media(id).1?;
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

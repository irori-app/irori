//! Volatile UI-global cache clearing and restoration for tray-hide sweeps.

use std::sync::Arc;

use gpui_kit::{App, Global};
use irori_services::CategoryIndex;

use crate::state::backend;

use super::{Models, sync_now_playing_local_art};

type VolatileCacheClearer = fn(&mut App);

#[derive(Default)]
struct VolatileCacheClearers(Vec<VolatileCacheClearer>);

impl Global for VolatileCacheClearers {}

/// Register an additional volatile-cache clearer invoked by
/// [`clear_volatile_caches`].
pub fn register_volatile_cache_clearer(clearer: fn(&mut App), cx: &mut App) {
    if !cx.has_global::<VolatileCacheClearers>() {
        cx.set_global(VolatileCacheClearers::default());
    }
    let clearers = &mut cx.global_mut::<VolatileCacheClearers>().0;
    if !clearers.contains(&clearer) {
        clearers.push(clearer);
    }
}

/// Clear volatile UI-global caches that survive after the main window closes
/// to the system tray (art lookup maps, glass backdrop cache, tinted SVG asset
/// caches, registered higher-layer caches, and derived library category index).
pub fn clear_volatile_caches(cx: &mut App) {
    crate::i18n::clear_thread_cache();
    crate::art::clear_art_store_cache(cx);
    crate::surface::clear_backdrop_cache(cx);
    crate::theming::pack_theme::scene::clear_dashboard_cache();
    crate::components::clear_wordmark_cache(cx);
    crate::components::clear_system_logo_cache(cx);
    let clearers = cx
        .try_global::<VolatileCacheClearers>()
        .map(|c| c.0.clone())
        .unwrap_or_default();
    for clear in clearers {
        clear(cx);
    }
    if let Some(m) = cx.try_global::<Models>().cloned() {
        m.library.update(cx, |l, _| {
            l.categories = Arc::new(CategoryIndex::default());
            l.categories_stale = true;
        });
        m.now_playing.update(cx, |np, _| {
            np.local_art_key = None;
            np.local_art = None;
        });
    }
}

/// Rebuild any volatile model caches cleared for the tray before views render.
pub fn restore_volatile_caches(cx: &mut App) {
    let Some(m) = cx.try_global::<Models>().cloned() else {
        return;
    };
    let b = backend(cx);
    if m.library.read(cx).categories_stale {
        let inputs = b.category_inputs();
        m.library.update(cx, |l, cx| {
            l.categories = crate::categories::index_for(None, &l.snapshot, &l.user, &inputs);
            l.categories_stale = false;
            cx.notify();
        });
    }
    sync_now_playing_local_art(&b, &m.now_playing, cx);
}

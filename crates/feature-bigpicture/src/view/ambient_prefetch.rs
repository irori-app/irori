//! Remote store trailer URL lookup cache, bounded visible-shelf playlist
//! prefetch, and idle-only neighbor lead-chunk warm for Big Screen previews.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use gpui_kit::{App, Context};
use irori_core::GameId;
use irori_services::media::hls;
use irori_ui::ambient_media;
use irori_ui::state::AbortOnDrop;
use parking_lot::Mutex;

use super::{BigPictureView, PageView, Tab};
use crate::layout::HomeLayout;

/// Snapshot of every input [`BigPictureView::sync_ambient`] depends on, so
/// 30 fps preview frame repaints skip controller updates and neighbor lookups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AmbientSyncKey {
    pub(super) window_active: bool,
    pub(super) idle: bool,
    pub(super) intro: bool,
    pub(super) tab: Tab,
    pub(super) layout: HomeLayout,
    pub(super) bg_art: bool,
    pub(super) blocking_overlay: bool,
    pub(super) show_log: bool,
    pub(super) page: Option<(GameId, PageView, bool)>,
    pub(super) focused: Option<GameId>,
    pub(super) focused_row: Option<usize>,
    pub(super) width: u32,
    pub(super) lib_rev: u64,
    pub(super) prefs: (bool, bool, bool, bool, bool, bool),
    pub(super) remote_url_ready: bool,
    pub(super) preview_steady: bool,
}

const MAX_URL_CACHE: usize = 256;
static PREFETCH_SEM: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
static NEIGHBOR_WARM: Mutex<Option<AbortOnDrop<Option<()>>>> = Mutex::new(None);

pub(super) fn cancel_neighbor_warm() {
    NEIGHBOR_WARM.lock().take();
}

#[derive(Clone)]
enum CacheEntry {
    /// Checked as an unfocused neighbor (cached links only); still eligible
    /// for on-demand Steam title matching once focused.
    NeighborChecked,
    /// Full focused lookup (including on-demand title match) in flight.
    FocusedPending,
    /// Final resolved URL (or `None` after focused lookup).
    Resolved(Option<String>),
}

fn url_cache() -> &'static Mutex<HashMap<GameId, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<GameId, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// True once a non-empty remote trailer URL has been resolved into the cache.
pub(super) fn has_cached_url(id: &GameId) -> bool {
    matches!(
        url_cache().lock().get(id),
        Some(CacheEntry::Resolved(Some(_)))
    )
}

impl BigPictureView {
    /// Build the lightweight snapshot key used by `sync_ambient` to skip
    /// redundant controller updates on 30 fps preview frame ticks.
    pub(super) fn build_ambient_sync_key(
        &self,
        window_active: bool,
        width: u32,
        prefs: &irori_core::settings::AmbientMediaPrefs,
        cx: &App,
    ) -> AmbientSyncKey {
        let idle = self.idle.showing || self.welcome.is_some();
        let active = window_active && !idle;
        let intro = self.intro.is_some();
        let blocking_overlay = self.overlay.is_some()
            && !matches!(self.overlay, Some(super::Overlay::Menu { .. }))
            || self
                .tuning
                .as_ref()
                .is_some_and(|t| t.picker_ix(cx).is_some())
            || self.look.editor.is_some()
            || self.hearth_index.is_some()
            || (self.tab == Tab::Home
                && self.page.is_none()
                && self.hearth_shelves()
                && self.hero.as_ref().map(|g| g.id()) != self.tab_game().map(|g| g.id()));
        let focused = if let Some(page) = self.page.as_ref() {
            Some(page.id.clone())
        } else {
            self.tab_game().map(|g| g.id())
        };
        let offline = irori_ui::backend(cx).working_offline();
        AmbientSyncKey {
            window_active: active,
            idle,
            intro,
            tab: self.tab,
            layout: self.look.layout(),
            bg_art: matches!(self.look.theme().background, crate::theme::Background::Art),
            blocking_overlay,
            show_log: self.show_log,
            page: self
                .page
                .as_ref()
                .map(|p| (p.id.clone(), p.view, p.screenshot_lightbox.is_some())),
            focused_row: (self.page.is_none() && self.tab == Tab::Home)
                .then(|| self.home_focused().map(|(r, _)| r))
                .flatten(),
            width,
            lib_rev: self.rows_key.as_ref().map_or(0, |k| k.lib_rev),
            prefs: (
                prefs.game_previews,
                prefs.store_trailer_fallback,
                prefs.theme_music,
                prefs.collection_music,
                prefs.preview_sound,
                offline,
            ),
            remote_url_ready: focused.as_ref().is_some_and(has_cached_url),
            preview_steady: active
                && !blocking_overlay
                && self.page.is_none()
                && self.tab == Tab::Home
                && focused.as_ref().is_some_and(|id| {
                    ambient_media::try_controller(cx)
                        .is_some_and(|c| c.read(cx).preview_steady_for(id))
                }),
            focused,
        }
    }

    /// Cached direct HTTPS store trailer URL for `id`. On a miss, kicks off an
    /// asynchronous lookup that also resolves HLS variant playlists and
    /// notifies the view when ready.
    pub(super) fn extra_trailer_url(
        &self,
        id: &GameId,
        width: u32,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let b = irori_ui::backend(cx);
        if b.working_offline() {
            return None;
        }
        {
            let mut guard = url_cache().lock();
            match guard.get(id) {
                Some(CacheEntry::Resolved(url)) => return url.clone(),
                Some(CacheEntry::FocusedPending) => return None,
                Some(CacheEntry::NeighborChecked) | None => {}
            }
            if guard.len() >= MAX_URL_CACHE {
                guard.clear();
            }
            guard.insert(id.clone(), CacheEntry::FocusedPending);
        }
        let id_for_cache = id.clone();
        let id = id.clone();
        let task = irori_ui::run(cx, async move {
            let url = b.preview_trailer_url(&id).await;
            if let Some(ref u) = url {
                hls::prefetch_playlists(u, width).await;
            }
            Ok(url)
        });
        cx.spawn(async move |this, cx| {
            let resolved = task.await.ok().flatten();
            let found = resolved.is_some();
            url_cache()
                .lock()
                .insert(id_for_cache, CacheEntry::Resolved(resolved));
            if found {
                this.update(cx, |_, cx| cx.notify()).ok();
            }
        })
        .detach();
        None
    }

    /// Lightweight metadata + HLS playlist prefetch for visible shelf covers
    /// (bounded to 3 concurrent `.m3u8` fetches, never downloads video bytes).
    pub(super) fn prefetch_neighbor_trailers(&self, width: u32, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        if self.page.is_some() || b.working_offline() {
            return;
        }
        for id in self.visible_shelf_game_ids().into_iter().flatten() {
            if ambient_media::resolve_preview_media(&id, cx).0.is_some() {
                continue;
            }
            {
                let mut guard = url_cache().lock();
                if guard.contains_key(&id) {
                    continue;
                }
                if guard.len() >= MAX_URL_CACHE {
                    guard.clear();
                }
                guard.insert(id.clone(), CacheEntry::NeighborChecked);
            }
            let (b, id_for_cache) = (b.clone(), id.clone());
            let task = irori_ui::run(cx, async move {
                let Ok(_permit) = PREFETCH_SEM.acquire().await else {
                    return Ok(None);
                };
                let url = b.preview_trailer_url_cached(&id).await;
                if let Some(ref u) = url {
                    hls::prefetch_playlists(u, width).await;
                }
                Ok(url)
            });
            cx.spawn(async move |_, _| {
                if let Ok(Some(url)) = task.await {
                    url_cache()
                        .lock()
                        .insert(id_for_cache, CacheEntry::Resolved(Some(url)));
                }
            })
            .detach();
        }
    }

    /// Idle-only speculative lead-chunk warm for immediate `+1`/`-1` neighbors
    /// once the focused preview has played steadily for >= 1 s.
    pub(super) fn warm_steady_neighbors(&self, width: u32, want_audio: bool, cx: &App) {
        if self.page.is_some() || irori_ui::backend(cx).working_offline() {
            return;
        }
        let urls = {
            let (ids, g) = (self.visible_shelf_game_ids(), url_cache().lock());
            let resolved = |id: &Option<GameId>| match g.get(id.as_ref()?) {
                Some(CacheEntry::Resolved(Some(u))) => Some(u.clone()),
                _ => None,
            };
            [resolved(&ids[0]), resolved(&ids[1])]
        };
        if urls.iter().all(Option::is_none) {
            return;
        }
        let task = irori_ui::state::run_infallible(cx, async move {
            for url in urls.into_iter().flatten() {
                hls::warm_preview(&url, width, Duration::from_secs(6), want_audio).await;
            }
        })
        .abort_on_drop();
        *NEIGHBOR_WARM.lock() = Some(task);
    }

    fn visible_shelf_game_ids(&self) -> [Option<GameId>; 6] {
        let (games, ix) = match self.tab {
            Tab::Home => {
                let Some((row, col)) = self.home_focused() else {
                    return Default::default();
                };
                (self.home_games(row), col)
            }
            Tab::Library => (self.library.games.as_slice(), self.library.ix),
        };
        let at = |d: isize| {
            ix.checked_add_signed(d)
                .and_then(|i| games.get(i))
                .map(|g| g.id())
        };
        [at(1), at(-1), at(2), at(-2), at(3), at(4)]
    }
}

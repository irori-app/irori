//! Stores -> Recomp tab: lazy PC recompilation storefront with consolidated
//! scope and searchable platform filters, competing-port grouping,
//! host-adaptive compatibility presentation, 1-click install with automatic
//! Proton binding, bookmarks, and local copy detection across ROM folders and
//! installed PC store libraries (Steam, GOG, Epic, Amazon, ZOOM, itch.io).

mod actions;
mod cards;
mod catalog_list;
mod detail;
mod featured;
mod folders;
mod popovers;
mod query;
#[cfg(test)]
mod tests;
mod toolbar;
mod views;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ListAlignment, ListState, ParentElement as _, Pixels, Render, SharedString, Styled as _,
    Subscription, Task, Window, div, px, rems,
};
use irori_core::settings::RecompStorePrefs;
use irori_recomp::{CopyScanQuery, DetectedCopy, InstalledPcGame};
use irori_recomp_api::{Catalog, CatalogEntry};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{icon_halo, surface};
use irori_ui::{backend, models};

use crate::common::{backend_op, notify_error};

pub use actions::install_recomp_store;
pub(crate) use actions::{
    CardStatus, DisplayGroup, RecompSort, ViewMode, card_status, compat_tag, format_stars,
    host_playable, is_native_on_host, is_recomp_installed, recomp_store, trigger_one_click_install,
};
use query::{ShowcaseKind, StoreSnapshot};

const PAGE: usize = 40;
const FEATURED_LIMIT: usize = 6;
const FEATURED_DEFAULT_VISIBLE: usize = 3;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(200);
const MIN_POSTER_CARD_REM: f32 = 11.0;
const MIN_WIDE_CARD_REM: f32 = 16.5;
const MIN_FEAT_CARD_REM: f32 = 21.;

enum LoadState {
    Loading,
    Ready,
    Failed(SharedString),
    Unavailable,
}

type ListLayoutKey = (
    ViewMode,
    usize,
    usize,
    ShowcaseKind,
    bool,
    bool,
    usize,
    bool,
);

#[derive(PartialEq, Eq)]
struct ReadyCacheKey {
    library_rev: u64,
    downloads_gen: u64,
    catalog_gen: u64,
    copies_gen: u64,
    favs_gen: u64,
    selected_origin: Option<String>,
    query: String,
    sort: RecompSort,
    native_only: bool,
    ready_only: bool,
    favorites_only: bool,
    consoles_only: bool,
    coming_soon_only: bool,
    featured_expanded: bool,
    visible: usize,
}

struct CachedReadyView {
    key: ReadyCacheKey,
    snap: StoreSnapshot,
    ready_uninstalled: usize,
    fav_count: usize,
    total: usize,
    remaining: usize,
    active_filters: bool,
    dedupe_featured: bool,
    showcase_kind: ShowcaseKind,
    featured_total: usize,
    visible_featured: Vec<DisplayGroup>,
    shown: Vec<DisplayGroup>,
}

/// Lazy storefront section rendered inside `Stores -> Recomp`.
pub(crate) struct RecompsSection {
    load: LoadState,
    reloading: bool,
    catalog_evicted: bool,
    groups: Vec<DisplayGroup>,
    soon_groups: Vec<DisplayGroup>,
    origin_names: HashMap<String, String>,
    origin_counts: Vec<(String, String, usize)>,
    selected_origin: Option<String>,
    query: String,
    sort: RecompSort,
    native_only: bool,
    ready_only: bool,
    favorites_only: bool,
    consoles_only: bool,
    coming_soon_only: bool,
    featured_expanded: bool,
    layout: ViewMode,
    hovered_card: Option<String>,
    visible: usize,
    detected_copies: Arc<HashMap<String, DetectedCopy>>,
    favorites: Arc<HashSet<String>>,
    downloads_gen: u64,
    catalog_gen: u64,
    copies_gen: u64,
    favs_gen: u64,
    ready_cache: Option<CachedReadyView>,
    discovered_rom_folders: Vec<PathBuf>,
    banner_dismissed: bool,
    last_rom_roots: (Vec<String>, Vec<String>),
    last_pc_fingerprint: Vec<(String, String)>,
    search_input: Entity<InputState>,
    images: Entity<LruImageCache>,
    featured_width: Rc<Cell<Pixels>>,
    grid_width: Rc<Cell<Pixels>>,
    list_state: ListState,
    list_key: ListLayoutKey,
    list_count: usize,
    language: irori_ui::i18n::LanguageStamp,
    _search_debounce: Option<Task<()>>,
    _rom_scan: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

fn pc_library_fingerprint(cx: &App) -> Vec<(String, String)> {
    let mut fp: Vec<(String, String)> =
        InstalledPcGame::collect_from_library(&models(cx).library.read(cx).snapshot.games)
            .into_iter()
            .map(|g| (g.title, g.install_path.to_string_lossy().into_owned()))
            .collect();
    fp.sort();
    fp
}

impl RecompsSection {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let app_settings = backend(cx).settings.app();
        let saved = app_settings.ui.recomps.clone();
        let last_rom_roots = (
            app_settings.rom_folders.clone(),
            app_settings.recomp_sources.clone(),
        );
        let last_pc_fingerprint = pc_library_fingerprint(cx);
        let initial_sort: RecompSort = saved.sort.into();
        let initial_layout: ViewMode = saved.layout.into();
        let favorites: Arc<HashSet<String>> = Arc::new(saved.favorites.into_iter().collect());

        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.recomps.search_placeholder"))
        });

        let m = models(cx).clone();
        let art = art_store(cx);
        let mut subs = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe_in(&m.library, window, |this, _, window, cx| {
                let fp = pc_library_fingerprint(cx);
                if fp != this.last_pc_fingerprint {
                    this.last_pc_fingerprint = fp;
                    this.schedule_copy_scan(window, cx);
                }
                cx.notify();
            }),
            cx.observe(&m.downloads, |this, _, cx| {
                this.downloads_gen = this.downloads_gen.wrapping_add(1);
                cx.notify();
            }),
            cx.subscribe_in(
                &search_input,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let next = input.read(cx).value().to_string();
                        this.schedule_search(next, window, cx);
                    }
                },
            ),
        ];
        subs.push(
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                let app = &settings.read(cx).app;
                let next_favs: HashSet<String> = app.ui.recomps.favorites.iter().cloned().collect();
                if next_favs != *this.favorites {
                    this.favorites = Arc::new(next_favs);
                    this.favs_gen = this.favs_gen.wrapping_add(1);
                }
                let current = (app.rom_folders.clone(), app.recomp_sources.clone());
                if current != this.last_rom_roots {
                    this.last_rom_roots = current;
                    this.schedule_copy_scan(window, cx);
                }
                cx.notify();
            }),
        );

        let initial_load = if recomp_store(cx).is_some() {
            LoadState::Loading
        } else {
            LoadState::Unavailable
        };

        let mut this = Self {
            load: initial_load,
            reloading: false,
            catalog_evicted: false,
            groups: Vec::new(),
            soon_groups: Vec::new(),
            origin_names: HashMap::new(),
            origin_counts: Vec::new(),
            selected_origin: None,
            query: String::new(),
            sort: initial_sort,
            native_only: saved.native_only,
            ready_only: false,
            favorites_only: false,
            consoles_only: saved.consoles_only,
            coming_soon_only: false,
            featured_expanded: false,
            layout: initial_layout,
            hovered_card: None,
            visible: PAGE,
            detected_copies: Arc::new(HashMap::new()),
            favorites,
            downloads_gen: 0,
            catalog_gen: 0,
            copies_gen: 0,
            favs_gen: 0,
            ready_cache: None,
            discovered_rom_folders: Vec::new(),
            banner_dismissed: false,
            last_rom_roots,
            last_pc_fingerprint,
            search_input,
            images: LruImageCache::with_budget(48, STORES_IMAGE_BUDGET_BYTES, cx),
            featured_width: Rc::new(Cell::new(px(0.))),
            grid_width: Rc::new(Cell::new(px(0.))),
            list_state: ListState::new(0, ListAlignment::Top, px(240.)),
            list_key: (
                ViewMode::Grid,
                0,
                0,
                ShowcaseKind::Popular,
                false,
                false,
                0,
                false,
            ),
            list_count: 0,
            language: irori_ui::i18n::LanguageStamp::new(),
            _search_debounce: None,
            _rom_scan: None,
            _subs: subs,
        };
        if let Some(store) = recomp_store(cx)
            && let Some(cached) = store.catalog_snapshot()
        {
            this.apply_catalog(cached, window, cx);
        }
        this.fetch_catalog(false, window, cx);
        this
    }

    pub(crate) fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.groups = Vec::new();
        self.soon_groups = Vec::new();
        self.origin_names = HashMap::new();
        self.origin_counts = Vec::new();
        if let Some(store) = recomp_store(cx) {
            store.clear_catalog_cache();
            self.load = LoadState::Loading;
            self.catalog_evicted = true;
        }
    }

    fn schedule_search(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self._search_debounce = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                if this.query != query {
                    this.query = query;
                    this.visible = PAGE;
                    cx.notify();
                }
            });
        }));
    }

    fn schedule_copy_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = recomp_store(cx) else {
            return;
        };
        let queries: Vec<CopyScanQuery> = self
            .groups
            .iter()
            .flat_map(|g| {
                std::iter::once(&g.primary)
                    .chain(g.alternatives.iter())
                    .filter(|e| {
                        e.requirement_text().is_some()
                            || !matches!(
                                e.file_mode(),
                                irori_recomp_api::FileMode::None
                                    | irori_recomp_api::FileMode::Unknown
                            )
                    })
                    .map(|e| CopyScanQuery {
                        id: e.id.clone(),
                        origin: e.origin.clone(),
                        title: g.title.clone(),
                        game: e.game.clone(),
                    })
            })
            .collect();
        let installed_pc =
            InstalledPcGame::collect_from_library(&models(cx).library.read(cx).snapshot.games);
        let task = irori_ui::run(cx, async move {
            let unlinked = store.discover_unlinked_rom_folders().await;
            let detected = store.scan_detected_copies(queries, installed_pc).await;
            Ok((unlinked, detected))
        });
        self._rom_scan = Some(cx.spawn_in(window, async move |this, cx| {
            if let Ok((unlinked, detected)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.discovered_rom_folders = unlinked;
                    this.detected_copies = Arc::new(detected);
                    this.copies_gen = this.copies_gen.wrapping_add(1);
                    cx.notify();
                });
            }
        }));
    }

    fn fetch_catalog(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = recomp_store(cx) else {
            self.load = LoadState::Unavailable;
            return;
        };
        if force {
            self.reloading = true;
        } else if !matches!(self.load, LoadState::Ready) {
            self.load = LoadState::Loading;
        }
        cx.notify();
        let task = irori_ui::run(cx, async move { store.refresh_catalog(force).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reloading = false;
                match result {
                    Ok(cat) => this.apply_catalog(cat, window, cx),
                    Err(e) => {
                        if !matches!(this.load, LoadState::Ready) {
                            this.load = LoadState::Failed(format!("{e:#}").into());
                        } else {
                            notify_error(t("manage.recomps.reload_failed"), &e, window, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_catalog(&mut self, cat: Arc<Catalog>, window: &mut Window, cx: &mut Context<Self>) {
        let origin_names: HashMap<String, String> = cat
            .origins
            .iter()
            .map(|o| (o.id.to_ascii_lowercase(), o.name.clone()))
            .collect();
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut groups = Vec::new();

        for g in cat.grouped_entries(false) {
            let mut playable = std::iter::once(g.primary)
                .chain(g.alternatives)
                .filter(|entry| host_playable(entry));
            let Some(primary) = playable.next() else {
                continue;
            };
            let alternatives: Vec<Arc<CatalogEntry>> = playable.collect();
            if let Some(orig) = primary.origin.as_deref() {
                *counts.entry(orig.to_ascii_lowercase()).or_insert(0) += 1;
            }
            groups.push(DisplayGroup {
                title: g.group_name,
                why: g.why,
                primary,
                alternatives,
            });
        }

        let mut origin_counts: Vec<(String, String, usize)> = counts
            .into_iter()
            .map(|(id, count)| {
                let label = origin_names
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| id.to_ascii_uppercase());
                (id, label, count)
            })
            .collect();
        origin_counts.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));

        if self
            .selected_origin
            .as_deref()
            .is_some_and(|sel| !origin_counts.iter().any(|(id, _, _)| id == sel))
        {
            self.selected_origin = None;
        }

        let soon_groups: Vec<DisplayGroup> = cat
            .coming_soon_entries()
            .into_iter()
            .map(|g| DisplayGroup {
                title: g.group_name,
                why: g.why,
                primary: g.primary,
                alternatives: g.alternatives,
            })
            .collect();

        self.groups = groups;
        self.soon_groups = soon_groups;
        if self.soon_groups.is_empty() {
            self.coming_soon_only = false;
        }
        self.origin_names = origin_names;
        self.origin_counts = origin_counts;
        self.catalog_gen = self.catalog_gen.wrapping_add(1);
        self.ready_cache = None;
        self.load = LoadState::Ready;
        self.schedule_copy_scan(window, cx);
    }

    fn set_hovered(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            if self.hovered_card.as_deref() != Some(id) {
                self.hovered_card = Some(id.to_owned());
                cx.notify();
            }
        } else if self.hovered_card.as_deref() == Some(id) {
            self.hovered_card = None;
            cx.notify();
        }
    }

    fn persist_prefs(&self, cx: &App) {
        let mut prefs: RecompStorePrefs = backend(cx).settings.app().ui.recomps.clone();
        prefs.layout = self.layout.into();
        prefs.sort = self.sort.into();
        prefs.native_only = self.native_only;
        prefs.consoles_only = self.consoles_only;
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.ui.recomps = prefs);
        });
    }
}

impl Render for RecompsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.catalog_evicted) {
            self.fetch_catalog(false, window, cx);
        }
        if self.language.changed() {
            self.search_input.update(cx, |s, cx| {
                s.set_placeholder(t("manage.recomps.search_placeholder"), window, cx);
            });
        }
        let (muted, info, danger, radius_lg) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.info,
                theme.danger,
                theme.radius_lg,
            )
        };

        let body: AnyElement = match &self.load {
            LoadState::Unavailable => surface(cx)
                .id("recomps-unavailable")
                .p_3p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(icon_halo(IconName::Info, info, rems(1.75), cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .text_color(muted)
                                .child(t("manage.recomps.unavailable")),
                        ),
                )
                .into_any_element(),
            LoadState::Loading => h_flex()
                .py_10()
                .justify_center()
                .items_center()
                .gap_3()
                .child(Spinner::new())
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("manage.recomps.loading")),
                )
                .into_any_element(),
            LoadState::Failed(msg) => {
                let err_fg = legible(
                    danger,
                    &[cx.theme().background, cx.theme().secondary],
                    TEXT_CONTRAST,
                    cx,
                );
                h_flex()
                    .id("recomps-load-failed")
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3p5()
                    .py_3()
                    .rounded(radius_lg)
                    .bg(danger.opacity(0.08))
                    .border_1()
                    .border_color(danger.opacity(0.32))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(icon_halo(IconName::CircleAlert, danger, rems(1.75), cx))
                            .child(div().text_sm().text_color(err_fg).child(msg.clone())),
                    )
                    .child(
                        Button::new("recomps-retry")
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(IconName::RefreshCw)
                            .label(t("manage.recomps.action.retry"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.fetch_catalog(true, window, cx);
                            })),
                    )
                    .into_any_element()
            }
            LoadState::Ready => {
                let library_rev = models(cx).library.read(cx).snapshot.revision;
                let cache_hit = self.ready_cache.as_ref().is_some_and(|c| {
                    c.key.library_rev == library_rev
                        && c.key.downloads_gen == self.downloads_gen
                        && c.key.catalog_gen == self.catalog_gen
                        && c.key.copies_gen == self.copies_gen
                        && c.key.favs_gen == self.favs_gen
                        && c.key.selected_origin == self.selected_origin
                        && c.key.query == self.query
                        && c.key.sort == self.sort
                        && c.key.native_only == self.native_only
                        && c.key.ready_only == self.ready_only
                        && c.key.favorites_only == self.favorites_only
                        && c.key.consoles_only == self.consoles_only
                        && c.key.coming_soon_only == self.coming_soon_only
                        && c.key.featured_expanded == self.featured_expanded
                        && c.key.visible == self.visible
                });
                if !cache_hit {
                    let snap = StoreSnapshot::capture(cx, &self.detected_copies, &self.favorites);
                    let ready_uninstalled = self
                        .groups
                        .iter()
                        .filter(|g| !snap.group_has_installed(g) && snap.group_has_copy(g))
                        .count();
                    let fav_count = self
                        .groups
                        .iter()
                        .chain(self.soon_groups.iter())
                        .filter(|g| snap.group_is_favorite(g))
                        .count();
                    let active_filters = self.has_active_filters();
                    let show_featured = !active_filters && self.sort == RecompSort::Popular;

                    let (showcase_kind, all_featured) = if show_featured {
                        self.showcase_groups(&snap)
                    } else {
                        (ShowcaseKind::Popular, Vec::new())
                    };
                    let featured_total = all_featured.len();
                    let featured_limit = if self.featured_expanded {
                        featured_total
                    } else {
                        FEATURED_DEFAULT_VISIBLE.min(featured_total)
                    };
                    let visible_featured: Vec<DisplayGroup> = all_featured
                        .into_iter()
                        .take(featured_limit)
                        .cloned()
                        .collect();
                    let featured_ids: HashSet<&str> = visible_featured
                        .iter()
                        .map(|g| g.primary.id.as_str())
                        .collect();

                    // Exclude titles already displayed in the Hero showcase above so the
                    // top row of Catalog never duplicates them (unless the whole catalog
                    // fits inside the showcase).
                    let all_filtered = self.filtered_groups(&snap);
                    let dedupe_featured =
                        !featured_ids.is_empty() && all_filtered.len() > featured_ids.len();
                    let filtered: Vec<&DisplayGroup> = if dedupe_featured {
                        all_filtered
                            .into_iter()
                            .filter(|g| !featured_ids.contains(g.primary.id.as_str()))
                            .collect()
                    } else {
                        all_filtered
                    };
                    let total = filtered.len();
                    let remaining = total.saturating_sub(self.visible);
                    let shown: Vec<DisplayGroup> =
                        filtered.into_iter().take(self.visible).cloned().collect();
                    self.ready_cache = Some(CachedReadyView {
                        key: ReadyCacheKey {
                            library_rev,
                            downloads_gen: self.downloads_gen,
                            catalog_gen: self.catalog_gen,
                            copies_gen: self.copies_gen,
                            favs_gen: self.favs_gen,
                            selected_origin: self.selected_origin.clone(),
                            query: self.query.clone(),
                            sort: self.sort,
                            native_only: self.native_only,
                            ready_only: self.ready_only,
                            favorites_only: self.favorites_only,
                            consoles_only: self.consoles_only,
                            coming_soon_only: self.coming_soon_only,
                            featured_expanded: self.featured_expanded,
                            visible: self.visible,
                        },
                        snap,
                        ready_uninstalled,
                        fav_count,
                        total,
                        remaining,
                        active_filters,
                        dedupe_featured,
                        showcase_kind,
                        featured_total,
                        visible_featured,
                        shown,
                    });
                }
                if let Some(cached) = self.ready_cache.as_ref() {
                    let ready_uninstalled = cached.ready_uninstalled;
                    let fav_count = cached.fav_count;
                    let total = cached.total;
                    let remaining = cached.remaining;
                    let active_filters = cached.active_filters;
                    let dedupe_featured = cached.dedupe_featured;
                    let showcase_kind = cached.showcase_kind;
                    let featured_total = cached.featured_total;
                    let visible_featured = cached.visible_featured.clone();
                    let shown = cached.shown.clone();
                    let snap = cached.snap.clone();
                    self.render_ready_body(
                        ready_uninstalled,
                        fav_count,
                        total,
                        remaining,
                        active_filters,
                        dedupe_featured,
                        showcase_kind,
                        featured_total,
                        visible_featured,
                        shown,
                        snap,
                        window,
                        cx,
                    )
                } else {
                    div().into_any_element()
                }
            }
        };

        div()
            .size_full()
            .min_h_0()
            .image_cache(self.images.clone())
            .child(body)
    }
}

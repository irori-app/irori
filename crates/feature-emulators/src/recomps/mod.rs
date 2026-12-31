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
mod filters;
mod folders;
mod import_dialog;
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
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ListAlignment, ListState, ParentElement as _, Pixels, Render, SharedString, Styled as _,
    Subscription, Task, Window, div, px, rems,
};
use irori_settings_schema::settings::RecompStorePrefs;
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::components::{CapsuleBtnVariant, PillTone, status_banner};
use irori_ui::i18n::t;
use irori_ui::store_ports::recomp::{
    Catalog, CatalogSource, CatalogWarning, CopyScanQuery, DetectedCopy, ExternalRecomp,
    InstalledPcGame,
};
use irori_ui::surface::{icon_halo, surface};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::common::{backend_op, cap_btn, muted_sm, notify_error};

pub use actions::install_recomp_store;
pub(crate) use actions::{
    CardStatus, DisplayGroup, RecompSort, ViewMode, card_status, compat_tag, format_stars,
    host_playable, is_native_on_host, is_recomp_installed, recomp_store, trigger_one_click_install,
};
#[cfg(test)]
pub(crate) use detail::open_detail_dialog;
#[cfg(test)]
pub(crate) use folders::open_recomp_folders_dialog;
use query::{ShowcaseKind, StoreSnapshot};

const PAGE: usize = 40;
const FEATURED_LIMIT: usize = 3;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(200);
const MIN_POSTER_CARD_REM: f32 = 11.0;
const MIN_WIDE_CARD_REM: f32 = 16.5;

enum LoadState {
    Loading,
    Ready,
    Failed(SharedString),
    Unavailable,
}

type ListLayoutKey = (ViewMode, usize, usize, ShowcaseKind, bool, usize, bool);

#[derive(PartialEq, Eq)]
struct ReadyCacheKey {
    library_rev: u64,
    downloads_gen: u64,
    catalog_gen: u64,
    copies_gen: u64,
    favs_gen: u64,
    selected_origins: Vec<String>,
    selected_sources: Vec<CatalogSource>,
    query: String,
    sort: RecompSort,
    native_only: bool,
    installable_only: bool,
    ready_only: bool,
    favorites_only: bool,
    coming_soon_only: bool,
    visible: usize,
}

pub(super) struct CachedReadyView {
    key: ReadyCacheKey,
    pub snap: StoreSnapshot,
    pub ready_uninstalled: usize,
    pub fav_count: usize,
    pub total: usize,
    pub remaining: usize,
    pub active_filters: bool,
    pub dedupe_featured: bool,
    pub showcase_kind: ShowcaseKind,
    pub featured_total: usize,
    pub visible_featured: Vec<DisplayGroup>,
    pub shown: Vec<DisplayGroup>,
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
    selected_origins: Vec<String>,
    selected_sources: Vec<CatalogSource>,
    query: String,
    sort: RecompSort,
    native_only: bool,
    installable_only: bool,
    ready_only: bool,
    favorites_only: bool,
    coming_soon_only: bool,
    layout: ViewMode,
    hovered_card: Option<String>,
    visible: usize,
    detected_copies: Arc<HashMap<String, DetectedCopy>>,
    favorites: Arc<HashSet<String>>,
    downloads_gen: u64,
    catalog_gen: u64,
    copies_gen: u64,
    favs_gen: u64,
    ready_cache: Option<Rc<CachedReadyView>>,
    catalog_warnings: Vec<CatalogWarning>,
    external_recomps: Vec<ExternalRecomp>,
    external_banner_dismissed: bool,
    discovered_rom_folders: Vec<PathBuf>,
    banner_dismissed: bool,
    last_rom_roots: (Vec<String>, Vec<String>),
    last_pc_fingerprint: Vec<(String, String)>,
    search_input: Entity<InputState>,
    images: Entity<LruImageCache>,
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
        let favorites: Arc<HashSet<String>> = Arc::new(saved.favorites.into_iter().collect());
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.recomps.search_placeholder"))
        });

        let m = models(cx).clone();
        let art = art_store(cx);
        let subs = vec![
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
                        this.schedule_search(input.read(cx).value().to_string(), window, cx);
                    }
                },
            ),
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
        ];

        let mut this = Self {
            load: if recomp_store(cx).is_some() {
                LoadState::Loading
            } else {
                LoadState::Unavailable
            },
            reloading: false,
            catalog_evicted: false,
            groups: Vec::new(),
            soon_groups: Vec::new(),
            origin_names: HashMap::new(),
            origin_counts: Vec::new(),
            selected_origins: Vec::new(),
            selected_sources: Vec::new(),
            query: String::new(),
            sort: saved.sort,
            native_only: saved.native_only,
            installable_only: true,
            ready_only: false,
            favorites_only: false,
            coming_soon_only: false,
            layout: saved.layout,
            hovered_card: None,
            visible: PAGE,
            detected_copies: Arc::new(HashMap::new()),
            favorites,
            downloads_gen: 0,
            catalog_gen: 0,
            copies_gen: 0,
            favs_gen: 0,
            ready_cache: None,
            catalog_warnings: Vec::new(),
            external_recomps: Vec::new(),
            external_banner_dismissed: false,
            discovered_rom_folders: Vec::new(),
            banner_dismissed: false,
            last_rom_roots,
            last_pc_fingerprint,
            search_input,
            images: LruImageCache::with_budget(48, STORES_IMAGE_BUDGET_BYTES, cx),
            grid_width: Rc::new(Cell::new(px(0.))),
            list_state: ListState::new(0, ListAlignment::Top, px(240.)),
            list_key: (ViewMode::Grid, 0, 0, ShowcaseKind::Popular, false, 0, false),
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
        self.groups.clear();
        self.soon_groups.clear();
        self.origin_names.clear();
        self.origin_counts.clear();
        self.ready_cache = None;
        self.catalog_warnings.clear();
        self.external_recomps.clear();
        self.discovered_rom_folders.clear();
        self.detected_copies = Arc::default();
        self.last_pc_fingerprint.clear();
        self.list_count = 0;
        self.list_state.reset(0);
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
                                irori_ui::store_ports::recomp::FileMode::None
                                    | irori_ui::store_ports::recomp::FileMode::Unknown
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
            let external = store.discover_external_recomps().await;
            Ok((unlinked, detected, external))
        });
        self._rom_scan = Some(cx.spawn_in(window, async move |this, cx| {
            if let Ok((unlinked, detected, external)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.discovered_rom_folders = unlinked;
                    this.detected_copies = Arc::new(detected);
                    this.external_recomps = external;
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
                    Err(e) if !matches!(this.load, LoadState::Ready) => {
                        this.load = LoadState::Failed(format!("{e:#}").into());
                    }
                    Err(e) => notify_error(t("manage.recomps.reload_failed"), &e, window, cx),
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

        for g in cat.grouped_entries() {
            let mut playable = std::iter::once(g.primary)
                .chain(g.alternatives)
                .filter(|entry| host_playable(entry));
            let Some(primary) = playable.next() else {
                continue;
            };
            if let Some(orig) = primary.origin.as_deref() {
                *counts.entry(orig.to_ascii_lowercase()).or_insert(0) += 1;
            }
            groups.push(DisplayGroup {
                title: g.group_name,
                why: g.why,
                primary,
                alternatives: playable.collect(),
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

        for group in &soon_groups {
            if let Some(id) = group.primary.origin.as_deref().map(str::to_ascii_lowercase)
                && !origin_counts.iter().any(|(key, _, _)| key == &id)
            {
                let name = origin_names
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| id.to_ascii_uppercase());
                origin_counts.push((id, name, 0));
            }
        }
        self.selected_origins
            .retain(|id| origin_counts.iter().any(|(key, _, _)| key == id));
        self.groups = groups;
        self.soon_groups = soon_groups;
        self.catalog_warnings = cat.warnings.clone();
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
        let next = hovered.then(|| id.to_owned());
        if (hovered && self.hovered_card.as_deref() != Some(id))
            || (!hovered && self.hovered_card.as_deref() == Some(id))
        {
            self.hovered_card = next;
            cx.notify();
        }
    }

    fn persist_prefs(&self, cx: &App) {
        let mut prefs: RecompStorePrefs = backend(cx).settings.app().ui.recomps.clone();
        prefs.layout = self.layout;
        prefs.sort = self.sort;
        prefs.native_only = self.native_only;
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.ui.recomps = prefs);
        });
    }

    fn ready_view(&mut self, cx: &App) -> Rc<CachedReadyView> {
        let library_rev = models(cx).library.read(cx).snapshot.revision;
        if let Some(cached) = self.ready_cache.as_ref().filter(|c| {
            let k = &c.key;
            k.library_rev == library_rev
                && k.downloads_gen == self.downloads_gen
                && k.catalog_gen == self.catalog_gen
                && k.copies_gen == self.copies_gen
                && k.favs_gen == self.favs_gen
                && k.sort == self.sort
                && k.native_only == self.native_only
                && k.installable_only == self.installable_only
                && k.ready_only == self.ready_only
                && k.favorites_only == self.favorites_only
                && k.coming_soon_only == self.coming_soon_only
                && k.visible == self.visible
                && k.query == self.query
                && k.selected_origins == self.selected_origins
                && k.selected_sources == self.selected_sources
        }) {
            return Rc::clone(cached);
        }
        let key = ReadyCacheKey {
            library_rev,
            downloads_gen: self.downloads_gen,
            catalog_gen: self.catalog_gen,
            copies_gen: self.copies_gen,
            favs_gen: self.favs_gen,
            selected_origins: self.selected_origins.clone(),
            selected_sources: self.selected_sources.clone(),
            query: self.query.clone(),
            sort: self.sort,
            native_only: self.native_only,
            installable_only: self.installable_only,
            ready_only: self.ready_only,
            favorites_only: self.favorites_only,
            coming_soon_only: self.coming_soon_only,
            visible: self.visible,
        };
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
        let (showcase_kind, all_featured) = if !active_filters && self.sort == RecompSort::Popular {
            self.showcase_groups(&snap)
        } else {
            (ShowcaseKind::Popular, Vec::new())
        };
        let featured_total = all_featured.len();
        let visible_featured: Vec<DisplayGroup> = all_featured
            .into_iter()
            .take(FEATURED_LIMIT)
            .cloned()
            .collect();
        let featured_ids: HashSet<&str> = visible_featured
            .iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        let all_filtered = self.filtered_groups(&snap);
        let dedupe_featured = !featured_ids.is_empty() && all_filtered.len() > featured_ids.len();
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
        let shown: Vec<DisplayGroup> = filtered.into_iter().take(self.visible).cloned().collect();
        let built = Rc::new(CachedReadyView {
            key,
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
        self.ready_cache = Some(Rc::clone(&built));
        built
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
        let c = UiColors::of(cx);
        let body: AnyElement = match &self.load {
            LoadState::Unavailable => surface(cx)
                .id("recomps-unavailable")
                .p_3p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(icon_halo(IconName::Info, c.info, rems(1.75), cx))
                        .child(
                            muted_sm(t("manage.recomps.unavailable"), cx)
                                .flex_1()
                                .min_w_0(),
                        ),
                )
                .into_any_element(),
            LoadState::Loading => h_flex()
                .py_10()
                .justify_center()
                .items_center()
                .gap_3()
                .child(Spinner::new())
                .child(muted_sm(t("manage.recomps.loading"), cx))
                .into_any_element(),
            LoadState::Failed(msg) => status_banner(
                "recomps-load-failed".into(),
                IconName::CircleAlert,
                PillTone::Danger,
                msg.clone(),
                Some(
                    cap_btn(
                        "recomps-retry",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::RefreshCw),
                        t("manage.recomps.action.retry"),
                        cx.listener(|this, _, w, cx| this.fetch_catalog(true, w, cx)),
                    )
                    .into_any_element(),
                ),
                cx,
            ),
            LoadState::Ready => {
                let cached = self.ready_view(cx);
                self.render_ready_body(cached, window, cx)
            }
        };

        div()
            .size_full()
            .min_h_0()
            .image_cache(self.images.clone())
            .child(body)
    }
}

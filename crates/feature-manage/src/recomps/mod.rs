//! Stores -> Recomp tab: lazy PC recompilation storefront with consolidated
//! scope and searchable platform filters, competing-port grouping,
//! host-adaptive compatibility presentation, 1-click install with automatic
//! Proton binding, and multi-disk ROM folder auto-discovery.

mod actions;
mod cards;
mod detail;
mod folders;
mod query;
#[cfg(test)]
mod tests;
mod toolbar;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, Styled as _, Subscription, Task, Window, div,
    px,
};
use irori_core::settings::RecompStorePrefs;
use irori_recomp_api::{Catalog, CatalogEntry};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{backend_op, card_grid_capped, card_grid_natural_rows, notify_error};

pub use actions::install_recomp_store;
pub(crate) use actions::{
    CardStatus, DisplayGroup, RecompSort, SelectChoice, ViewMode, card_status, compat_tag,
    format_stars, host_playable, is_native_on_host, is_recomp_installed, recomp_store,
    trigger_one_click_install,
};
use cards::{render_featured_card, render_list_row, render_poster_card, render_wide_card};
use query::{FilterState, StoreSnapshot, filter_and_sort, is_console_entry};
use toolbar::render_catalog_header;

const PAGE: usize = 40;
const FEATURED_LIMIT: usize = 6;
const FEATURED_DEFAULT_VISIBLE: usize = 3;
const QUICK_ORIGIN_LIMIT: usize = 6;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(200);
const MIN_POSTER_CARD_REM: f32 = 12.5;
const MIN_WIDE_CARD_REM: f32 = 16.5;
const MIN_FEAT_CARD_REM: f32 = 22.;
const ALL_ORIGINS_VALUE: &str = "__all__";

enum LoadState {
    Loading,
    Ready,
    Failed(SharedString),
    Unavailable,
}

/// Lazy storefront section rendered inside `Stores -> Recomp`.
pub(crate) struct RecompsSection {
    load: LoadState,
    reloading: bool,
    catalog_evicted: bool,
    groups: Vec<DisplayGroup>,
    origin_names: HashMap<String, String>,
    origin_counts: Vec<(String, String, usize)>,
    selected_origin: Option<String>,
    query: String,
    sort: RecompSort,
    native_only: bool,
    consoles_only: bool,
    featured_expanded: bool,
    layout: ViewMode,
    hovered_card: Option<String>,
    visible: usize,
    ready_roms: HashSet<String>,
    discovered_rom_folders: Vec<PathBuf>,
    banner_dismissed: bool,
    last_rom_roots: (Vec<String>, Vec<String>),
    search_input: Entity<InputState>,
    origin_select: Entity<SelectState<Vec<SelectChoice>>>,
    sort_select: Entity<SelectState<Vec<SelectChoice>>>,
    images: Entity<LruImageCache>,
    featured_width: Rc<Cell<Pixels>>,
    grid_width: Rc<Cell<Pixels>>,
    language: irori_ui::i18n::LanguageStamp,
    _search_debounce: Option<Task<()>>,
    _rom_scan: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl RecompsSection {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let app_settings = backend(cx).settings.app();
        let saved = app_settings.ui.recomps;
        let last_rom_roots = (
            app_settings.rom_folders.clone(),
            app_settings.recomp_sources.clone(),
        );
        let initial_sort: RecompSort = saved.sort.into();
        let initial_layout: ViewMode = saved.layout.into();

        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.recomps.search_placeholder"))
        });
        let origin_select = cx.new(|cx| {
            SelectState::new(
                vec![SelectChoice {
                    value: ALL_ORIGINS_VALUE.into(),
                    title: t("manage.recomps.origins.all_platforms"),
                }],
                Some(IndexPath::default().row(0)),
                window,
                cx,
            )
            .searchable(true)
        });
        let sort_choices: Vec<SelectChoice> = RecompSort::ALL
            .iter()
            .map(|s| SelectChoice {
                value: s.id().into(),
                title: s.label(),
            })
            .collect();
        let sort_select = cx.new(|cx| {
            SelectState::new(
                sort_choices,
                Some(IndexPath::default().row(initial_sort.index())),
                window,
                cx,
            )
        });

        let m = models(cx).clone();
        let art = art_store(cx);
        let mut subs = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe(&m.library, |_, _, cx| cx.notify()),
            cx.observe(&m.downloads, |_, _, cx| cx.notify()),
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
            cx.subscribe_in(
                &origin_select,
                window,
                |this, _, event: &SelectEvent<Vec<SelectChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(val)) = event {
                        this.selected_origin = if val.as_ref() == ALL_ORIGINS_VALUE {
                            None
                        } else {
                            Some(val.to_string())
                        };
                        if this
                            .selected_origin
                            .as_deref()
                            .is_some_and(|o| o.eq_ignore_ascii_case("pc"))
                            && this.consoles_only
                        {
                            this.consoles_only = false;
                            this.persist_prefs(cx);
                        }
                        this.visible = PAGE;
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &sort_select,
                window,
                |this, _, event: &SelectEvent<Vec<SelectChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(val)) = event {
                        this.sort = RecompSort::from_id(val.as_ref());
                        this.visible = PAGE;
                        this.persist_prefs(cx);
                        cx.notify();
                    }
                },
            ),
        ];
        subs.push(
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                let app = &settings.read(cx).app;
                let current = (app.rom_folders.clone(), app.recomp_sources.clone());
                if current != this.last_rom_roots {
                    this.last_rom_roots = current;
                    this.schedule_rom_scan(window, cx);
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
            origin_names: HashMap::new(),
            origin_counts: Vec::new(),
            selected_origin: None,
            query: String::new(),
            sort: initial_sort,
            native_only: saved.native_only,
            consoles_only: saved.consoles_only,
            featured_expanded: false,
            layout: initial_layout,
            hovered_card: None,
            visible: PAGE,
            ready_roms: HashSet::new(),
            discovered_rom_folders: Vec::new(),
            banner_dismissed: false,
            last_rom_roots,
            search_input,
            origin_select,
            sort_select,
            images: LruImageCache::with_budget(48, STORES_IMAGE_BUDGET_BYTES, cx),
            featured_width: Rc::new(Cell::new(px(0.))),
            grid_width: Rc::new(Cell::new(px(0.))),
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

    fn schedule_rom_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = recomp_store(cx) else {
            return;
        };
        let queries: Vec<(String, Option<String>, String)> = self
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
                    .map(|e| (e.id.clone(), e.origin.clone(), g.title.clone()))
            })
            .collect();
        let task = irori_ui::run(cx, async move {
            let unlinked = store.discover_unlinked_rom_folders().await;
            let ready = store.scan_ready_apps(queries).await;
            Ok((unlinked, ready))
        });
        self._rom_scan = Some(cx.spawn_in(window, async move |this, cx| {
            if let Ok((unlinked, ready)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.discovered_rom_folders = unlinked;
                    this.ready_roms = ready;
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

        let mut choices = Vec::with_capacity(origin_counts.len() + 1);
        choices.push(SelectChoice {
            value: ALL_ORIGINS_VALUE.into(),
            title: t_args(
                "manage.recomps.origins.all_platforms_count",
                &[("count", &origin_counts.len().to_string())],
            ),
        });
        for (id, label, count) in &origin_counts {
            choices.push(SelectChoice {
                value: id.clone().into(),
                title: SharedString::from(format!("{label} ({count})")),
            });
        }
        let selected_ix = self
            .selected_origin
            .as_deref()
            .and_then(|sel| choices.iter().position(|c| c.value.as_ref() == sel))
            .unwrap_or(0);
        if selected_ix == 0 {
            self.selected_origin = None;
        }
        self.origin_select.update(cx, |select, cx| {
            select.set_items(choices, window, cx);
            select.set_selected_index(Some(IndexPath::default().row(selected_ix)), window, cx);
        });

        self.groups = groups;
        self.origin_names = origin_names;
        self.origin_counts = origin_counts;
        self.load = LoadState::Ready;
        self.schedule_rom_scan(window, cx);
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
        let mut prefs: RecompStorePrefs = backend(cx).settings.app().ui.recomps;
        prefs.layout = self.layout.into();
        prefs.sort = self.sort.into();
        prefs.native_only = self.native_only;
        prefs.consoles_only = self.consoles_only;
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.ui.recomps = prefs);
        });
    }

    fn has_active_filters(&self) -> bool {
        !self.query.trim().is_empty()
            || self.selected_origin.is_some()
            || self.native_only
            || self.consoles_only
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self._search_debounce = None;
        self.query.clear();
        self.selected_origin = None;
        self.native_only = false;
        self.consoles_only = false;
        self.visible = PAGE;
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        self.persist_prefs(cx);
        cx.notify();
    }

    fn select_scope_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.consoles_only = false;
        self.selected_origin = None;
        self.visible = PAGE;
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        self.persist_prefs(cx);
        cx.notify();
    }

    fn select_scope_consoles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.consoles_only = true;
        self.selected_origin = None;
        self.visible = PAGE;
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        self.persist_prefs(cx);
        cx.notify();
    }

    fn select_origin(
        &mut self,
        origin: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_pc = origin
            .as_deref()
            .is_some_and(|o| o.eq_ignore_ascii_case("pc"));
        if is_pc && self.consoles_only {
            self.consoles_only = false;
            self.persist_prefs(cx);
        }
        self.selected_origin = origin.clone();
        self.visible = PAGE;
        let target = origin.as_deref().unwrap_or(ALL_ORIGINS_VALUE);
        let row = self
            .origin_counts
            .iter()
            .position(|(id, _, _)| id == target)
            .map(|i| i + 1)
            .unwrap_or(0);
        self.origin_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(row)), window, cx);
        });
        cx.notify();
    }

    fn origin_label(&self, entry: &CatalogEntry) -> Option<String> {
        let id = entry.origin.as_deref()?.to_ascii_lowercase();
        Some(
            self.origin_names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| id.to_ascii_uppercase()),
        )
    }

    fn filtered_groups(&self) -> Vec<&DisplayGroup> {
        let filter = FilterState {
            selected_origin: self.selected_origin.as_deref(),
            query: &self.query,
            sort: self.sort,
            native_only: self.native_only,
            consoles_only: self.consoles_only,
        };
        filter_and_sort(&self.groups, &self.origin_names, &filter)
    }

    /// Top featured console picks that are not already installed.
    fn featured_groups(&self, snap: &StoreSnapshot) -> Vec<&DisplayGroup> {
        let mut ranked: Vec<&DisplayGroup> = self
            .groups
            .iter()
            .filter(|g| !snap.group_has_installed(g))
            .collect();
        ranked.sort_by(|a, b| {
            is_console_entry(&b.primary)
                .cmp(&is_console_entry(&a.primary))
                .then_with(|| b.primary.is_easy_setup().cmp(&a.primary.is_easy_setup()))
                .then_with(|| {
                    b.primary
                        .stars
                        .unwrap_or(0)
                        .cmp(&a.primary.stars.unwrap_or(0))
                })
                .then_with(|| a.title.cmp(&b.title))
        });
        ranked.into_iter().take(FEATURED_LIMIT).collect()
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
        let muted = cx.theme().muted_foreground;

        let body: AnyElement = match &self.load {
            LoadState::Unavailable => {
                Alert::info("recomps-unavailable", t("manage.recomps.unavailable"))
                    .into_any_element()
            }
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
            LoadState::Failed(msg) => v_flex()
                .gap_3()
                .child(Alert::error("recomps-load-failed", msg.clone()))
                .child(
                    h_flex().child(
                        Button::new("recomps-retry")
                            .outline()
                            .icon(IconName::RefreshCw)
                            .label(t("manage.recomps.action.retry"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.fetch_catalog(true, window, cx);
                            })),
                    ),
                )
                .into_any_element(),
            LoadState::Ready => {
                let snap = StoreSnapshot::capture(cx, &self.ready_roms);
                let ready_uninstalled = self
                    .groups
                    .iter()
                    .filter(|g| !snap.group_has_installed(g) && snap.group_has_rom_ready(g))
                    .count();
                let active_filters = self.has_active_filters();
                let show_featured = !active_filters && self.sort == RecompSort::Popular;

                let all_featured: Vec<&DisplayGroup> = if show_featured {
                    self.featured_groups(&snap)
                } else {
                    Vec::new()
                };
                let featured_total = all_featured.len();
                let featured_limit = if self.featured_expanded {
                    featured_total
                } else {
                    FEATURED_DEFAULT_VISIBLE.min(featured_total)
                };
                let visible_featured: Vec<&DisplayGroup> =
                    all_featured.into_iter().take(featured_limit).collect();
                let featured_ids: HashSet<&str> = visible_featured
                    .iter()
                    .map(|g| g.primary.id.as_str())
                    .collect();

                let featured_cards: Vec<AnyElement> = visible_featured
                    .into_iter()
                    .map(|g| {
                        render_featured_card(g, self.origin_label(&g.primary), &snap, window, cx)
                    })
                    .collect();

                // Exclude titles already displayed in the Featured shelf above so the
                // top row of Catalog never duplicates them (unless the whole catalog
                // fits inside the Featured shelf).
                let all_filtered = self.filtered_groups();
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
                let shown: Vec<&DisplayGroup> = filtered.into_iter().take(self.visible).collect();

                let catalog_body: AnyElement = if shown.is_empty() {
                    v_flex()
                        .py_10()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(t("manage.recomps.empty_filtered")),
                        )
                        .when(active_filters, |col| {
                            col.child(
                                Button::new("recomp-clear-filters-empty")
                                    .debug_selector(|| "recomp-clear-filters".to_string())
                                    .outline()
                                    .small()
                                    .icon(IconName::X)
                                    .label(t("manage.recomps.action.clear_filters"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_filters(window, cx);
                                    })),
                            )
                        })
                        .into_any_element()
                } else {
                    match self.layout {
                        ViewMode::Grid => {
                            let cards = shown
                                .into_iter()
                                .map(|g| {
                                    let is_hovered =
                                        self.hovered_card.as_deref() == Some(g.primary.id.as_str());
                                    let hover_id = g.primary.id.clone();
                                    let on_hover =
                                        cx.listener(move |this, hovered: &bool, _, cx| {
                                            this.set_hovered(&hover_id, *hovered, cx);
                                        });
                                    render_poster_card(
                                        g,
                                        self.origin_label(&g.primary),
                                        &snap,
                                        is_hovered,
                                        on_hover,
                                        window,
                                        cx,
                                    )
                                })
                                .collect();
                            card_grid_capped(
                                &self.grid_width,
                                MIN_POSTER_CARD_REM,
                                6,
                                cards,
                                window,
                            )
                            .into_any_element()
                        }
                        ViewMode::Wide => {
                            let cards = shown
                                .into_iter()
                                .map(|g| {
                                    render_wide_card(
                                        g,
                                        self.origin_label(&g.primary),
                                        &snap,
                                        window,
                                        cx,
                                    )
                                })
                                .collect();
                            card_grid_capped(&self.grid_width, MIN_WIDE_CARD_REM, 4, cards, window)
                                .into_any_element()
                        }
                        ViewMode::List => v_flex()
                            .gap_2()
                            .children(shown.into_iter().map(|g| {
                                render_list_row(g, self.origin_label(&g.primary), &snap, window, cx)
                            }))
                            .into_any_element(),
                    }
                };

                let discovered_banner = self.render_discovered_banner(cx);

                v_flex()
                    .gap_4()
                    .children(discovered_banner)
                    .child(self.render_toolbar(ready_uninstalled, cx))
                    .child(self.render_filter_strip(active_filters, cx))
                    // Featured / Popular strip (compact 1-row default, excludes installed games).
                    .when(!featured_cards.is_empty(), |col| {
                        col.child(
                            v_flex()
                                .gap_3()
                                .child(self.render_featured_header(featured_total, cx))
                                .child(card_grid_natural_rows(
                                    &self.featured_width,
                                    MIN_FEAT_CARD_REM,
                                    3,
                                    featured_cards,
                                    window,
                                )),
                        )
                    })
                    // Main catalog section.
                    .child(
                        v_flex()
                            .gap_3()
                            .child(render_catalog_header(total, cx))
                            .child(catalog_body),
                    )
                    .when(remaining > 0, |col| {
                        col.child(
                            h_flex().justify_center().pt_2().child(
                                Button::new("recomp-show-more")
                                    .outline()
                                    .label(t_args(
                                        "manage.recomps.action.show_more",
                                        &[("remaining", &remaining.to_string())],
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.visible += PAGE;
                                        cx.notify();
                                    })),
                            ),
                        )
                    })
                    .into_any_element()
            }
        };

        div().w_full().image_cache(self.images.clone()).child(body)
    }
}

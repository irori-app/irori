//! The library's view criteria as an observable model, and the Filters
//! popover that edits them. A search field at its top finds any filter
//! value by name ([`crate::value_search`]), with how many games carry it.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, Styled as _, Subscription, Task,
    WeakEntity, Window, div, rems,
};
use irori_core::{GameMode, InstallPlatform, Runner};
use irori_services::{EffectiveStatus, StoreFilter};
use irori_ui::i18n::{t, t_args};
use irori_ui::{models, play_status};

mod quick_filters;
mod widgets;
use quick_filters::{
    FiltersTab, library_has_controller_data, library_present_modes, render_controller,
    render_footer, render_game_modes, render_hidden, render_install_and_platform,
    render_more_filters, render_release_years, render_tabs,
};
use widgets::{collapsible_section_header, filter_card, filter_chip, section};

use crate::filter::{self, AccountFilter, ViewFilter};
use crate::value_search::{self, Section, ValueCache};

/// Owner of the library's [`ViewFilter`]. Persists every change except the
/// search query, off the UI thread.
pub struct FilterModel {
    filter: ViewFilter,
    _save: Option<Task<()>>,
}

impl FilterModel {
    pub fn new(filter: ViewFilter) -> Self {
        Self {
            filter,
            _save: None,
        }
    }

    pub fn filter(&self) -> &ViewFilter {
        &self.filter
    }

    /// Change the criteria; notifies observers once, and only on a change.
    pub fn update(&mut self, f: impl FnOnce(&mut ViewFilter), cx: &mut Context<Self>) {
        let before = self.filter.clone();
        f(&mut self.filter);
        if before == self.filter {
            return;
        }
        let persisted_changed = ViewFilter {
            query: String::new(),
            ..before
        } != ViewFilter {
            query: String::new(),
            ..self.filter.clone()
        };
        if persisted_changed && !cfg!(test) {
            let snapshot = self.filter.clone();
            self._save = Some(cx.background_spawn(async move {
                if let Err(e) = filter::save(&snapshot) {
                    tracing::warn!("saving library view: {e:#}");
                }
            }));
        }
        cx.notify();
    }
}

struct ActiveFilters(WeakEntity<FilterModel>);
impl Global for ActiveFilters {}

/// Make `model` the one dialogs update (renaming or deleting the selected
/// category). Set by the library view.
pub fn set_active_filters(model: &Entity<FilterModel>, cx: &mut App) {
    cx.set_global(ActiveFilters(model.downgrade()));
}

/// The library's filter model, while a library view exists.
pub fn active_filters(cx: &App) -> Option<Entity<FilterModel>> {
    cx.try_global::<ActiveFilters>()?.0.upgrade()
}

/// A change of the criteria asked for while no library view existed.
type Change = Box<dyn FnOnce(&mut ViewFilter)>;

/// Changes waiting for the next library view, in the order asked.
#[derive(Default)]
struct PendingChanges(Vec<Change>);
impl Global for PendingChanges {}

/// Change the library's criteria: the open view's at once, else those of the
/// next view, which applies the change over its saved criteria as it is
/// created (a game page opened before the library, from a link or at
/// start, asks this). Either way the change is saved like any other.
pub fn change_filters(change: impl FnOnce(&mut ViewFilter) + 'static, cx: &mut App) {
    match active_filters(cx) {
        Some(model) => model.update(cx, |m, cx| m.update(change, cx)),
        None => cx
            .default_global::<PendingChanges>()
            .0
            .push(Box::new(change)),
    }
}

/// Apply the changes waiting for a library view to its new `model`.
pub(crate) fn apply_pending(model: &Entity<FilterModel>, cx: &mut App) {
    if !cx.has_global::<PendingChanges>() {
        return;
    }
    let changes = std::mem::take(&mut cx.global_mut::<PendingChanges>().0);
    for change in changes {
        model.update(cx, |m, cx| m.update(change, cx));
    }
}

/// Content of the Filters popover. Re-renders when the model changes.
pub struct FiltersPanel {
    model: Entity<FilterModel>,
    /// The stores the library has games of.
    stores_with_games: crate::filter::PerRevision<HashSet<Runner>>,
    /// The systems the library has games of.
    systems: crate::filter::PerRevision<Vec<String>>,
    /// The genres the library's games have, as (key, name).
    genres: crate::filter::PerRevision<Vec<(String, String)>>,
    /// The commonest store tags, as (key, name).
    tags: crate::filter::PerRevision<Vec<(String, String)>>,
    /// Whether the library holds any browser / web-app games.
    has_browser_games: crate::filter::PerRevision<bool>,
    /// Whether any game carries controller support metadata.
    has_controller_data: crate::filter::PerRevision<bool>,
    /// Distinct game modes present in the library.
    present_modes: crate::filter::PerRevision<Vec<GameMode>>,
    /// Distinct release years present in the library, newest first.
    present_years: crate::filter::PerRevision<Vec<i32>>,
    /// Bottom edge of the Filters trigger button in window coordinates,
    /// updated during trigger prepaint so the panel sizes to the room below
    /// the button on the very first frame without measuring itself.
    anchor_bottom: Rc<Cell<Option<Pixels>>>,
    /// The field that finds a filter value by name, made at the first draw
    /// (it needs the window).
    search: Option<Entity<InputState>>,
    /// Every filter value with its count, for the search field.
    values: ValueCache,
    /// Active tab inside the popover (`Filters` | `Sort & Group`).
    active_tab: FiltersTab,
    /// Whether any installed game currently has missing files on disk.
    has_missing: bool,
    /// User-toggled expansion for long filter sections (`None` = auto-open only
    /// when a filter inside that section is active).
    systems_open: Option<bool>,
    statuses_open: Option<bool>,
    modes_open: Option<bool>,
    controller_open: Option<bool>,
    release_years_open: Option<bool>,
    genres_open: Option<bool>,
    tags_open: Option<bool>,
    more_filters_open: Option<bool>,
    _observe: Vec<Subscription>,
}

/// Vertical chrome around the scrollable filter body (`library-filters-sections`
/// or search results): popover offset, padding, search field, tab strip,
/// footer, and popup window margin.
const PANEL_CHROME_REM: f32 = 10.5;

/// Maximum height of the scrollable filter list so the popover fits cleanly
/// below `anchor_bottom` without triggering upward viewport clamping. Falls
/// back to a usable height only when there is too little room below the button.
fn filters_body_height(
    visible: Bounds<Pixels>,
    anchor_bottom: Option<Pixels>,
    rem: Pixels,
) -> Pixels {
    let chrome = rem * PANEL_CHROME_REM;
    let most = (visible.size.height - chrome).max(rem * 4.);
    let min_comfortable = (rem * 10.).min(most);
    let Some(bottom) = anchor_bottom else {
        return (visible.size.height * 0.5 - chrome).clamp(rem * 4., most);
    };
    let room_below = visible.bottom() - bottom - chrome;
    if room_below >= min_comfortable {
        room_below.min(most)
    } else {
        (visible.size.height * 0.5 - chrome)
            .max(min_comfortable)
            .min(most)
    }
}

impl FiltersPanel {
    pub fn new(model: Entity<FilterModel>, cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        Self {
            stores_with_games: Default::default(),
            systems: Default::default(),
            genres: Default::default(),
            tags: Default::default(),
            has_browser_games: Default::default(),
            has_controller_data: Default::default(),
            present_modes: Default::default(),
            present_years: Default::default(),
            anchor_bottom: Rc::new(Cell::new(None)),
            search: None,
            values: ValueCache::default(),
            active_tab: FiltersTab::Filters,
            has_missing: false,
            systems_open: None,
            statuses_open: None,
            modes_open: None,
            controller_open: None,
            release_years_open: None,
            genres_open: None,
            tags_open: None,
            more_filters_open: None,
            _observe: vec![
                cx.observe(&model, |_, _, cx| cx.notify()),
                cx.observe(&m.library, |_, _, cx| cx.notify()),
                cx.observe(&m.accounts, |_, _, cx| cx.notify()),
                cx.observe(&m.settings, |_, _, cx| cx.notify()),
            ],
            model,
        }
    }

    /// Shared cell where the Filters trigger button records its bottom edge
    /// in window coordinates.
    pub(crate) fn anchor_bottom(&self) -> Rc<Cell<Option<Pixels>>> {
        self.anchor_bottom.clone()
    }

    /// Update whether any installed game has missing files on disk.
    pub(crate) fn set_has_missing(&mut self, has_missing: bool, cx: &mut Context<Self>) {
        if self.has_missing != has_missing {
            self.has_missing = has_missing;
            cx.notify();
        }
    }

    fn set(&self, f: impl FnOnce(&mut ViewFilter) + 'static, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| m.update(f, cx));
    }

    /// The value search field, made on first use.
    fn search_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(search) = &self.search {
            return search.clone();
        }
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("library.filters.find_value")));
        self._observe
            .push(cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        self.search = Some(search.clone());
        search
    }

    /// Type `text` into the value search field.
    #[cfg(test)]
    pub(crate) fn search_for(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.search_field(window, cx);
        let text = text.to_owned();
        search.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// The values the last search found, as (name, count); `None` when
    /// nothing is searched or nothing was drawn yet.
    #[cfg(test)]
    pub(crate) fn found_values(&self, cx: &App) -> Option<Vec<(String, usize)>> {
        let query = self.search.as_ref()?.read(cx).value().trim().to_owned();
        if query.is_empty() {
            return None;
        }
        let all = self.values.cached()?;
        Some(
            value_search::find(&all, &query)
                .iter()
                .map(|c| (c.label.clone(), c.count))
                .collect(),
        )
    }
}

/// The popover section a found value belongs to.
fn section_label(section: Section) -> SharedString {
    match section {
        Section::System => t("library.filters.section.system"),
        Section::Status => t("library.filters.section.play_status"),
        Section::Genre => t("library.filters.section.genre"),
        Section::Tag => t("library.filters.section.steam_tags"),
    }
}

impl FiltersPanel {
    /// The values whose names hold `query`, each ticked as its section
    /// would tick it, with its section and how many games carry it.
    fn render_values(
        &mut self,
        f: &ViewFilter,
        query: &str,
        max_h: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (snapshot, user) = {
            let lib = models(cx).library.read(cx);
            (lib.snapshot.clone(), lib.user.clone())
        };
        let all = self
            .values
            .get(&snapshot, &user, irori_ui::i18n::language(), || {
                let system = |id: &str| {
                    irori_engines::systems::get(id).map_or(id.to_owned(), |s| s.short.clone())
                };
                let status = |s: EffectiveStatus| play_status::label(s).to_string();
                let labels = value_search::Labels {
                    system: &system,
                    status: &status,
                };
                value_search::candidates(&snapshot, &user, &labels)
            });
        let hits = value_search::find(&all, query);
        let muted = cx.theme().muted_foreground;
        let more = hits.len().saturating_sub(value_search::MAX_SHOWN);
        let rows: Vec<AnyElement> = hits
            .iter()
            .take(value_search::MAX_SHOWN)
            .enumerate()
            .map(|(ix, hit)| {
                let value = hit.value.clone();
                let games = match hit.count {
                    1 => t("library.filters.value_games_one"),
                    n => t_args(
                        "library.filters.value_games_other",
                        &[("count", &n.to_string())],
                    ),
                };
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Checkbox::new(SharedString::from(format!("filter-value-{ix}")))
                                .label(hit.label.clone())
                                .checked(value.is_picked(f))
                                .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                    let value = value.clone();
                                    this.set(move |f| value.toggle(f), cx)
                                })),
                        ),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .text_xs()
                            .text_color(muted)
                            .child(section_label(hit.value.section()))
                            .child(games),
                    )
                    .into_any_element()
            })
            .collect();
        v_flex()
            .w_full()
            .max_h(max_h)
            .child(
                v_flex().flex_1().overflow_hidden().child(
                    div().flex_1().overflow_hidden().child(
                        v_flex()
                            .id("library-filter-values")
                            .size_full()
                            .overflow_y_scrollbar()
                            .pr_3()
                            .gap_2()
                            .when(rows.is_empty(), |el| {
                                el.child(div().text_sm().text_color(muted).child(t_args(
                                    "library.filters.no_values",
                                    &[("query", query)],
                                )))
                            })
                            .children(rows)
                            .when(more > 0, |el| {
                                el.child(div().text_xs().text_color(muted).child(match more {
                                    1 => t("library.filters.more_values_one"),
                                    n => t_args(
                                        "library.filters.more_values_other",
                                        &[("count", &n.to_string())],
                                    ),
                                }))
                            }),
                    ),
                ),
            )
            .into_any_element()
    }
}

/// Whether `library` contains at least one browser / web-app game.
pub(crate) fn library_has_browser_games(library: &irori_services::LibrarySnapshot) -> bool {
    library.games.iter().any(|g| {
        g.browser_url.is_some()
            || g.installed_platform() == Some(InstallPlatform::Browser)
            || g.platforms.contains(&InstallPlatform::Browser)
    })
}

impl FiltersPanel {
    fn offered_stores(&mut self, cx: &mut Context<Self>) -> Vec<Runner> {
        let m = models(cx).clone();
        let snapshot = m.library.read(cx).snapshot.clone();
        let accounts = m.accounts.read(cx);
        let with_games = self
            .stores_with_games
            .get(&snapshot, filter::stores_with_games);
        filter::offered_stores(with_games, &|r| accounts.is_logged_in(r))
    }

    /// Store chips, shown when the library offers at least two stores.
    fn render_stores(
        &self,
        f: &ViewFilter,
        stores: &[Runner],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if stores.len() < 2 {
            return None;
        }
        let current = match f.store {
            StoreFilter::Store(r) if stores.contains(&r) => Some(r),
            _ => None,
        };
        let model = self.model.clone();
        let options = std::iter::once(None).chain(stores.iter().copied().map(Some));
        Some(
            v_flex()
                .debug_selector(|| "library-filters-store".into())
                .w_full()
                .min_w_0()
                .gap_2()
                .child(section(t("library.filters.section.store"), cx))
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .gap_1p5()
                        .children(options.map(|option| {
                            let model = model.clone();
                            let (id, label): (SharedString, SharedString) = match option {
                                Some(r) => {
                                    (format!("store-{}", r.id()).into(), r.store_name().into())
                                }
                                None => ("store-all".into(), t("library.toolbar.all_stores")),
                            };
                            filter_chip(
                                id,
                                None,
                                label,
                                option == current,
                                move |_, cx| {
                                    let store = match option {
                                        Some(r) => StoreFilter::Store(r),
                                        None => StoreFilter::All,
                                    };
                                    model.update(cx, |m, cx| {
                                        m.update(
                                            move |f| {
                                                if f.store != store {
                                                    f.account = None;
                                                }
                                                f.store = store;
                                            },
                                            cx,
                                        )
                                    });
                                },
                                cx,
                            )
                        })),
                )
                .into_any_element(),
        )
    }

    /// Account switcher for the shown store, when it has two or more signed-in accounts.
    fn render_accounts(
        &self,
        f: &ViewFilter,
        stores: &[Runner],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let runner = f.shown_store(stores)?;
        let accounts: Vec<(String, String)> = models(cx)
            .accounts
            .read(cx)
            .accounts(runner)
            .iter()
            .filter(|a| a.signed_in)
            .map(|a| (a.account_id.clone(), a.display_name.clone()))
            .collect();
        if accounts.len() < 2 {
            return None;
        }
        let current = f
            .account
            .as_ref()
            .filter(|a| a.runner == runner)
            .map(|a| a.account_id.clone());
        let model = self.model.clone();
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(section(t("library.filters.section.account"), cx))
                .child(
                    h_flex().w_full().min_w_0().flex_wrap().gap_1p5().children(
                        std::iter::once(None)
                            .chain(accounts.iter().map(|(id, _)| Some(id.clone())))
                            .enumerate()
                            .map(|(ix, option)| {
                                let model = model.clone();
                                let label: SharedString = match &option {
                                    Some(id) => accounts
                                        .iter()
                                        .find(|(a, _)| a == id)
                                        .map(|(_, name)| name.clone())
                                        .unwrap_or_default()
                                        .into(),
                                    None => t("library.toolbar.all_accounts"),
                                };
                                let selected = option == current;
                                filter_chip(
                                    SharedString::from(format!("filter-account-{ix}")),
                                    None,
                                    label,
                                    selected,
                                    move |_, cx| {
                                        let account = option
                                            .clone()
                                            .map(|account_id| AccountFilter { runner, account_id });
                                        model.update(cx, |m, cx| {
                                            m.update(move |f| f.account = account, cx)
                                        });
                                    },
                                    cx,
                                )
                            }),
                    ),
                )
                .into_any_element(),
        )
    }

    /// The system chips, for libraries with emulated games.
    fn render_systems(&mut self, f: &ViewFilter, cx: &mut Context<Self>) -> Option<AnyElement> {
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        let present = self
            .systems
            .get(&snapshot, crate::filter::present_systems)
            .clone();
        if present.is_empty() {
            return None;
        }
        let active_count = f.systems.len();
        let expanded = self.systems_open.unwrap_or(active_count > 0);
        let panel_weak = cx.entity().downgrade();
        let model = self.model.clone();
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(collapsible_section_header(
                    "filter-section-system",
                    t("library.filters.section.system"),
                    active_count,
                    expanded,
                    move |cx| {
                        panel_weak
                            .update(cx, |this, cx| {
                                this.systems_open = Some(!expanded);
                                cx.notify();
                            })
                            .ok();
                    },
                    cx,
                ))
                .when(expanded, |el| {
                    el.child(h_flex().w_full().min_w_0().flex_wrap().gap_1p5().children(
                        present.into_iter().map(|id| {
                            let model = model.clone();
                            let label = irori_engines::systems::get(&id)
                                .map_or(id.clone(), |s| s.short.clone());
                            let selected = f.systems.contains(&id);
                            filter_chip(
                                SharedString::from(format!("system-{id}")),
                                None,
                                label,
                                selected,
                                move |_, cx| {
                                    let id = id.clone();
                                    model.update(cx, |m, cx| {
                                        m.update(
                                            move |f| {
                                                if !f.systems.remove(&id) {
                                                    f.systems.insert(id);
                                                }
                                            },
                                            cx,
                                        )
                                    });
                                },
                                cx,
                            )
                        }),
                    ))
                })
                .into_any_element(),
        )
    }
}

impl FiltersPanel {
    /// One chip per play status; single-select in the Filters popover
    /// (clicking another status replaces the previous pick; clicking the
    /// active status clears it).
    fn render_statuses(&self, f: &ViewFilter, cx: &mut Context<Self>) -> AnyElement {
        let active_count = f.statuses.len();
        let expanded = self.statuses_open.unwrap_or(active_count > 0);
        let panel_weak = cx.entity().downgrade();
        let model = self.model.clone();
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(collapsible_section_header(
                "filter-section-status",
                t("library.filters.section.play_status"),
                active_count,
                expanded,
                move |cx| {
                    panel_weak
                        .update(cx, |this, cx| {
                            this.statuses_open = Some(!expanded);
                            cx.notify();
                        })
                        .ok();
                },
                cx,
            ))
            .when(expanded, |el| {
                el.child(h_flex().w_full().min_w_0().flex_wrap().gap_1p5().children(
                    EffectiveStatus::ALL.into_iter().map(|status| {
                        let model = model.clone();
                        filter_chip(
                            SharedString::from(format!("play-status-{status:?}")),
                            Some(play_status::icon(status)),
                            play_status::label(status),
                            f.statuses.contains(&status),
                            move |_, cx| {
                                model.update(cx, |m, cx| {
                                    m.update(
                                        move |f| {
                                            if f.statuses.len() == 1 && f.statuses.contains(&status)
                                            {
                                                f.statuses.clear();
                                            } else {
                                                f.statuses.clear();
                                                f.statuses.insert(status);
                                            }
                                        },
                                        cx,
                                    )
                                });
                            },
                            cx,
                        )
                    }),
                ))
            })
            .into_any_element()
    }
}

impl FiltersPanel {
    /// One chip per genre the library has; several may be picked. `None`
    /// when no game has a genre.
    fn render_genres(&mut self, f: &ViewFilter, cx: &mut Context<Self>) -> Option<AnyElement> {
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        let genres = self
            .genres
            .get(&snapshot, crate::filter::present_genres)
            .clone();
        if genres.is_empty() {
            return None;
        }
        let picked: std::collections::HashSet<String> =
            f.genres.iter().map(|g| filter::genre_key(g)).collect();
        let active_count = f.genres.len();
        let expanded = self.genres_open.unwrap_or(active_count > 0);
        let panel_weak = cx.entity().downgrade();
        let model = self.model.clone();
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(collapsible_section_header(
                    "filter-section-genre",
                    t("library.filters.section.genre"),
                    active_count,
                    expanded,
                    move |cx| {
                        panel_weak
                            .update(cx, |this, cx| {
                                this.genres_open = Some(!expanded);
                                cx.notify();
                            })
                            .ok();
                    },
                    cx,
                ))
                .when(expanded, |el| {
                    el.child(h_flex().w_full().min_w_0().flex_wrap().gap_1p5().children(
                        genres.into_iter().map(|(key, name)| {
                            let model = model.clone();
                            let selected = picked.contains(&key);
                            filter_chip(
                                SharedString::from(format!("genre-{key}")),
                                None,
                                name.clone(),
                                selected,
                                move |_, cx| {
                                    let (key, name) = (key.clone(), name.clone());
                                    model.update(cx, |m, cx| {
                                        m.update(
                                            move |f| {
                                                let before = f.genres.len();
                                                f.genres.retain(|g| filter::genre_key(g) != key);
                                                if f.genres.len() == before {
                                                    f.genres.insert(name);
                                                }
                                            },
                                            cx,
                                        )
                                    });
                                },
                                cx,
                            )
                        }),
                    ))
                })
                .into_any_element(),
        )
    }

    /// One chip per common Steam tag, and any picked ones; several may be
    /// picked. `None` when no game has a store tag.
    fn render_tags(&mut self, f: &ViewFilter, cx: &mut Context<Self>) -> Option<AnyElement> {
        use irori_services::search::tag_key;
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        let mut tags = self
            .tags
            .get(&snapshot, crate::filter::present_tags)
            .clone();
        for picked in &f.tags {
            let key = tag_key(picked);
            if !tags.iter().any(|(k, _)| *k == key) {
                tags.push((key, picked.clone()));
            }
        }
        if tags.is_empty() {
            return None;
        }
        let picked: std::collections::HashSet<String> = f.tags.iter().map(|t| tag_key(t)).collect();
        let active_count = f.tags.len();
        let expanded = self.tags_open.unwrap_or(active_count > 0);
        let panel_weak = cx.entity().downgrade();
        let model = self.model.clone();
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(collapsible_section_header(
                    "filter-section-tags",
                    t("library.filters.section.steam_tags"),
                    active_count,
                    expanded,
                    move |cx| {
                        panel_weak
                            .update(cx, |this, cx| {
                                this.tags_open = Some(!expanded);
                                cx.notify();
                            })
                            .ok();
                    },
                    cx,
                ))
                .when(expanded, |el| {
                    el.child(
                        v_flex().w_full().min_w_0().max_h(rems(10.)).child(
                            v_flex().flex_1().overflow_hidden().child(
                                div().flex_1().overflow_hidden().child(
                                    v_flex()
                                        .id("filter-tags-scroll")
                                        .size_full()
                                        .overflow_y_scrollbar()
                                        .pr_2()
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .min_w_0()
                                                .flex_wrap()
                                                .gap_1p5()
                                                .children(tags.into_iter().map(|(key, name)| {
                                                    let model = model.clone();
                                                    let selected = picked.contains(&key);
                                                    filter_chip(
                                                        SharedString::from(format!("tag-{key}")),
                                                        None,
                                                        name.clone(),
                                                        selected,
                                                        move |_, cx| {
                                                            let (key, name) =
                                                                (key.clone(), name.clone());
                                                            model.update(cx, |m, cx| {
                                                                m.update(
                                                                    move |f| {
                                                                        let before = f.tags.len();
                                                                        f.tags.retain(|t| {
                                                                            tag_key(t) != key
                                                                        });
                                                                        if f.tags.len() == before {
                                                                            f.tags.insert(name);
                                                                        }
                                                                    },
                                                                    cx,
                                                                )
                                                            });
                                                        },
                                                        cx,
                                                    )
                                                })),
                                        ),
                                ),
                            ),
                        ),
                    )
                })
                .into_any_element(),
        )
    }
}

impl Render for FiltersPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = self.model.read(cx).filter().clone();
        let offered_stores = self.offered_stores(cx);
        let stores = self.render_stores(&f, &offered_stores, cx);
        let accounts = self.render_accounts(&f, &offered_stores, cx);
        let systems = self.render_systems(&f, cx);
        let genres = self.render_genres(&f, cx);
        let tags = self.render_tags(&f, cx);
        let (has_browser, has_controller, present_modes, present_years) = {
            let snapshot = models(cx).library.read(cx).snapshot.clone();
            (
                *self
                    .has_browser_games
                    .get(&snapshot, library_has_browser_games),
                *self
                    .has_controller_data
                    .get(&snapshot, library_has_controller_data),
                self.present_modes
                    .get(&snapshot, library_present_modes)
                    .clone(),
                self.present_years
                    .get(&snapshot, filter::present_release_years)
                    .clone(),
            )
        };
        let model = self.model.clone();

        // The popover opens under its button and clamps upward if it overflows
        // the window: size the scrollable body from the button's measured
        // bottom edge so it fits below the trigger on the very first frame.
        let visible = irori_ui::style::visible_bounds(window);
        let rem = window.rem_size();
        let max_h = filters_body_height(visible, self.anchor_bottom.get(), rem);

        let panel_weak = cx.entity().downgrade();
        let tab_panel_weak = panel_weak.clone();
        let modes_weak = panel_weak.clone();
        let ctrl_weak = panel_weak.clone();
        let rel_weak = panel_weak.clone();
        let more_weak = panel_weak;
        let organize = crate::view::sort::render_organize_section(model.clone(), &f, cx);

        let modes_expanded = self.modes_open.unwrap_or(!f.modes.is_empty());
        let ctrl_expanded = self.controller_open.unwrap_or(f.controller.is_some());
        let years_expanded = self
            .release_years_open
            .unwrap_or(!f.release_years.is_empty());
        let more_active = f.favourites_only
            || f.updates_only
            || f.offline_only
            || f.hide_unavailable
            || f.hide_third_party;
        let more_expanded = self.more_filters_open.unwrap_or(more_active);
        let has_updates = !models(cx).library.read(cx).updates.is_empty();
        let more_filters = render_more_filters(
            &model,
            &f,
            has_updates,
            self.has_missing,
            more_expanded,
            move |cx| {
                more_weak
                    .update(cx, |this, cx| {
                        this.more_filters_open = Some(!more_expanded);
                        cx.notify();
                    })
                    .ok();
            },
            cx,
        );
        let game_modes = render_game_modes(
            &model,
            &f,
            &present_modes,
            modes_expanded,
            move |cx| {
                modes_weak
                    .update(cx, |this, cx| {
                        this.modes_open = Some(!modes_expanded);
                        cx.notify();
                    })
                    .ok();
            },
            cx,
        );
        let controller = render_controller(
            &model,
            &f,
            has_controller,
            ctrl_expanded,
            move |cx| {
                ctrl_weak
                    .update(cx, |this, cx| {
                        this.controller_open = Some(!ctrl_expanded);
                        cx.notify();
                    })
                    .ok();
            },
            cx,
        );
        let release_years = render_release_years(
            &model,
            &f,
            &present_years,
            years_expanded,
            move |cx| {
                rel_weak
                    .update(cx, |this, cx| {
                        this.release_years_open = Some(!years_expanded);
                        cx.notify();
                    })
                    .ok();
            },
            cx,
        );
        let install_and_platform = render_install_and_platform(&model, &f, has_browser, cx);
        let store_card = (stores.is_some() || accounts.is_some()).then(|| {
            let mut items = Vec::new();
            if let Some(s) = stores {
                items.push(s);
            }
            if let Some(a) = accounts {
                items.push(a);
            }
            filter_card(items, cx)
        });
        let tab_body: AnyElement = match self.active_tab {
            FiltersTab::Filters => v_flex()
                .id("library-filters-sections")
                .size_full()
                .overflow_y_scrollbar()
                .pr_2()
                .gap_2p5()
                .child(install_and_platform)
                .children(store_card)
                .when_some(systems, |el, systems| el.child(systems))
                .child(self.render_statuses(&f, cx))
                .when_some(game_modes, |el, gm| el.child(gm))
                .when_some(controller, |el, ctrl| el.child(ctrl))
                .when_some(release_years, |el, yrs| el.child(yrs))
                .when_some(genres, |el, genres| el.child(genres))
                .when_some(tags, |el, tags| el.child(tags))
                .child(more_filters)
                .child(render_hidden(&model, &f, cx))
                .into_any_element(),
            FiltersTab::Organize => v_flex()
                .id("library-filters-organize")
                .size_full()
                .overflow_y_scrollbar()
                .pr_2()
                .gap_2p5()
                .child(organize)
                .into_any_element(),
        };
        let sections = v_flex().w_full().min_w_0().max_h(max_h).child(
            v_flex()
                .flex_1()
                .overflow_hidden()
                .child(div().flex_1().overflow_hidden().child(tab_body)),
        );

        let search = self.search_field(window, cx);
        let query = search.read(cx).value().trim().to_owned();
        let active_count = f.active_count();
        let tabs = query.is_empty().then(|| {
            render_tabs(
                self.active_tab,
                active_count,
                f.group != crate::filter::Grouping::None,
                move |tab, cx| {
                    tab_panel_weak
                        .update(cx, |this, cx| {
                            if this.active_tab != tab {
                                this.active_tab = tab;
                                cx.notify();
                            }
                        })
                        .ok();
                },
                cx,
            )
        });
        let body = if query.is_empty() {
            sections.into_any_element()
        } else {
            self.render_values(&f, &query, max_h, cx)
        };

        irori_ui::surface::glass_panel(rem * 0.95, cx)
            .id("library-filters-panel")
            .debug_selector(|| "library-filters-panel".into())
            .flex()
            .flex_col()
            .w(rems(25.5))
            .p_3p5()
            .gap_2p5()
            .text_color(cx.theme().popover_foreground)
            .child(
                Input::new(&search)
                    .small()
                    .rounded_full()
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).small()),
            )
            .children(tabs)
            .child(body)
            .child(render_footer(self.active_tab, &f, &model, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};

    #[test]
    fn detects_browser_games_only_when_present() {
        let pc = crate::filter::tests::game(Runner::Steam, "1", "Hades", true);
        let snap = crate::filter::tests::snapshot(vec![pc.clone()]);
        assert!(!library_has_browser_games(&snap));

        let mut web =
            (*crate::filter::tests::game(Runner::Sideload, "2", "GeForce NOW", true)).clone();
        web.browser_url = Some("https://play.geforcenow.com".into());
        let snap_web = crate::filter::tests::snapshot(vec![pc, std::sync::Arc::new(web)]);
        assert!(library_has_browser_games(&snap_web));
    }

    #[test]
    fn filters_fit_under_their_button_or_fall_back_near_bottom() {
        let rem = px(16.);
        let chrome = rem * PANEL_CHROME_REM;
        let visible = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(800.)));
        // Room under a button near the top: fills the remaining space below it.
        assert_eq!(
            filters_body_height(visible, Some(px(100.)), rem),
            px(800.) - px(100.) - chrome
        );
        // Near the foot: too little room below, so it falls back to half the
        // window (minus chrome) and lets the positioner shift upward.
        assert_eq!(
            filters_body_height(visible, Some(px(700.)), rem),
            px(400.) - chrome
        );
        // Never taller than the window, even before the trigger is measured.
        let short = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(200.)));
        assert!(filters_body_height(short, None, rem) <= px(200.));
    }

    #[test]
    fn filters_fit_1080p_below_trigger_including_top_sections() {
        let rem = px(16.);
        let chrome = rem * PANEL_CHROME_REM;
        // Header toolbar (140px), Continue playing (440px), Favourites (560px).
        for anchor_bottom in [px(140.), px(440.), px(560.)] {
            for height in [px(1080.), px(1032.)] {
                let visible = Bounds::new(point(px(0.), px(0.)), size(px(1920.), height));
                let max_h = filters_body_height(visible, Some(anchor_bottom), rem);
                assert!(
                    max_h >= rem * 10.,
                    "unexpectedly cramped for anchor={anchor_bottom:?} height={height:?}: {max_h:?}"
                );
                assert!(
                    anchor_bottom + max_h + chrome <= visible.bottom(),
                    "overflows {height:?} (would push popover over trigger): anchor={anchor_bottom:?} max_h={max_h:?}"
                );
            }
        }
    }

    #[test]
    fn persisted_part_ignores_query() {
        let a = ViewFilter {
            query: "a".into(),
            ..Default::default()
        };
        let b = ViewFilter {
            query: "b".into(),
            ..Default::default()
        };
        assert_eq!(
            ViewFilter {
                query: String::new(),
                ..a
            },
            ViewFilter {
                query: String::new(),
                ..b
            }
        );
    }
}

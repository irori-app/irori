//! The library's view criteria as an observable model, and the Filters & Sort
//! popover that edits them. A smart search field at its top finds any filter
//! value by name ([`crate::value_search`]) or narrows an active facet
//! drill-down ([`drilldown`]).

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, Focusable as _, Global,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, div, px,
    rems,
};
use irori_core::{InstallPlatform, Runner};
use irori_services::{AchievementStatus, EffectiveStatus};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models, play_status};

mod drilldown;
mod drilldown_rows;
mod quick_filters;
mod widgets;
use drilldown::{Facet, render_drilldown};
use quick_filters::{
    FiltersTab, render_footer, render_hidden, render_install_and_quick, render_tabs,
};
use widgets::{active_accent, facet_pill, filter_chip, section, status_filter_chip};

use crate::filter::{self, AccountFilter, ViewFilter};
use crate::value_search::{self, ValueCache};

/// Natural player-centric display order for play statuses (`Playing` first).
const STATUS_ORDER: [EffectiveStatus; 7] = [
    EffectiveStatus::Playing,
    EffectiveStatus::PlanToPlay,
    EffectiveStatus::Beaten,
    EffectiveStatus::OnHold,
    EffectiveStatus::Played,
    EffectiveStatus::Abandoned,
    EffectiveStatus::NotPlayed,
];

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

/// Cached tracked-achievement totals keyed by `(library_revision, achievement_index_ptr)`.
#[derive(Clone, Copy)]
struct AchCountsCache {
    key: (u64, usize),
    tracked: usize,
    per_status: [usize; 4],
}

/// Content of the Filters popover. Re-renders when the model changes.
pub struct FiltersPanel {
    model: Entity<FilterModel>,
    /// The stores the library has games of.
    stores_with_games: crate::filter::PerRevision<HashSet<Runner>>,
    /// The systems the library has games of.
    systems: crate::filter::PerRevision<Vec<String>>,
    /// Whether any game names a developer.
    has_developers: crate::filter::PerRevision<bool>,
    /// Distinct release years present in the library, newest first.
    present_years: crate::filter::PerRevision<Vec<i32>>,
    /// Cached `(tracked_games, [per-AchievementStatus counts])`.
    ach_counts: Option<AchCountsCache>,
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
    /// Active facet drill-down inside the `Filters` tab, if any.
    active_facet: Option<Facet>,
    /// Whether any installed game currently has missing files on disk.
    has_missing: bool,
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
        let b = backend(cx);
        let warm_task = irori_ui::state::run_infallible(cx, async move {
            let _ = b.achievement_index().await;
        });
        cx.spawn(async move |this, cx| {
            warm_task.await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        Self {
            stores_with_games: Default::default(),
            systems: Default::default(),
            has_developers: Default::default(),
            present_years: Default::default(),
            ach_counts: None,
            anchor_bottom: Rc::new(Cell::new(None)),
            search: None,
            values: ValueCache::default(),
            active_tab: FiltersTab::Filters,
            active_facet: None,
            has_missing: false,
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

    fn open_facet(&mut self, facet: Facet, window: &mut Window, cx: &mut Context<Self>) {
        self.active_facet = Some(facet);
        let search = self.search_field(window, cx);
        search.update(cx, |s, cx| {
            s.set_value(String::new(), window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn close_facet(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.active_facet = None;
        if let (Some(search), Some(window)) = (&self.search, window) {
            search.update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
        cx.notify();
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
        let (snapshot, user, has_updates) = {
            let lib = models(cx).library.read(cx);
            (
                lib.snapshot.clone(),
                lib.user.clone(),
                !lib.updates.is_empty(),
            )
        };
        let has_missing = self.has_missing;
        let has_browser = library_has_browser_games(&snapshot);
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
                value_search::panel_candidates(
                    &snapshot,
                    &user,
                    &labels,
                    has_updates,
                    has_missing,
                    has_browser,
                )
            });
        let hits = value_search::find_for_tab(&all, query, self.active_tab == FiltersTab::Organize);
        let muted = cx.theme().muted_foreground;
        let more = hits.len().saturating_sub(value_search::MAX_SHOWN);
        let model = self.model.clone();
        let rows: Vec<AnyElement> = hits
            .iter()
            .take(value_search::MAX_SHOWN)
            .enumerate()
            .map(|(ix, hit)| {
                let value = hit.value.clone();
                let section = value.section();
                let games = section.shows_count().then(|| match hit.count {
                    1 => t("library.filters.value_games_one"),
                    n => t_args(
                        "library.filters.value_games_other",
                        &[("count", &n.to_string())],
                    ),
                });
                let row_model = model.clone();
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Checkbox::new(SharedString::from(format!("filter-value-{ix}")))
                                .label(hit.label.clone())
                                .checked(value.is_picked(f))
                                .on_change(cx.listener(move |this, _: &bool, window, cx| {
                                    if let value_search::Value::Hidden(mode) = value {
                                        crate::apply_hidden_mode(
                                            row_model.clone(),
                                            mode,
                                            window,
                                            cx,
                                        );
                                    } else {
                                        let value = value.clone();
                                        this.set(move |f| value.toggle(f), cx);
                                    }
                                })),
                        ),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .text_xs()
                            .text_color(muted)
                            .child(section.label())
                            .children(games),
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

fn library_has_developers(library: &irori_services::LibrarySnapshot) -> bool {
    library
        .games
        .iter()
        .any(|g| filter::Company::Developer.of(g).is_some())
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
                .py_0p5()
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

    /// Open section with coloured semantic icon pills for each play status in
    /// natural order (`Playing` first); single-select.
    fn render_statuses(&self, f: &ViewFilter, cx: &mut Context<Self>) -> AnyElement {
        let model = self.model.clone();
        v_flex()
            .debug_selector(|| "library-filters-status".into())
            .w_full()
            .min_w_0()
            .py_0p5()
            .gap_2()
            .child(section(t("library.filters.section.play_status"), cx))
            .child(h_flex().w_full().min_w_0().flex_wrap().gap_1p5().children(
                STATUS_ORDER.into_iter().map(|status| {
                    let model = model.clone();
                    status_filter_chip(
                        SharedString::from(format!("play-status-{status:?}")),
                        status,
                        f.statuses.contains(&status),
                        move |_, cx| {
                            model.update(cx, |m, cx| {
                                m.update(
                                    move |f| {
                                        if f.statuses.len() == 1 && f.statuses.contains(&status) {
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
            .into_any_element()
    }

    /// Count games in the library with tracked achievements and per-status totals,
    /// cached by `(library.revision, achievement_index_ptr)` so frames stay cheap.
    fn achievement_counts(&mut self, cx: &App) -> (usize, [usize; 4]) {
        let lib = models(cx).library.read(cx);
        let ach = backend(cx).cached_achievement_index();
        let key = (lib.snapshot.revision, Arc::as_ptr(&ach) as usize);
        if let Some(cached) = self.ach_counts
            && cached.key == key
        {
            return (cached.tracked, cached.per_status);
        }
        let mut tracked = 0usize;
        let mut per_status = [0usize; 4];
        if !ach.games.is_empty() {
            for game in &lib.snapshot.games {
                let game_key = game.id().key();
                if lib.user.hidden.contains(&game_key) {
                    continue;
                }
                let Some(ga) = ach.games.get(&game_key) else {
                    continue;
                };
                if ga.total == 0 {
                    continue;
                }
                tracked += 1;
                for (ix, status) in AchievementStatus::ALL.into_iter().enumerate() {
                    if status.matches(ga)
                        && let Some(slot) = per_status.get_mut(ix)
                    {
                        *slot += 1;
                    }
                }
            }
        }
        self.ach_counts = Some(AchCountsCache {
            key,
            tracked,
            per_status,
        });
        (tracked, per_status)
    }

    /// Achievements filter section: hidden when no games track achievements and
    /// no achievement filter is active; otherwise a `Has achievements` switch
    /// with count plus only the populated (or active) status chips.
    fn render_achievements(
        &mut self,
        f: &ViewFilter,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (tracked, per_status) = self.achievement_counts(cx);
        let any_active = f.has_achievements_only || !f.achievement_statuses.is_empty();
        if tracked == 0 && !any_active {
            return None;
        }

        let theme = cx.theme();
        let (fg, muted) = (theme.foreground, theme.muted_foreground);
        let model = self.model.clone();
        let has_model = model.clone();
        let switch_row = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Icon::new(IconName::Trophy)
                            .xsmall()
                            .flex_shrink_0()
                            .text_color(if f.has_achievements_only {
                                active_accent(cx)
                            } else {
                                muted
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_medium()
                            .text_color(fg)
                            .child(t("library.filters.has_achievements")),
                    )
                    .when(tracked > 0, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(muted)
                                .child(tracked.to_string()),
                        )
                    }),
            )
            .child(
                Switch::new("filter-ach-has")
                    .xsmall()
                    .checked(f.has_achievements_only)
                    .on_click(move |on: &bool, _, cx| {
                        let on = *on;
                        has_model.update(cx, |m, cx| {
                            m.update(move |f| f.has_achievements_only = on, cx)
                        });
                    }),
            );

        let mut chips: Vec<AnyElement> = Vec::with_capacity(AchievementStatus::ALL.len());
        for (ix, status) in AchievementStatus::ALL.into_iter().enumerate() {
            let count = per_status.get(ix).copied().unwrap_or(0);
            let selected = f.achievement_statuses.contains(&status);
            if count == 0 && !selected {
                continue;
            }
            let m = model.clone();
            let base_label = filter::achievement_status_label(status);
            let label: SharedString = if count > 0 {
                SharedString::from(format!("{base_label} ({count})"))
            } else {
                base_label
            };
            chips.push(filter_chip(
                SharedString::from(format!("filter-ach-status-{status:?}")),
                None,
                label,
                selected,
                move |_, cx| {
                    m.update(cx, |m, cx| {
                        m.update(
                            move |f| {
                                if !f.achievement_statuses.remove(&status) {
                                    f.achievement_statuses.insert(status);
                                }
                            },
                            cx,
                        )
                    });
                },
                cx,
            ));
        }
        Some(
            v_flex()
                .debug_selector(|| "library-filters-achievements".into())
                .w_full()
                .min_w_0()
                .py_0p5()
                .gap_2()
                .child(section(t("library.filters.section.achievements"), cx))
                .child(switch_row)
                .when(!chips.is_empty(), |col| {
                    col.child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .gap_1p5()
                            .children(chips),
                    )
                })
                .into_any_element(),
        )
    }

    /// Interactive facet pills (`Store ›`, `Collection ›`, `Tags ›`,
    /// `Developer ›`, `Release year ›`, `System ›`, plus conditional
    /// `Hide missing`) that open dedicated drill-down views inside the popover.
    fn render_facets(
        &mut self,
        f: &ViewFilter,
        offered_stores: &[Runner],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (has_systems, has_devs, has_years, has_collections) = {
            let lib = models(cx).library.read(cx);
            let snapshot = lib.snapshot.clone();
            let user = &lib.user;
            let systems = !self
                .systems
                .get(&snapshot, filter::present_systems)
                .is_empty();
            let devs = *self.has_developers.get(&snapshot, library_has_developers);
            let years = !self
                .present_years
                .get(&snapshot, filter::present_release_years)
                .is_empty();
            let cols = !user.smart_categories.is_empty()
                || !user.categories.is_empty()
                || f.has_categories();
            (systems, devs, years, cols)
        };
        let theme = cx.theme();
        let panel_weak = cx.entity().downgrade();
        let mut pills: Vec<AnyElement> = Vec::new();

        let mut push_facet =
            |id: &'static str, facet: Facet, icon: IconName, tint: gpui_kit::Hsla| {
                let weak = panel_weak.clone();
                pills.push(facet_pill(
                    id,
                    icon,
                    tint,
                    facet.title(),
                    facet.active_count(f),
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.open_facet(facet, window, cx));
                    },
                    cx,
                ));
            };

        if !offered_stores.is_empty() || !f.selected_stores().is_empty() {
            push_facet(
                "filter-facet-store",
                Facet::Store,
                IconName::Store,
                theme.info,
            );
        }
        if has_collections {
            push_facet(
                "filter-facet-collection",
                Facet::Collection,
                IconName::FolderOpen,
                theme.chart_5,
            );
        }
        // Tags is always offered with the full library + POPULAR_TAGS catalog.
        push_facet(
            "filter-facet-tags",
            Facet::Tags,
            IconName::Tags,
            theme.success,
        );
        if has_devs || !f.developers.is_empty() {
            push_facet(
                "filter-facet-developer",
                Facet::Developer,
                IconName::Building2,
                theme.warning,
            );
        }
        if has_years || f.released != filter::ReleaseWindow::Any || !f.release_years.is_empty() {
            push_facet(
                "filter-facet-year",
                Facet::ReleaseYear,
                IconName::CalendarDays,
                theme.info,
            );
        }
        if has_systems || !f.systems.is_empty() || !f.exo_collections.is_empty() {
            push_facet(
                "filter-facet-system",
                Facet::System,
                IconName::Cpu,
                theme.chart_5,
            );
        }
        if self.has_missing || f.hide_unavailable {
            let m = self.model.clone();
            pills.push(filter_chip(
                "filter-quick-hide-missing",
                Some(IconName::TriangleAlert),
                t("library.filters.hide_missing"),
                f.hide_unavailable,
                move |_, cx| {
                    m.update(cx, |m, cx| {
                        m.update(|f| f.hide_unavailable = !f.hide_unavailable, cx)
                    });
                },
                cx,
            ));
        }

        v_flex()
            .debug_selector(|| "library-filters-facets".into())
            .w_full()
            .min_w_0()
            .py_0p5()
            .gap_2()
            .child(section(t("library.filters.section.filter_by"), cx))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap_1p5()
                    .children(pills),
            )
            .into_any_element()
    }
}

impl Render for FiltersPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = self.model.read(cx).filter().clone();
        let offered_stores = self.offered_stores(cx);
        let accounts = self.render_accounts(&f, &offered_stores, cx);
        let has_updates = !models(cx).library.read(cx).updates.is_empty();
        let model = self.model.clone();

        // The popover opens under its button and clamps upward if it overflows
        // the window: size the scrollable body from the button's measured
        // bottom edge so it fits below the trigger on the very first frame.
        let visible = irori_ui::style::visible_bounds(window);
        let rem = window.rem_size();
        let max_h = filters_body_height(visible, self.anchor_bottom.get(), rem);

        let search = self.search_field(window, cx);
        let search_focused = search.focus_handle(cx).is_focused(window);
        let query = search.read(cx).value().trim().to_owned();
        let active_facet = self.active_facet;

        let panel_weak = cx.entity().downgrade();
        let tab_panel_weak = panel_weak.clone();
        let back_weak = panel_weak.clone();
        let chip_weak = panel_weak.clone();
        let reset_weak = panel_weak;

        let active_count = f.active_count();
        let show_tabs = active_facet.is_none() && query.is_empty();
        let tabs = show_tabs.then(|| {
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

        let body: AnyElement = if let Some(facet) = active_facet {
            render_drilldown(
                facet,
                &f,
                &offered_stores,
                &query,
                max_h,
                &model,
                move |cx| {
                    let _ = back_weak.update(cx, |this, cx| this.close_facet(None, cx));
                },
                cx,
            )
        } else if !query.is_empty() {
            self.render_values(&f, &query, max_h, cx)
        } else {
            let tab_body: AnyElement = match self.active_tab {
                FiltersTab::Filters => {
                    let install_and_quick = render_install_and_quick(&model, &f, has_updates, cx);
                    let statuses = self.render_statuses(&f, cx);
                    let achievements = self.render_achievements(&f, cx);
                    let facets = self.render_facets(&f, &offered_stores, cx);
                    let hidden = render_hidden(&model, &f, cx);
                    let mut groups: Vec<AnyElement> = vec![install_and_quick, statuses];
                    if let Some(ach) = achievements {
                        groups.push(ach);
                    }
                    groups.push(facets);
                    if let Some(acc) = accounts {
                        groups.push(acc);
                    }
                    groups.push(hidden);
                    let mut col = v_flex()
                        .id("library-filters-sections")
                        .size_full()
                        .overflow_y_scrollbar()
                        .pr_2()
                        .gap_2();
                    for (ix, item) in groups.into_iter().enumerate() {
                        if ix > 0 {
                            col = col.child(irori_ui::surface::hairline(cx));
                        }
                        col = col.child(item);
                    }
                    col.into_any_element()
                }
                FiltersTab::Organize => {
                    let organize =
                        crate::view::sort::render_organize_section(model.clone(), &f, cx);
                    v_flex()
                        .id("library-filters-organize")
                        .size_full()
                        .overflow_y_scrollbar()
                        .pr_2()
                        .gap_2p5()
                        .child(organize)
                        .into_any_element()
                }
            };
            v_flex()
                .w_full()
                .min_w_0()
                .max_h(max_h)
                .child(
                    v_flex()
                        .flex_1()
                        .overflow_hidden()
                        .child(div().flex_1().overflow_hidden().child(tab_body)),
                )
                .into_any_element()
        };

        let theme = cx.theme();
        let primary = theme.primary;
        let active_fg = active_accent(cx);
        let search_border = if search_focused || active_facet.is_some() {
            primary.opacity(0.65)
        } else {
            irori_ui::surface::hairline_color(cx)
        };
        let facet_chip = active_facet.map(|facet| {
            h_flex()
                .id("filter-drill-prefix-chip")
                .debug_selector(|| "filter-drill-prefix-chip".into())
                .flex_none()
                .items_center()
                .gap_1()
                .px_2()
                .py(px(1.))
                .rounded_full()
                .bg(primary.opacity(0.16))
                .border_1()
                .border_color(primary.opacity(0.6))
                .text_xs()
                .font_semibold()
                .text_color(active_fg)
                .cursor_pointer()
                .child(facet.prefix())
                .child(Icon::new(IconName::X).xsmall())
                .on_click(move |_, window, cx| {
                    let _ = chip_weak.update(cx, |this, cx| this.close_facet(Some(window), cx));
                })
        });
        let search_capsule = h_flex()
            .w_full()
            .h(rems(2.))
            .px_2p5()
            .gap_1p5()
            .items_center()
            .rounded_full()
            .bg(theme.secondary.opacity(0.55))
            .border_1()
            .border_color(search_border)
            .child(
                Icon::new(IconName::Search)
                    .xsmall()
                    .flex_shrink_0()
                    .text_color(if search_focused || active_facet.is_some() {
                        primary
                    } else {
                        theme.muted_foreground
                    }),
            )
            .children(facet_chip)
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&search)
                        .appearance(false)
                        .small()
                        .cleanable(true),
                ),
            );

        irori_ui::surface::glass_panel(rem * 0.95, cx)
            .id("library-filters-panel")
            .debug_selector(|| "library-filters-panel".into())
            .flex()
            .flex_col()
            .w(rems(25.5))
            .p_3p5()
            .gap_2p5()
            .text_color(theme.popover_foreground)
            .child(search_capsule)
            .children(tabs)
            .child(body)
            .child(render_footer(
                &f,
                &model,
                move |cx| {
                    let _ = reset_weak.update(cx, |this, cx| this.close_facet(None, cx));
                },
                cx,
            ))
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
        assert_eq!(
            filters_body_height(visible, Some(px(100.)), rem),
            px(800.) - px(100.) - chrome
        );
        assert_eq!(
            filters_body_height(visible, Some(px(700.)), rem),
            px(400.) - chrome
        );
        let short = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(200.)));
        assert!(filters_body_height(short, None, rem) <= px(200.));
    }

    #[test]
    fn filters_fit_1080p_below_trigger_including_top_sections() {
        let rem = px(16.);
        let chrome = rem * PANEL_CHROME_REM;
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

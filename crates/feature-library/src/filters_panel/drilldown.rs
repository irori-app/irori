//! Drill-down facet picker inside the unified Filters popover (`store:`,
//! `collection:`, `tag:`, `dev:`, `year:`, `system:`).
//!
//! Clicking any facet pill in `Filters` opens this dedicated searchable list
//! with multi-select rows, real game counts, brand logos / collection tints,
//! and quick year-range pills (`This year`, `Last 5 years`, `Older`) on
//! `Release year`.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::Runner;
use irori_services::search::tag_key;
use irori_services::{CategoryIndex, LibrarySnapshot, UserData};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::FilterModel;
use super::widgets::{FilterSegment, active_accent, segmented_filter_bar};
use crate::dialogs::collection::POPULAR_TAGS;
use crate::filter::{self, CategoryFilter, Company, ReleaseWindow, ViewFilter};

/// Which facet is currently drilled into inside the Filters popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Facet {
    Store,
    Collection,
    Tags,
    Developer,
    ReleaseYear,
    System,
}

impl Facet {
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Facet::Store => "store:",
            Facet::Collection => "collection:",
            Facet::Tags => "tag:",
            Facet::Developer => "dev:",
            Facet::ReleaseYear => "year:",
            Facet::System => "system:",
        }
    }

    pub(super) fn title(self) -> SharedString {
        match self {
            Facet::Store => t("library.filters.section.store"),
            Facet::Collection => t("library.toolbar.group.category"),
            Facet::Tags => t("library.filters.section.steam_tags"),
            Facet::Developer => t("library.filters.section.developer"),
            Facet::ReleaseYear => t("library.filters.section.release_year"),
            Facet::System => t("library.filters.section.system"),
        }
    }

    pub(super) fn active_count(self, f: &ViewFilter) -> usize {
        match self {
            Facet::Store => f.selected_stores().len(),
            Facet::Collection => f.categories.len() + f.smart_categories.len(),
            Facet::Tags => f.tags.len(),
            Facet::Developer => f.developers.len(),
            Facet::ReleaseYear => {
                f.release_years.len() + usize::from(f.released != ReleaseWindow::Any)
            }
            Facet::System => f.systems.len(),
        }
    }

    pub(super) fn clear(self, f: &mut ViewFilter) {
        match self {
            Facet::Store => f.clear_stores(),
            Facet::Collection => {
                f.categories.clear();
                f.smart_categories.clear();
            }
            Facet::Tags => f.tags.clear(),
            Facet::Developer => f.developers.clear(),
            Facet::ReleaseYear => {
                f.released = ReleaseWindow::Any;
                f.release_years.clear();
            }
            Facet::System => f.systems.clear(),
        }
    }
}

type RowClick = Box<dyn Fn(&mut Window, &mut App)>;

struct DrillRow {
    id: SharedString,
    label: SharedString,
    count: usize,
    selected: bool,
    leading: Option<AnyElement>,
    on_click: RowClick,
}

fn toggle_in(model: Entity<FilterModel>, change: impl Fn(&mut ViewFilter) + 'static) -> RowClick {
    Box::new(move |_, cx| {
        model.update(cx, |m, cx| m.update(|f| change(f), cx));
    })
}

fn fold(s: &str) -> String {
    s.trim().to_lowercase()
}

fn matches_query(label: &str, query_lower: &str) -> bool {
    query_lower.is_empty() || label.to_lowercase().contains(query_lower)
}

fn store_rows(
    f: &ViewFilter,
    offered: &[Runner],
    snapshot: &LibrarySnapshot,
    query_lower: &str,
    model: &Entity<FilterModel>,
) -> Vec<DrillRow> {
    let picked = f.selected_stores();
    let mut counts: HashMap<Runner, usize> = HashMap::new();
    for g in &snapshot.games {
        *counts.entry(g.id().runner).or_insert(0) += 1;
    }
    let mut runners: Vec<Runner> = offered.to_vec();
    for &r in &picked {
        if !runners.contains(&r) {
            runners.push(r);
        }
    }
    irori_core::util::sort_by(&mut runners, |a, b| {
        let ca = counts.get(a).copied().unwrap_or(0);
        let cb = counts.get(b).copied().unwrap_or(0);
        cb.cmp(&ca).then_with(|| a.store_name().cmp(b.store_name()))
    });
    runners
        .into_iter()
        .filter(|r| matches_query(r.store_name(), query_lower))
        .map(|runner| {
            let m = model.clone();
            let count = counts.get(&runner).copied().unwrap_or(0);
            let leading = Some(
                irori_ui::components::runner_icon(runner, IconName::Store)
                    .xsmall()
                    .flex_shrink_0()
                    .into_any_element(),
            );
            DrillRow {
                id: SharedString::from(format!("drill-store-{}", runner.id())),
                label: runner.store_name().into(),
                count,
                selected: picked.contains(&runner),
                leading,
                on_click: toggle_in(m, move |f| f.toggle_store(runner)),
            }
        })
        .collect()
}

fn collection_rows(
    f: &ViewFilter,
    snapshot: &LibrarySnapshot,
    user: &UserData,
    categories: &CategoryIndex,
    query_lower: &str,
    model: &Entity<FilterModel>,
    cx: &App,
) -> Vec<DrillRow> {
    let mut rows: Vec<DrillRow> = Vec::new();
    let mut smart_entries: Vec<(&String, &irori_services::SmartCategory)> = user
        .smart_categories
        .iter()
        .filter(|(_, c)| !c.is_unreadable())
        .collect();
    irori_core::util::sort_by(&mut smart_entries, |a, b| {
        a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())
    });
    for (id, cat) in smart_entries {
        if !matches_query(&cat.name, query_lower) {
            continue;
        }
        let tint: Option<Hsla> = irori_ui::categories::colour(cat.look.colour.as_deref(), cx);
        let icon = irori_ui::categories::icon_for(
            &irori_services::CategoryRef::Smart(id.clone()),
            cat.look.icon.as_deref(),
        );
        let count = snapshot
            .games
            .iter()
            .filter(|g| categories.contains(id, &g.id()))
            .count();
        let selected = f.smart_categories.contains(id);
        let id_owned = id.clone();
        let m = model.clone();
        let leading = Some(
            Icon::new(icon)
                .xsmall()
                .flex_shrink_0()
                .when_some(tint, |el, c| el.text_color(c))
                .into_any_element(),
        );
        rows.push(DrillRow {
            id: SharedString::from(format!("drill-smart-{id}")),
            label: cat.name.clone().into(),
            count,
            selected,
            leading,
            on_click: Box::new(move |_, cx| {
                let id = id_owned.clone();
                m.update(cx, |m, cx| {
                    m.update(
                        move |f| {
                            if !f.smart_categories.remove(&id) {
                                f.excluded_smart_categories.remove(&id);
                                f.smart_categories.insert(id);
                            }
                        },
                        cx,
                    );
                });
            }),
        });
    }

    let mut manual: Vec<String> = user
        .categories
        .values()
        .flat_map(|s| s.iter().cloned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    for picked in &f.categories {
        if let CategoryFilter::Named(name) = picked
            && !manual.contains(name)
        {
            manual.push(name.clone());
        }
    }
    for name in manual {
        if !matches_query(&name, query_lower) {
            continue;
        }
        let count = snapshot
            .games
            .iter()
            .filter(|g| {
                user.categories
                    .get(&g.id().key())
                    .is_some_and(|s| s.contains(&name))
            })
            .count();
        let key = CategoryFilter::Named(name.clone());
        let selected = f.categories.contains(&key);
        let m = model.clone();
        rows.push(DrillRow {
            id: SharedString::from(format!("drill-cat-{name}")),
            label: name.into(),
            count,
            selected,
            leading: Some(Icon::new(IconName::Folder).xsmall().into_any_element()),
            on_click: Box::new(move |_, cx| {
                let key = key.clone();
                m.update(cx, |m, cx| {
                    m.update(
                        move |f| {
                            if !f.categories.remove(&key) {
                                f.excluded_categories.remove(&key);
                                f.categories.insert(key);
                            }
                        },
                        cx,
                    );
                });
            }),
        });
    }

    let uncat_label = t("library.filter.uncategorized");
    if matches_query(&uncat_label, query_lower) {
        let count = snapshot
            .games
            .iter()
            .filter(|g| {
                user.categories
                    .get(&g.id().key())
                    .is_none_or(|s| s.is_empty())
            })
            .count();
        let selected = f.categories.contains(&CategoryFilter::Uncategorized);
        let m = model.clone();
        rows.push(DrillRow {
            id: "drill-cat-uncategorized".into(),
            label: uncat_label,
            count,
            selected,
            leading: Some(Icon::new(IconName::FolderOpen).xsmall().into_any_element()),
            on_click: Box::new(move |_, cx| {
                m.update(cx, |m, cx| {
                    m.update(
                        |f| {
                            if !f.categories.remove(&CategoryFilter::Uncategorized) {
                                f.excluded_categories.remove(&CategoryFilter::Uncategorized);
                                f.categories.insert(CategoryFilter::Uncategorized);
                            }
                        },
                        cx,
                    );
                });
            }),
        });
    }

    rows
}

/// All library tags & genres (with real game counts, no cap) combined with all
/// `POPULAR_TAGS` from `New collection` so the user always sees the full rich
/// catalog, with matching library tags ordered first.
fn tag_rows(
    f: &ViewFilter,
    snapshot: &LibrarySnapshot,
    query_lower: &str,
    model: &Entity<FilterModel>,
) -> Vec<DrillRow> {
    let mut counts: HashMap<String, (usize, String)> = HashMap::new();
    let mut per_game: HashSet<String> = HashSet::new();
    for g in &snapshot.games {
        per_game.clear();
        let terms = snapshot
            .store_tags(g)
            .iter()
            .map(AsRef::as_ref)
            .chain(g.genres.iter().map(String::as_str));
        for raw in terms {
            let key = tag_key(raw);
            if key.is_empty() || !per_game.insert(key.clone()) {
                continue;
            }
            counts
                .entry(key)
                .or_insert_with(|| (0, raw.trim().to_owned()))
                .0 += 1;
        }
    }
    for &popular in POPULAR_TAGS {
        let key = tag_key(popular);
        counts.entry(key).or_insert_with(|| (0, popular.to_owned()));
    }
    for picked in &f.tags {
        let key = tag_key(picked);
        counts.entry(key).or_insert_with(|| (0, picked.clone()));
    }
    let picked_keys: HashSet<String> = f.tags.iter().map(|t| tag_key(t)).collect();
    let mut items: Vec<(String, usize, String)> = counts
        .into_iter()
        .map(|(k, (n, name))| (k, n, name))
        .filter(|(_, _, name)| matches_query(name, query_lower))
        .collect();
    // Selected first, then tags present in the library (most games first),
    // then popular zero-count tags alphabetically.
    irori_core::util::sort_by(&mut items, |a, b| {
        let sa = picked_keys.contains(&a.0);
        let sb = picked_keys.contains(&b.0);
        sb.cmp(&sa)
            .then_with(|| (b.1 > 0).cmp(&(a.1 > 0)))
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.to_lowercase().cmp(&b.2.to_lowercase()))
    });

    items
        .into_iter()
        .map(|(key, count, name)| {
            let selected = picked_keys.contains(&key);
            let m = model.clone();
            let id = SharedString::from(format!("drill-tag-{key}"));
            let name_for_click = name.clone();
            DrillRow {
                id,
                label: name.into(),
                count,
                selected,
                leading: None,
                on_click: toggle_in(m, move |f| {
                    let before = f.tags.len();
                    f.tags.retain(|t| tag_key(t) != key);
                    if f.tags.len() == before {
                        f.tags.insert(name_for_click.clone());
                    }
                }),
            }
        })
        .collect()
}

fn developer_rows(
    f: &ViewFilter,
    snapshot: &LibrarySnapshot,
    query_lower: &str,
    model: &Entity<FilterModel>,
) -> Vec<DrillRow> {
    let mut counts: HashMap<String, (usize, String)> = HashMap::new();
    for dev in snapshot
        .games
        .iter()
        .filter_map(|g| Company::Developer.of(g))
    {
        let key = filter::company_key(dev);
        if key.is_empty() {
            continue;
        }
        counts.entry(key).or_insert_with(|| (0, dev.to_owned())).0 += 1;
    }
    for picked in &f.developers {
        let key = filter::company_key(picked);
        counts.entry(key).or_insert_with(|| (0, picked.clone()));
    }
    let picked_keys: HashSet<String> = f
        .developers
        .iter()
        .map(|d| filter::company_key(d))
        .collect();
    let mut items: Vec<(String, usize, String)> = counts
        .into_iter()
        .map(|(k, (n, name))| (k, n, name))
        .filter(|(_, _, name)| matches_query(name, query_lower))
        .collect();
    irori_core::util::sort_by(&mut items, |a, b| {
        let sa = picked_keys.contains(&a.0);
        let sb = picked_keys.contains(&b.0);
        sb.cmp(&sa)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.to_lowercase().cmp(&b.2.to_lowercase()))
    });

    items
        .into_iter()
        .map(|(key, count, name)| {
            let selected = picked_keys.contains(&key);
            let m = model.clone();
            let id = SharedString::from(format!("drill-dev-{key}"));
            let name_for_click = name.clone();
            DrillRow {
                id,
                label: name.into(),
                count,
                selected,
                leading: None,
                on_click: toggle_in(m, move |f| {
                    let before = f.developers.len();
                    f.developers.retain(|d| filter::company_key(d) != key);
                    if f.developers.len() == before {
                        f.developers.insert(name_for_click.clone());
                    }
                }),
            }
        })
        .collect()
}

fn release_year_rows(
    f: &ViewFilter,
    snapshot: &LibrarySnapshot,
    query_lower: &str,
    model: &Entity<FilterModel>,
) -> Vec<DrillRow> {
    let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
    for y in snapshot
        .games
        .iter()
        .filter_map(|g| snapshot.release_date(g).and_then(filter::release_year_of))
    {
        *counts.entry(y).or_insert(0) += 1;
    }
    for &picked in &f.release_years {
        counts.entry(picked).or_insert(0);
    }
    counts
        .into_iter()
        .rev()
        .filter(|(year, _)| matches_query(&year.to_string(), query_lower))
        .map(|(year, count)| {
            let selected = f.release_years.contains(&year);
            let m = model.clone();
            DrillRow {
                id: SharedString::from(format!("drill-year-{year}")),
                label: year.to_string().into(),
                count,
                selected,
                leading: None,
                on_click: toggle_in(m, move |f| {
                    if !f.release_years.remove(&year) {
                        f.released = ReleaseWindow::Any;
                        f.release_years.insert(year);
                    }
                }),
            }
        })
        .collect()
}

fn system_rows(
    f: &ViewFilter,
    snapshot: &LibrarySnapshot,
    query_lower: &str,
    model: &Entity<FilterModel>,
) -> Vec<DrillRow> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for sys in snapshot.games.iter().filter_map(|g| g.system.as_ref()) {
        *counts.entry(sys.clone()).or_insert(0) += 1;
    }
    for picked in &f.systems {
        counts.entry(picked.clone()).or_insert(0);
    }
    let mut items: Vec<(String, String, usize)> = counts
        .into_iter()
        .map(|(id, n)| {
            let label = irori_engines::systems::get(&id).map_or(id.clone(), |s| s.short.clone());
            (id, label, n)
        })
        .filter(|(_, label, _)| matches_query(label, query_lower))
        .collect();
    irori_core::util::sort_by(&mut items, |a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    items
        .into_iter()
        .map(|(id, label, count)| {
            let selected = f.systems.contains(&id);
            let m = model.clone();
            let id_for_click = id.clone();
            DrillRow {
                id: SharedString::from(format!("drill-system-{id}")),
                label: label.into(),
                count,
                selected,
                leading: None,
                on_click: toggle_in(m, move |f| {
                    if !f.systems.remove(&id_for_click) {
                        f.systems.insert(id_for_click.clone());
                    }
                }),
            }
        })
        .collect()
}

/// Render the active facet's drill-down picker inside the Filters popover.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_drilldown(
    facet: Facet,
    f: &ViewFilter,
    offered_stores: &[Runner],
    query: &str,
    max_h: Pixels,
    model: &Entity<FilterModel>,
    on_back: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let (snapshot, user, categories) = {
        let lib = models(cx).library.read(cx);
        (
            lib.snapshot.clone(),
            lib.user.clone(),
            lib.categories.clone(),
        )
    };
    let query_lower = fold(query);
    let rows = match facet {
        Facet::Store => store_rows(f, offered_stores, &snapshot, &query_lower, model),
        Facet::Collection => {
            collection_rows(f, &snapshot, &user, &categories, &query_lower, model, cx)
        }
        Facet::Tags => tag_rows(f, &snapshot, &query_lower, model),
        Facet::Developer => developer_rows(f, &snapshot, &query_lower, model),
        Facet::ReleaseYear => release_year_rows(f, &snapshot, &query_lower, model),
        Facet::System => system_rows(f, &snapshot, &query_lower, model),
    };

    let theme = cx.theme();
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let primary = theme.primary;
    let primary_fg = theme.primary_foreground;
    let active_fg = active_accent(cx);
    let border = irori_ui::surface::hairline_color(cx);
    let row_bg = theme.secondary.opacity(0.42);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let mono = theme.mono_font_family.clone();

    let count_active = facet.active_count(f);
    let clear_model = model.clone();
    let header = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            h_flex()
                .id("filter-drill-back")
                .debug_selector(|| "filter-drill-back".into())
                .items_center()
                .gap_1()
                .text_xs()
                .font_semibold()
                .text_color(muted)
                .hover(move |s| s.text_color(fg))
                .cursor_pointer()
                .keyboard_focusable(cx)
                .child(Icon::new(IconName::ChevronLeft).xsmall())
                .child(facet.title())
                .on_click(move |_, _, cx| on_back(cx)),
        )
        .when(count_active > 0, |row| {
            row.child(
                div()
                    .id("filter-drill-clear")
                    .debug_selector(|| "filter-drill-clear".into())
                    .text_xs()
                    .font_medium()
                    .text_color(active_fg)
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .child(t("library.filters.clear_facet"))
                    .on_click(move |_, _, cx| {
                        clear_model.update(cx, |m, cx| m.update(move |f| facet.clear(f), cx));
                    }),
            )
        });

    let year_ranges = (facet == Facet::ReleaseYear).then(|| {
        let ranges = [
            (
                ReleaseWindow::ThisYear,
                "drill-year-range-this",
                t("library.filters.released.this_year"),
            ),
            (
                ReleaseWindow::LastFiveYears,
                "drill-year-range-5y",
                t("library.filters.released.last_five_years"),
            ),
            (
                ReleaseWindow::Older,
                "drill-year-range-older",
                t("library.filters.released.older"),
            ),
        ];
        segmented_filter_bar(
            ranges.into_iter().map(|(win, id, label)| {
                let m = model.clone();
                let selected = f.released == win;
                FilterSegment::new(id, None, label, selected, move |_, cx| {
                    m.update(cx, |m, cx| {
                        m.update(
                            move |f| {
                                if f.released == win {
                                    f.released = ReleaseWindow::Any;
                                } else {
                                    f.released = win;
                                    f.release_years.clear();
                                }
                            },
                            cx,
                        );
                    });
                })
            }),
            cx,
        )
    });

    let list_items: Vec<AnyElement> = rows
        .into_iter()
        .map(|row| {
            let selected = row.selected;
            let on_click = row.on_click;
            let debug_id = row.id.to_string();
            let mono = mono.clone();
            let check_box = h_flex()
                .flex_none()
                .size(px(16.))
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .when(selected, |el| {
                    el.bg(primary)
                        .border_color(primary)
                        .text_color(primary_fg)
                        .child(Icon::new(IconName::Check).xsmall())
                })
                .when(!selected, |el| el.border_color(border));

            h_flex()
                .id(row.id)
                .debug_selector(move || debug_id.clone())
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2p5()
                .py_1p5()
                .rounded(rems(0.75))
                .border_1()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .text_xs()
                .when(selected, |el| {
                    el.bg(primary.opacity(0.14))
                        .border_color(primary.opacity(0.6))
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!selected, |el| {
                    el.bg(row_bg)
                        .border_color(border)
                        .text_color(fg)
                        .hover(move |s| s.bg(hover_bg))
                })
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(check_box)
                        .children(row.leading)
                        .child(div().min_w_0().truncate().child(row.label)),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(mono)
                        .text_xs()
                        .text_color(if row.count == 0 {
                            muted.opacity(0.45)
                        } else {
                            muted
                        })
                        .child(row.count.to_string()),
                )
                .on_click(move |_, window, cx| on_click(window, cx))
                .into_any_element()
        })
        .collect();

    v_flex()
        .id("library-filters-drilldown")
        .debug_selector(|| "library-filters-drilldown".into())
        .w_full()
        .min_w_0()
        .gap_2()
        .child(header)
        .children(year_ranges)
        .child(
            v_flex().w_full().min_w_0().max_h(max_h).child(
                v_flex().flex_1().overflow_hidden().child(
                    div().flex_1().overflow_hidden().child(
                        v_flex()
                            .id("library-drilldown-list")
                            .size_full()
                            .overflow_y_scrollbar()
                            .pr_2()
                            .gap_1()
                            .when(list_items.is_empty(), |col| {
                                col.child(
                                    div()
                                        .py_3()
                                        .text_center()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(t_args(
                                            "library.filters.no_values",
                                            &[("query", query)],
                                        )),
                                )
                            })
                            .children(list_items),
                    ),
                ),
            ),
        )
        .into_any_element()
}

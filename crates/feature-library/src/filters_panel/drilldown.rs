//! Drill-down facet picker inside the unified Filters popover (`store:`,
//! `collection:`, `tag:`, `dev:`, `year:`, `system:`).
//!
//! Clicking any facet pill in `Filters` opens this dedicated searchable list
//! with multi-select rows, real game counts, brand logos / collection tints,
//! and quick year-range pills (`This year`, `Last 5 years`, `Older`) on
//! `Release year`.

use std::collections::{HashMap, HashSet};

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
use irori_ui::theme::UiColors;

use super::FilterModel;
use super::drilldown_rows::{
    developer_rows, exo_collection_rows, ext_collection_rows, release_year_rows, system_rows,
};
use super::widgets::{active_accent, scroll_box};
use crate::dialogs::collection::POPULAR_TAGS;
use crate::filter::{CategoryFilter, ReleaseWindow, ViewFilter};
use crate::view::look::{Segment, segmented_bar};

/// Which facet is currently drilled into inside the Filters popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Facet {
    Store,
    Collection,
    Tags,
    Developer,
    ReleaseYear,
    System,
    Prefix,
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
            Facet::Prefix => "prefix:",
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
            Facet::Prefix => t("library.filters.section.prefix"),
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
            Facet::System => f.systems.len() + f.exo_collections.len(),
            Facet::Prefix => usize::from(f.prefix.is_some()),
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
            Facet::System => {
                f.systems.clear();
                f.exo_collections.clear();
            }
            Facet::Prefix => f.prefix = None,
        }
    }
}

pub(super) type RowClick = Box<dyn Fn(&mut Window, &mut App)>;

pub(super) struct DrillRow {
    pub(super) id: SharedString,
    pub(super) label: SharedString,
    pub(super) count: usize,
    pub(super) selected: bool,
    pub(super) leading: Option<AnyElement>,
    pub(super) on_click: RowClick,
}

pub(super) fn toggle_in(
    model: Entity<FilterModel>,
    change: impl Fn(&mut ViewFilter) + 'static,
) -> RowClick {
    Box::new(move |_, cx| {
        model.update(cx, |m, cx| m.update(|f| change(f), cx));
    })
}

fn fold(s: &str) -> String {
    s.trim().to_lowercase()
}

pub(super) fn matches_query(label: &str, query_lower: &str) -> bool {
    query_lower.is_empty() || label.to_lowercase().contains(query_lower)
}

/// Shared row builder for counted facets (`tag`, `dev`, `system`, `exo`).
/// Sorts selected first (when `selected_first`), then non-zero counts first,
/// count descending, label ascending.
pub(super) fn keyed_rows(
    items: impl IntoIterator<Item = (String, usize, String)>,
    picked_keys: &HashSet<String>,
    id_prefix: &'static str,
    query_lower: &str,
    selected_first: bool,
    model: &Entity<FilterModel>,
    on_toggle: impl Fn(&mut ViewFilter, &str, &str) + Clone + 'static,
) -> Vec<DrillRow> {
    let mut rows: Vec<(String, usize, String)> = items
        .into_iter()
        .filter(|(_, _, name)| matches_query(name, query_lower))
        .collect();
    irori_core::util::sort_by(&mut rows, |a, b| {
        let ord = if selected_first {
            picked_keys
                .contains(&b.0)
                .cmp(&picked_keys.contains(&a.0))
                .then_with(|| (b.1 > 0).cmp(&(a.1 > 0)))
        } else {
            std::cmp::Ordering::Equal
        };
        ord.then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.to_lowercase().cmp(&b.2.to_lowercase()))
    });
    rows.into_iter()
        .map(|(key, count, name)| {
            let selected = picked_keys.contains(&key);
            let toggle = on_toggle.clone();
            let id = SharedString::from(format!("{id_prefix}{key}"));
            let click_name = name.clone();
            DrillRow {
                id,
                label: name.into(),
                count,
                selected,
                leading: None,
                on_click: toggle_in(model.clone(), move |f| toggle(f, &key, &click_name)),
            }
        })
        .collect()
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
    for r in &picked {
        if !runners.contains(r) {
            runners.push(r.clone());
        }
    }
    irori_core::util::sort_by(&mut runners, |a, b| {
        let ca = counts.get(a).copied().unwrap_or(0);
        let cb = counts.get(b).copied().unwrap_or(0);
        cb.cmp(&ca)
            .then_with(|| irori_ui::i18n::runner_name(a).cmp(&irori_ui::i18n::runner_name(b)))
    });
    runners
        .into_iter()
        .filter(|r| {
            matches_query(&irori_ui::i18n::runner_name(r), query_lower)
                || matches_query(r.store_name(), query_lower)
        })
        .map(|runner| {
            let m = model.clone();
            let count = counts.get(&runner).copied().unwrap_or(0);
            let leading = Some(
                irori_ui::components::runner_icon(&runner, IconName::Store)
                    .xsmall()
                    .flex_shrink_0()
                    .into_any_element(),
            );
            DrillRow {
                id: SharedString::from(format!("drill-store-{}", runner.id())),
                label: irori_ui::i18n::runner_name(&runner),
                count,
                selected: picked.contains(&runner),
                leading,
                on_click: toggle_in(m, move |f| f.toggle_store(runner.clone())),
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
            on_click: toggle_in(m, move |f| {
                if !f.smart_categories.remove(&id_owned) {
                    f.excluded_smart_categories.remove(&id_owned);
                    f.smart_categories.insert(id_owned.clone());
                }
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
    let toggle_category = |m: Entity<FilterModel>, key: CategoryFilter| {
        toggle_in(m, move |f| {
            if !f.categories.remove(&key) {
                f.excluded_categories.remove(&key);
                f.categories.insert(key.clone());
            }
        })
    };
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
        rows.push(DrillRow {
            id: SharedString::from(format!("drill-cat-{name}")),
            label: name.into(),
            count,
            selected,
            leading: Some(Icon::new(IconName::Folder).xsmall().into_any_element()),
            on_click: toggle_category(model.clone(), key),
        });
    }

    rows.extend(ext_collection_rows(f, snapshot, query_lower, model, cx));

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
        rows.push(DrillRow {
            id: "drill-cat-uncategorized".into(),
            label: uncat_label,
            count,
            selected: f.categories.contains(&CategoryFilter::Uncategorized),
            leading: Some(Icon::new(IconName::FolderOpen).xsmall().into_any_element()),
            on_click: toggle_category(model.clone(), CategoryFilter::Uncategorized),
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
    let mut counts = crate::filter::count_library_tags(snapshot);
    for &popular in POPULAR_TAGS {
        counts
            .entry(tag_key(popular))
            .or_insert_with(|| (0, popular.to_owned()));
    }
    for picked in &f.tags {
        counts
            .entry(tag_key(picked))
            .or_insert_with(|| (0, picked.clone()));
    }
    let picked_keys: HashSet<String> = f.tags.iter().map(|t| tag_key(t)).collect();
    keyed_rows(
        counts.into_iter().map(|(k, (n, name))| (k, n, name)),
        &picked_keys,
        "drill-tag-",
        query_lower,
        true,
        model,
        |f, key, name| {
            let before = f.tags.len();
            f.tags.retain(|t| tag_key(t) != key);
            if f.tags.len() == before {
                f.tags.insert(name.to_owned());
            }
        },
    )
}

pub(super) fn has_prefix_choices(cx: &App) -> bool {
    use irori_services_prefixes::PrefixServiceExt as _;
    !irori_ui::backend(cx)
        .cached_library_prefix_index()
        .choices
        .is_empty()
}

fn prefix_rows(
    f: &ViewFilter,
    query_lower: &str,
    model: &Entity<FilterModel>,
    cx: &App,
) -> Vec<DrillRow> {
    use irori_services_prefixes::PrefixServiceExt as _;
    let index = irori_ui::backend(cx).cached_library_prefix_index();
    let picked: HashSet<String> = f.prefix.iter().cloned().collect();
    keyed_rows(
        index
            .choices
            .iter()
            .map(|c| (c.key.clone(), c.game_count, c.name.clone())),
        &picked,
        "drill-prefix-",
        query_lower,
        true,
        model,
        |f, key, _| {
            if f.prefix.as_deref() == Some(key) {
                f.prefix = None;
            } else {
                f.prefix = Some(key.to_owned());
            }
        },
    )
}

/// Parameters for [`render_drilldown`].
pub(super) struct DrilldownSpec<'a> {
    pub(super) facet: Facet,
    pub(super) filter: &'a ViewFilter,
    pub(super) offered_stores: &'a [Runner],
    pub(super) query: &'a str,
    pub(super) max_h: Pixels,
}

/// Render the active facet's drill-down picker inside the Filters popover.
pub(super) fn render_drilldown(
    spec: DrilldownSpec<'_>,
    model: &Entity<FilterModel>,
    on_back: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let DrilldownSpec {
        facet,
        filter: f,
        offered_stores,
        query,
        max_h,
    } = spec;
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
        Facet::Prefix => prefix_rows(f, &query_lower, model, cx),
    };
    let exo_rows = if facet == Facet::System {
        exo_collection_rows(f, &snapshot, &query_lower, model)
    } else {
        Vec::new()
    };

    let (c, theme) = (UiColors::of(cx), cx.theme());
    let (primary_fg, hover_bg) = (theme.primary_foreground, irori_ui::surface::hover_wash(cx));
    let (active_fg, row_bg) = (active_accent(cx), c.secondary.opacity(0.42));
    let (mono, count_active, clear_model) = (
        theme.mono_font_family.clone(),
        facet.active_count(f),
        model.clone(),
    );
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
                .text_color(c.muted)
                .hover(move |s| s.text_color(c.fg))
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
        segmented_bar(
            ranges.into_iter().map(|(win, id, label)| {
                let m = model.clone();
                Segment::new(id, label, f.released == win, move |cx| {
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

    let render_row = |row: DrillRow| -> AnyElement {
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
                el.bg(c.primary)
                    .border_color(c.primary)
                    .text_color(primary_fg)
                    .child(Icon::new(IconName::Check).xsmall())
            })
            .when(!selected, |el| el.border_color(c.hairline));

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
                el.bg(c.primary.opacity(0.14))
                    .border_color(c.primary.opacity(0.6))
                    .text_color(active_fg)
                    .font_semibold()
            })
            .when(!selected, |el| {
                el.bg(row_bg)
                    .border_color(c.hairline)
                    .text_color(c.fg)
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
                        c.muted.opacity(0.45)
                    } else {
                        c.muted
                    })
                    .child(row.count.to_string()),
            )
            .on_click(move |_, window, cx| on_click(window, cx))
            .into_any_element()
    };

    let mut list_items: Vec<AnyElement> = rows.into_iter().map(&render_row).collect();
    if !exo_rows.is_empty() {
        if !list_items.is_empty() {
            list_items.push(
                div()
                    .pt_1()
                    .child(irori_ui::surface::hairline(cx))
                    .into_any_element(),
            );
        }
        list_items.push(
            div()
                .px_1()
                .pt_1()
                .text_xs()
                .font_semibold()
                .text_color(c.muted)
                .child(t("library.filters.section.exo_collections"))
                .into_any_element(),
        );
        list_items.extend(exo_rows.into_iter().map(&render_row));
    }

    v_flex()
        .id("library-filters-drilldown")
        .debug_selector(|| "library-filters-drilldown".into())
        .w_full()
        .min_w_0()
        .gap_2()
        .child(header)
        .children(year_ranges)
        .child(scroll_box(
            max_h,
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
                            .text_color(c.muted)
                            .child(t_args("library.filters.no_values", &[("query", query)])),
                    )
                })
                .children(list_items)
                .into_any_element(),
        ))
        .into_any_element()
}

pub(super) struct FacetPresence {
    pub has_stores: bool,
    pub has_collections: bool,
    pub has_devs: bool,
    pub has_years: bool,
    pub has_systems: bool,
}

pub(super) fn facet_specs(
    f: &ViewFilter,
    p: FacetPresence,
    cx: &App,
) -> [(bool, &'static str, Facet, IconName, Hsla); 7] {
    let theme = cx.theme();
    let has_prefixes = has_prefix_choices(cx);
    [
        (
            p.has_stores || !f.selected_stores().is_empty(),
            "filter-facet-store",
            Facet::Store,
            IconName::Store,
            theme.info,
        ),
        (
            p.has_collections,
            "filter-facet-collection",
            Facet::Collection,
            IconName::FolderOpen,
            theme.chart_5,
        ),
        // Tags is always offered with the full library + POPULAR_TAGS catalog.
        (
            true,
            "filter-facet-tags",
            Facet::Tags,
            IconName::Tags,
            theme.success,
        ),
        (
            p.has_devs || !f.developers.is_empty(),
            "filter-facet-developer",
            Facet::Developer,
            IconName::Building2,
            theme.warning,
        ),
        (
            p.has_years || f.released != ReleaseWindow::Any || !f.release_years.is_empty(),
            "filter-facet-year",
            Facet::ReleaseYear,
            IconName::CalendarDays,
            theme.info,
        ),
        (
            p.has_systems || !f.systems.is_empty() || !f.exo_collections.is_empty(),
            "filter-facet-system",
            Facet::System,
            IconName::Cpu,
            theme.chart_5,
        ),
        (
            has_prefixes || f.prefix.is_some(),
            "filter-facet-prefix",
            Facet::Prefix,
            IconName::Wine,
            theme.primary,
        ),
    ]
}

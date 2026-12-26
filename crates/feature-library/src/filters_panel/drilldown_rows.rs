//! Row builders for developer, release-year, system, and conditional eXo facets
//! inside the Filters popover drill-down.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{App, Entity, IntoElement as _, SharedString, Styled as _};
use irori_services::LibrarySnapshot;
use irori_services::search::tag_key;

use super::FilterModel;
use super::drilldown::{DrillRow, keyed_rows, matches_query, toggle_in};
use crate::filter::{self, Company, ReleaseWindow, ViewFilter};

pub(super) fn developer_rows(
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
        if !key.is_empty() {
            counts.entry(key).or_insert_with(|| (0, dev.to_owned())).0 += 1;
        }
    }
    for picked in &f.developers {
        counts
            .entry(filter::company_key(picked))
            .or_insert_with(|| (0, picked.clone()));
    }
    let picked_keys: HashSet<String> = f
        .developers
        .iter()
        .map(|d| filter::company_key(d))
        .collect();
    keyed_rows(
        counts.into_iter().map(|(k, (n, name))| (k, n, name)),
        &picked_keys,
        "drill-dev-",
        query_lower,
        true,
        model,
        |f, key, name| {
            let before = f.developers.len();
            f.developers.retain(|d| filter::company_key(d) != key);
            if f.developers.len() == before {
                f.developers.insert(name.to_owned());
            }
        },
    )
}

pub(super) fn release_year_rows(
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
        .map(|(year, count)| DrillRow {
            id: SharedString::from(format!("drill-year-{year}")),
            label: year.to_string().into(),
            count,
            selected: f.release_years.contains(&year),
            leading: None,
            on_click: toggle_in(model.clone(), move |f| {
                if !f.release_years.remove(&year) {
                    f.released = ReleaseWindow::Any;
                    f.release_years.insert(year);
                }
            }),
        })
        .collect()
}

pub(super) fn system_rows(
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
    let picked_keys: HashSet<String> = f.systems.iter().cloned().collect();
    keyed_rows(
        counts.into_iter().map(|(id, n)| {
            let label = irori_engines::systems::get(&id).map_or(id.clone(), |s| s.short.clone());
            (id, n, label)
        }),
        &picked_keys,
        "drill-system-",
        query_lower,
        false,
        model,
        |f, id, _| {
            if !f.systems.remove(id) {
                f.systems.insert(id.to_owned());
            }
        },
    )
}

pub(super) fn exo_collection_rows(
    f: &ViewFilter,
    snapshot: &LibrarySnapshot,
    query_lower: &str,
    model: &Entity<FilterModel>,
) -> Vec<DrillRow> {
    let mut counts: HashMap<String, usize> = filter::present_exo_collections(snapshot)
        .into_iter()
        .collect();
    for picked in &f.exo_collections {
        counts.entry(picked.clone()).or_insert(0);
    }
    let picked_keys: HashSet<String> = f.exo_collections.iter().map(|c| tag_key(c)).collect();
    keyed_rows(
        counts
            .into_iter()
            .map(|(name, n)| (tag_key(&name), n, name)),
        &picked_keys,
        "drill-exo-",
        query_lower,
        false,
        model,
        |f, _, name| {
            let before = f.exo_collections.len();
            f.exo_collections.retain(|c| !c.eq_ignore_ascii_case(name));
            if f.exo_collections.len() == before {
                f.exo_collections.insert(name.to_owned());
            }
        },
    )
}

pub(super) fn ext_collection_rows(
    f: &ViewFilter,
    snapshot: &LibrarySnapshot,
    query_lower: &str,
    model: &Entity<FilterModel>,
    cx: &App,
) -> Vec<DrillRow> {
    let ext_cols = crate::ext_collections::current(cx);
    let mut ext_entries: Vec<_> = ext_cols.iter().collect();
    irori_core::util::sort_by(&mut ext_entries, |a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    let mut rows = Vec::new();
    for col in ext_entries {
        if !matches_query(&col.name, query_lower) {
            continue;
        }
        let count = snapshot
            .games
            .iter()
            .filter(|g| col.game_keys.contains(&g.id().key()))
            .count();
        let key_owned = col.key.clone();
        rows.push(DrillRow {
            id: SharedString::from(format!("drill-ext-col-{}", col.key)),
            label: col.name.clone().into(),
            count,
            selected: f.ext_collections.contains(&col.key),
            leading: Some(
                Icon::new(IconName::Puzzle)
                    .xsmall()
                    .flex_shrink_0()
                    .into_any_element(),
            ),
            on_click: toggle_in(model.clone(), move |f| {
                if !f.ext_collections.remove(&key_owned) {
                    f.ext_collections.insert(key_owned.clone());
                }
            }),
        });
    }
    rows
}

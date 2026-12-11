//! Row builders for developer, release-year, system, and conditional eXo facets
//! inside the Filters popover drill-down.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui_kit::{Entity, SharedString};
use irori_services::LibrarySnapshot;
use irori_services::search::tag_key;

use super::FilterModel;
use super::drilldown::{DrillRow, matches_query, toggle_in};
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
    let mut items: Vec<(String, usize)> = counts
        .into_iter()
        .filter(|(label, _)| matches_query(label, query_lower))
        .collect();
    irori_core::util::sort_by(&mut items, |a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    items
        .into_iter()
        .map(|(name, count)| {
            let selected = f
                .exo_collections
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&name));
            let m = model.clone();
            let slug = tag_key(&name);
            let name_for_click = name.clone();
            DrillRow {
                id: SharedString::from(format!("drill-exo-{slug}")),
                label: name.into(),
                count,
                selected,
                leading: None,
                on_click: toggle_in(m, move |f| {
                    let before = f.exo_collections.len();
                    f.exo_collections
                        .retain(|c| !c.eq_ignore_ascii_case(&name_for_click));
                    if f.exo_collections.len() == before {
                        f.exo_collections.insert(name_for_click.clone());
                    }
                }),
            }
        })
        .collect()
}

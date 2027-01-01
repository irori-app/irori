//! Library-filter helpers for `collection.filter` extension collections,
//! backed by `irori-extensions-ui` via [`irori_ui::hooks::addons`].

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::{App, Entity};
use irori_core::GameInfo;
use irori_services::{CategoryIndex, LibrarySnapshot, UserData};
pub use irori_ui::ext_collections::{ExtCollection, ExtCollectionsState};

use crate::chips::{FilterChip, FilterChipKind};
use crate::filter::ViewFilter;

pub(crate) fn retain_collections_and_query_terms(
    games: &mut Vec<Arc<GameInfo>>,
    filter: &ViewFilter,
    library: &LibrarySnapshot,
    user: &UserData,
    categories: &CategoryIndex,
    ext_collections: &[ExtCollection],
) {
    let known = |id: &&String| user.smart_categories.contains_key(*id);
    let smart: Vec<_> = filter.smart_categories.iter().filter(known).collect();
    let solo = filter.ext_collections.len() == 1
        && filter.categories.is_empty()
        && filter.smart_categories.is_empty();
    let (active_ext, order) = ExtCollection::selection(
        ext_collections
            .iter()
            .filter(|c| filter.ext_collections.contains(&c.key)),
        solo,
    );
    if !filter.categories.is_empty() || !smart.is_empty() || !active_ext.is_empty() {
        games.retain(|g| {
            let (id, key) = (g.id(), g.key_str());
            crate::filter::in_categories(&filter.categories, user, key.as_str())
                || smart.iter().any(|s| categories.contains(s, &id))
                || active_ext
                    .iter()
                    .any(|c| c.game_keys.contains(key.as_str()))
        });
    }
    if let Some(col) = order {
        games.sort_by_cached_key(|g| col.rank(g.key_str().as_str()));
    }
    let left_out: Vec<_> = filter
        .excluded_smart_categories
        .iter()
        .filter(known)
        .collect();
    if !filter.excluded_categories.is_empty() || !left_out.is_empty() {
        games.retain(|g| {
            let id = g.id();
            !crate::filter::in_categories(&filter.excluded_categories, user, &id.key())
                && !left_out.iter().any(|s| categories.contains(s, &id))
        });
    }
    let parsed = irori_services::search::ParsedQuery::new(&filter.query);
    let terms = parsed.smart_ids(user);
    if !terms.is_empty() {
        games.retain(|g| {
            let id = g.id();
            terms
                .iter()
                .all(|any| any.iter().any(|s| categories.contains(s, &id)))
        });
    }
    let (col_terms, exc_col_terms) = (
        parsed.collection_targets(user),
        parsed.excluded_collection_targets(user),
    );
    if !col_terms.is_empty() || !exc_col_terms.is_empty() {
        games.retain(|g| {
            let id = g.id();
            let keys = match library.copies_of(&id) {
                [] => std::slice::from_ref(&id),
                copies => copies,
            };
            let hit = |(smart_ids, manual): &(Vec<String>, Vec<String>)| {
                smart_ids.iter().any(|s| categories.contains(s, &id))
                    || manual.iter().any(|name| {
                        user.categories
                            .get(name)
                            .is_some_and(|set| keys.iter().any(|k| set.contains(&k.key())))
                    })
            };
            col_terms.iter().all(hit) && !exc_col_terms.iter().any(hit)
        });
    }
}

pub(crate) fn append_ext_collection_chip(
    chips: &mut Vec<FilterChip>,
    filter: &ViewFilter,
    user: &UserData,
    ext: &[ExtCollection],
) {
    if filter.ext_collections.is_empty() {
        return;
    }
    let names = category_names_with_ext(filter, user, ext);
    let (key, arg) = match names.len() {
        0 => return,
        1 => ("library.filter.describe.category", "name"),
        _ => ("library.filter.describe.categories", "names"),
    };
    let heading = heading_from_names(&names);
    let label = irori_ui::i18n::t_args(key, &[(arg, &heading)]).to_string();
    if let Some(existing) = chips
        .iter_mut()
        .find(|c| c.kind == FilterChipKind::Categories)
    {
        existing.label = label;
    } else {
        chips.push(FilterChip {
            kind: FilterChipKind::Categories,
            label,
        });
    }
}

pub(crate) fn toolbar_filter_chips(
    filter: &ViewFilter,
    active_tab: Option<&crate::views::TabKey>,
    user: &UserData,
    cx: &App,
) -> Vec<FilterChip> {
    let mut chips = crate::chips::active_filter_chips(filter, active_tab, user);
    append_ext_collection_chip(&mut chips, filter, user, &current(cx));
    chips
}

pub(crate) struct ExtFilterCtx<'a> {
    pub stores: &'a [irori_core::Runner],
    pub library: &'a LibrarySnapshot,
    pub user: &'a UserData,
    pub categories: &'a CategoryIndex,
    pub updates: &'a HashSet<irori_core::GameId>,
    pub missing: &'a HashSet<irori_core::GameId>,
    pub achievements: &'a irori_services::AchievementIndex,
    pub prefixes: Option<&'a irori_services_prefixes::LibraryPrefixIndex>,
    pub ext_collections: &'a [ExtCollection],
}

pub(crate) fn category_names_with_ext(
    filter: &ViewFilter,
    user: &UserData,
    ext: &[ExtCollection],
) -> Vec<String> {
    let mut names = filter.category_names(user);
    names.extend(
        ext.iter()
            .filter(|c| filter.ext_collections.contains(&c.key))
            .map(|c| c.name.clone()),
    );
    names
}

pub(crate) fn category_heading_with_ext(
    filter: &ViewFilter,
    user: &UserData,
    ext: &[ExtCollection],
) -> String {
    heading_from_names(&category_names_with_ext(filter, user, ext))
}
fn heading_from_names(names: &[String]) -> String {
    match names.len() {
        0 => String::new(),
        1..=3 => names.join(&irori_ui::i18n::t("library.filter.list_separator")),
        n => irori_ui::i18n::t_args(
            "library.filter.category_count",
            &[("count", &n.to_string())],
        )
        .to_string(),
    }
}

pub fn ensure(cx: &mut App) -> Option<Entity<ExtCollectionsState>> {
    irori_ui::hooks::addons::ensure_ext_collections(cx)
}
pub fn current_with_rev(cx: &App) -> (u64, Arc<Vec<ExtCollection>>) {
    irori_ui::hooks::addons::ext_collections_with_rev(cx)
}
pub fn current(cx: &App) -> Arc<Vec<ExtCollection>> {
    current_with_rev(cx).1
}

#[cfg(test)]
#[path = "ext_collections_tests.rs"]
mod tests;

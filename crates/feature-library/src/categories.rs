//! Categories in the library: sections per category when grouping by it,
//! and turning a saved view into a smart category. Both kinds are listed
//! together everywhere (`irori_ui::categories`); only the manual ones take
//! games by hand, the smart ones follow their rules.

use std::collections::BTreeSet;
use std::sync::Arc;

use irori_core::GameInfo;
use irori_services::{CategoryIndex, Match, Rule, SmartCategory, StoreFilter, UserData};

use crate::filter::{CategoryFilter, GroupKind, InstallFilter, StatusGroup, ViewFilter, sections};

/// Reorder `games` into category sections (stable, so the chosen order
/// holds within each): categories pinned first, then by name, the kinds
/// mixed, games in no category last. A game in several categories sits in
/// the first one's section, so the list keeps each game once.
pub fn group_by_category(
    games: &mut [Arc<GameInfo>],
    user: &UserData,
    index: &CategoryIndex,
) -> Vec<StatusGroup> {
    let order: Vec<(irori_services::CategoryRef, Arc<str>)> = user
        .categories_in_order()
        .into_iter()
        .map(|(r, name)| (r, Arc::from(name)))
        .collect();
    let first = |g: &GameInfo| {
        let id = g.id();
        order
            .iter()
            .position(|(r, _)| irori_ui::categories::contains(r, &id, user, index))
    };
    irori_core::util::sort_by_cached_key(games, |g| first(g).unwrap_or(usize::MAX));
    sections(games, |g| {
        GroupKind::Category(first(g).map(|ix| order[ix].clone()))
    })
}

/// The smart category a saved view's criteria make, named `name`, and the
/// criteria no rule can hold, left in a filter of their own (so they can be
/// described to the user). Sorting and grouping aren't criteria and stay
/// with the view.
pub fn smart_from_view(name: &str, view: &ViewFilter) -> (SmartCategory, ViewFilter) {
    let mut rules = Vec::new();
    let mut rest = ViewFilter {
        platform: view.platform,
        hidden: view.hidden,
        hide_third_party: view.hide_third_party,
        hide_unavailable: view.hide_unavailable,
        released: view.released,
        smart_categories: view.smart_categories.clone(),
        // Smart categories have no rule for who made a game.
        developers: view.developers.clone(),
        publishers: view.publishers.clone(),
        ..Default::default()
    };
    if let StoreFilter::Store(runner) = &view.store {
        rules.push(Rule::Store {
            stores: [runner.clone()].into(),
        });
    }
    match view.install {
        InstallFilter::Any => {}
        InstallFilter::Installed => rules.push(Rule::Installed { installed: true }),
        InstallFilter::NotInstalled => rules.push(Rule::Installed { installed: false }),
    }
    if view.favourites_only {
        rules.push(Rule::Favourite {});
    }
    if view.updates_only {
        rules.push(Rule::Update {});
    }
    if view.offline_only {
        rules.push(Rule::Offline {});
    }
    if view.has_achievements_only {
        rules.push(Rule::HasAchievements {});
    }
    if view.cnc_ddraw_only {
        rules.push(Rule::CncDdrawSupported {});
    }
    if !view.achievement_statuses.is_empty() {
        rules.push(Rule::AchievementStatus {
            statuses: view.achievement_statuses.clone(),
        });
    }
    // "Uncategorized" has no rule; the categories picked with it are its
    // alternatives, so none of the choice can come along without it.
    if view.categories.contains(&CategoryFilter::Uncategorized) {
        rest.categories = view.categories.clone();
    } else if !view.categories.is_empty() {
        let names: BTreeSet<String> = view
            .categories
            .iter()
            .filter_map(|c| match c {
                CategoryFilter::Named(n) => Some(n.clone()),
                CategoryFilter::Uncategorized => None,
            })
            .collect();
        rules.push(Rule::Category { names });
    }
    if !view.systems.is_empty() {
        rules.push(Rule::System {
            systems: view.systems.clone(),
        });
    }
    if !view.exo_collections.is_empty() {
        rules.push(Rule::ExoCollection {
            collections: view.exo_collections.clone(),
        });
    }
    if !view.statuses.is_empty() {
        rules.push(Rule::Status {
            statuses: view.statuses.clone(),
        });
    }
    if let Some(max_age) = view.max_age {
        rules.push(Rule::AgeRating {
            max_age,
            include_unrated: view.include_unrated,
        });
    }
    if !view.modes.is_empty() {
        rules.push(Rule::Mode {
            modes: view.modes.clone(),
        });
    }
    if !view.genres.is_empty() {
        rules.push(Rule::Genre {
            genres: view.genres.iter().cloned().collect(),
        });
    }
    if !view.tags.is_empty() {
        rules.push(Rule::Tags {
            tags: view.tags.iter().cloned().collect(),
        });
    }
    (
        SmartCategory::new(name, Match::All, rules, Vec::new()),
        rest,
    )
}

/// The library's entries in a category, for tests and counts that need
/// games rather than numbers.
#[cfg(test)]
pub fn entries_in(
    category: &irori_services::CategoryRef,
    library: &irori_services::LibrarySnapshot,
    user: &UserData,
    index: &CategoryIndex,
) -> Vec<String> {
    irori_ui::categories::games_in(category, library, user, index)
        .iter()
        .map(|g| g.title.clone())
        .collect()
}

#[cfg(test)]
mod tests;

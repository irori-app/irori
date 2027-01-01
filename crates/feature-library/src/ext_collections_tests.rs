use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::Runner;
use irori_services::{
    AchievementIndex, CategoryIndex, CategoryRef, LibrarySnapshot, UserData,
    smart_categories::{IndexKey, Match, Rule, SmartCategory},
};

use super::*;
use crate::chips::{FilterChipKind, active_filter_chips, remove_filter_chip};
use crate::filter::{FilteredGames, PrefixFilterExtras, ViewFilter, apply_with_ext, tests::game};
use irori_ui::ext_collections::ext_collection_key;

fn sample_library() -> LibrarySnapshot {
    let games = vec![
        game(Runner::Steam, "620", "Portal 2", true),
        game(Runner::Gog, "1207658924", "Hollow Knight", false),
        game(Runner::Legendary, "hades", "Hades", true),
    ];
    LibrarySnapshot::new(
        7,
        irori_services::copies::Grouped {
            entries: games,
            ..Default::default()
        },
        HashMap::new(),
    )
}

fn titles(games: &[Arc<GameInfo>]) -> Vec<&str> {
    games.iter().map(|g| g.title.as_str()).collect()
}

#[test]
fn filters_library_games_by_extension_collection_and_unions_with_categories() {
    let lib = sample_library();
    let mut user = UserData::default();
    user.categories
        .insert("Action".into(), ["legendary:hades".to_string()].into());
    user.smart_categories.insert(
        "s-inst".into(),
        SmartCategory::new(
            "Installed",
            Match::All,
            vec![Rule::Installed { installed: true }],
            vec![],
        ),
    );
    let categories = CategoryIndex::build(
        IndexKey::default(),
        &lib,
        &user,
        &irori_services::smart_categories::Inputs::default(),
        &chrono::Local,
    );
    let ext_cols = vec![
        ExtCollection::new(
            "ext.puzzles",
            "short-puzzles",
            "Short Puzzles",
            ["steam:620".to_string()],
        ),
        ExtCollection::new("ext.empty", "none", "Empty List", Vec::<String>::new()),
    ];
    let none = HashSet::new();
    let ach = AchievementIndex::default();

    // Selecting only an extension collection keeps only its matched games.
    let mut f = ViewFilter::default();
    f.ext_collections
        .insert(ext_collection_key("ext.puzzles", "short-puzzles"));
    let shown = apply_with_ext(
        &f,
        &ExtFilterCtx {
            stores: &[],
            library: &lib,
            user: &user,
            categories: &categories,
            updates: &none,
            missing: &none,
            achievements: &ach,
            prefixes: None,
            ext_collections: &ext_cols,
        },
    );
    assert_eq!(titles(&shown), ["Portal 2"]);

    // Union with a manual category keeps games in either collection.
    f.toggle(&CategoryRef::Manual("Action".into()));
    let shown = apply_with_ext(
        &f,
        &ExtFilterCtx {
            stores: &[],
            library: &lib,
            user: &user,
            categories: &categories,
            updates: &none,
            missing: &none,
            achievements: &ach,
            prefixes: None,
            ext_collections: &ext_cols,
        },
    );
    assert_eq!(titles(&shown), ["Portal 2", "Hades"]);

    // Selecting an explicitly empty extension collection yields 0 games.
    let mut empty_f = ViewFilter::default();
    empty_f
        .ext_collections
        .insert(ext_collection_key("ext.empty", "none"));
    let shown = apply_with_ext(
        &empty_f,
        &ExtFilterCtx {
            stores: &[],
            library: &lib,
            user: &user,
            categories: &categories,
            updates: &none,
            missing: &none,
            achievements: &ach,
            prefixes: None,
            ext_collections: &ext_cols,
        },
    );
    assert!(shown.is_empty());
}

#[test]
fn skips_filtering_when_extension_collections_empty_or_suppressed() {
    let lib = sample_library();
    let user = UserData::default();
    let categories = CategoryIndex::default();
    let none = HashSet::new();
    let ach = AchievementIndex::default();

    // Stale selection when extension is disabled/suppressed (empty cache) leaves library intact.
    let mut f = ViewFilter::default();
    f.ext_collections
        .insert(ext_collection_key("ext.disabled", "backlog"));
    let shown = apply_with_ext(
        &f,
        &ExtFilterCtx {
            stores: &[],
            library: &lib,
            user: &user,
            categories: &categories,
            updates: &none,
            missing: &none,
            achievements: &ach,
            prefixes: None,
            ext_collections: &[],
        },
    );
    assert_eq!(shown.len(), 3);
}

#[test]
fn filtered_games_cache_invalidates_on_extension_collection_revision() {
    let lib = sample_library();
    let user = Arc::new(UserData::default());
    let categories = Arc::new(CategoryIndex::default());
    let none = Arc::new(HashSet::new());
    let ach = Arc::new(AchievementIndex::default());
    let extras = || PrefixFilterExtras {
        updates: &none,
        missing: &none,
        achievements: &ach,
        prefixes: None,
    };

    let mut f = ViewFilter::default();
    f.ext_collections
        .insert(ext_collection_key("ext.dynamic", "picked"));

    let mut cache = FilteredGames::default();
    let first = Arc::new(vec![ExtCollection::new(
        "ext.dynamic",
        "picked",
        "Picked",
        ["steam:620".to_string()],
    )]);
    cache.set_ext_collections(1, first);
    let shown = cache.get_in_with_prefixes(&f, &[], &lib, &user, &categories, extras());
    assert_eq!(titles(&shown), ["Portal 2"]);
    assert_eq!(cache.recomputes(), 1);

    // Same revision hits cache.
    let _ = cache.get_in_with_prefixes(&f, &[], &lib, &user, &categories, extras());
    assert_eq!(cache.recomputes(), 1);

    // New revision recomputes with updated membership.
    let second = Arc::new(vec![ExtCollection::new(
        "ext.dynamic",
        "picked",
        "Picked",
        ["gog:1207658924".to_string()],
    )]);
    cache.set_ext_collections(2, second);
    let shown = cache.get_in_with_prefixes(&f, &[], &lib, &user, &categories, extras());
    assert_eq!(titles(&shown), ["Hollow Knight"]);
    assert_eq!(cache.recomputes(), 2);
}

#[test]
fn view_filter_and_chips_handle_extension_collections() {
    crate::i18n::register();
    let user = UserData::default();
    let ext_cols = vec![ExtCollection::new(
        "ext.puzzles",
        "short",
        "Short Puzzles",
        ["steam:620".to_string()],
    )];

    // Default omits `ext_collections` from JSON.
    let default_json = serde_json::to_value(ViewFilter::default()).unwrap();
    assert!(default_json.get("ext_collections").is_none());

    let mut f = ViewFilter::default();
    f.ext_collections
        .insert(ext_collection_key("ext.puzzles", "short"));
    assert!(f.has_categories());
    assert_eq!(f.active_count(), 1);

    let encoded = serde_json::to_value(&f).unwrap();
    let decoded: ViewFilter = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded.ext_collections, f.ext_collections);

    let mut chips = active_filter_chips(&f, None, &user);
    append_ext_collection_chip(&mut chips, &f, &user, &ext_cols);
    assert_eq!(chips.len(), 1);
    assert_eq!(chips[0].kind, FilterChipKind::Categories);
    assert!(chips[0].label.contains("Short Puzzles"));

    remove_filter_chip(&mut f, FilterChipKind::Categories);
    assert!(f.ext_collections.is_empty());
    assert!(!f.has_categories());
}

#[test]
fn ranked_collection_reorders_only_while_selected() {
    let library = sample_library();
    let user = UserData::default();
    let categories = CategoryIndex::build(
        IndexKey::default(),
        &library,
        &user,
        &irori_services::smart_categories::Inputs::default(),
        &chrono::Local,
    );
    let mut preset = ExtCollection::new(
        "test.ranked",
        "games",
        "Played",
        ["legendary:hades".to_owned(), "steam:620".to_owned()],
    );
    preset.ranks = [
        ("steam:620".to_owned(), 0),
        ("legendary:hades".to_owned(), 1),
    ]
    .into();
    let key = preset.key.clone();
    let columns = [preset];
    let empty = HashSet::new();
    let achievements = AchievementIndex::default();
    let ctx = ExtFilterCtx {
        stores: &[],
        library: &library,
        user: &user,
        categories: &categories,
        updates: &empty,
        missing: &empty,
        achievements: &achievements,
        prefixes: None,
        ext_collections: &columns,
    };
    let mut f = ViewFilter::default();
    let before = apply_with_ext(&f, &ctx);
    f.ext_collections.insert(key.clone());
    assert_eq!(titles(&apply_with_ext(&f, &ctx)), ["Portal 2", "Hades"]);
    f.ext_collections.remove(&key);
    assert_eq!(titles(&apply_with_ext(&f, &ctx)), titles(&before));
}

#[test]
fn standalone_extension_orders_do_not_filter_or_override_each_other() {
    let lib = sample_library();
    let mut user = UserData::default();
    user.categories
        .insert("Action".into(), ["legendary:hades".to_owned()].into());
    let categories = CategoryIndex::build(
        IndexKey::default(),
        &lib,
        &user,
        &irori_services::smart_categories::Inputs::default(),
        &chrono::Local,
    );
    let mut ordering = ExtCollection::new("ext.sort", "priority", "Priority", ["steam:620".into()]);
    ordering.sort_only = true;
    ordering.ranks.insert("steam:620".to_owned(), 0);
    let mut other = ExtCollection::new("ext.other", "order", "Other", ["legendary:hades".into()]);
    other.sort_only = true;
    other.ranks.insert("legendary:hades".into(), 0);
    let mut f = ViewFilter::default();
    let order_key = ordering.key.clone();
    let other_key = other.key.clone();
    let cols = [ordering, other];
    let sorted = |f: &ViewFilter| {
        let mut games = vec![
            game(Runner::Legendary, "hades", "Hades", true),
            game(Runner::Gog, "1207658924", "Hollow Knight", false),
            game(Runner::Steam, "620", "Portal 2", true),
        ];
        retain_collections_and_query_terms(&mut games, f, &lib, &user, &categories, &cols);
        games
    };
    f.ext_collections.insert(order_key);
    assert_eq!(titles(&sorted(&f)), ["Portal 2", "Hades", "Hollow Knight"]);
    f.ext_collections.insert(other_key);
    assert_eq!(titles(&sorted(&f)), ["Hades", "Hollow Knight", "Portal 2"]);
    f.categories
        .insert(crate::filter::CategoryFilter::Named("Action".into()));
    assert_eq!(titles(&sorted(&f)), ["Hades"]);
}

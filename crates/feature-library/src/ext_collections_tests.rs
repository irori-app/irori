use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use irori_core::{Paths, Runner};
use irori_services::{
    AchievementIndex, CategoryIndex, CategoryRef, LibrarySnapshot, UserData,
    smart_categories::{IndexKey, Match, Rule, SmartCategory},
};

use super::*;
use crate::chips::{FilterChipKind, active_filter_chips, remove_filter_chip};
use crate::filter::{FilteredGames, PrefixFilterExtras, ViewFilter, apply_with_ext, tests::game};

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
fn evaluate_extension_collections_skips_with_zero_spawns_when_empty_or_suppressed() {
    static TEST_ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    let root = TEST_ROOT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("irori-ext-colls-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    });
    let _ = Paths::init(Paths::under(root));

    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let lib = sample_library();
    let user = UserData::default();

    // No extensions registered -> not eligible and zero worker spawns.
    assert!(!has_eligible_extensions(&backend));
    let out = futures::executor::block_on(evaluate_extension_collections(&backend, &lib, &user));
    assert!(out.is_empty());
    assert_eq!(backend.ext_host.active_worker_count(), 0);

    // Suppressed -> not eligible and zero worker spawns.
    backend.ext_host.set_suppressed(true);
    assert!(!has_eligible_extensions(&backend));
    let out = futures::executor::block_on(evaluate_extension_collections(&backend, &lib, &user));
    assert!(out.is_empty());
    assert_eq!(backend.ext_host.active_worker_count(), 0);
}

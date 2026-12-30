//! Synthetic 5,000-game library scale contract and v1.6.8 collections corpus round-trip.
//!
//! Guarantees that copy grouping, `LibrarySnapshot` construction, search index
//! building, text search, filtering, and sorting stay well inside deterministic
//! budgets as user libraries scale to 5,000+ titles.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use irori_core::{GameInfo, InstallPlatform, Runner};
use irori_core_io::json_store;
use irori_services::copies;
use irori_services::userdata::UserData;
use irori_services::{LibraryFilter, LibrarySnapshot, LibrarySort, StoreFilter};

const SCALE_GAME_COUNT: usize = 5_000;
/// Generous ceiling even on unoptimized debug/CI runners (catches O(N^2) regressions).
const MAX_SCALE_BUDGET: Duration = Duration::from_secs(10);

fn build_synthetic_games(count: usize) -> Vec<Arc<GameInfo>> {
    let runners = [
        Runner::Legendary,
        Runner::Gog,
        Runner::Steam,
        Runner::Nile,
        Runner::Itch,
    ];
    let genre_pool = [
        "Action",
        "RPG",
        "Indie",
        "Strategy",
        "Platformer",
        "Adventure",
        "Metroidvania",
        "Simulation",
    ];
    let mut games = Vec::with_capacity(count);
    for i in 0..count {
        let runner = runners[i % runners.len()].clone();
        // Make 10% of games cross-store duplicates so copy grouping does real work.
        let title = if (i % 10 == 0 && i + 1 < count) || i % 10 == 1 {
            format!("Cross Store Chronicles {:04}", i / 10)
        } else {
            format!("Synthetic Odyssey #{i:04} Edition")
        };
        let mut g = GameInfo {
            runner: Some(runner),
            app_name: format!("app-{i:05}"),
            title,
            developer: Some(format!("Studio {:02}", i % 40)),
            publisher: Some(format!("Publisher {:02}", i % 20)),
            is_installed: i % 4 == 0,
            installable: true,
            can_run_offline: i % 3 == 0,
            platforms: vec![InstallPlatform::Windows, InstallPlatform::Linux],
            genres: vec![
                genre_pool[i % genre_pool.len()].to_owned(),
                genre_pool[(i + 3) % genre_pool.len()].to_owned(),
            ],
            release_date: Some(format!("{:04}-06-15", 2000 + (i % 26))),
            ..GameInfo::default()
        };
        g.sort_title = g.title.to_lowercase();
        games.push(Arc::new(g));
    }
    games
}

#[test]
fn synthetic_5000_game_library_grouping_search_and_filter_stay_fast() {
    let start = Instant::now();
    let games = build_synthetic_games(SCALE_GAME_COUNT);

    let mut user = UserData::default();
    let mut deck_cat = BTreeSet::new();
    for g in games.iter().take(500) {
        deck_cat.insert(g.key_str().to_string());
    }
    user.categories.insert("Deck Verified".into(), deck_cat);
    for g in games.iter().step_by(25) {
        user.favourites.insert(g.key_str().to_string());
    }

    let priority = [
        Runner::Steam,
        Runner::Gog,
        Runner::Legendary,
        Runner::Nile,
        Runner::Itch,
    ];
    let grouped = copies::group(games, &user, true, &priority);
    assert!(
        !grouped.groups.is_empty(),
        "expected cross-store duplicates to be grouped"
    );
    assert!(
        grouped.entries.len() < SCALE_GAME_COUNT,
        "grouped entries should be fewer than raw copies"
    );
    assert_eq!(
        grouped.entries.len() + grouped.others.len(),
        SCALE_GAME_COUNT
    );

    let snapshot = LibrarySnapshot::new(1, grouped, HashMap::new());
    let updates = HashSet::new();

    // 1. Build search index and run text search.
    let search_filter = LibraryFilter {
        query: "Synthetic Odyssey #4202".into(),
        sort: LibrarySort::Title,
        ..LibraryFilter::default()
    };
    let search_hits = search_filter.apply(&snapshot, &user, &updates);
    assert!(
        search_hits
            .iter()
            .any(|g| g.title == "Synthetic Odyssey #4202 Edition"),
        "expected exact title match in search results"
    );
    assert!(
        search_hits.len() < 100,
        "expected narrow search result set, got {}",
        search_hits.len()
    );

    // 2. Store + installed + release-date sort filter.
    let store_filter = LibraryFilter {
        store: StoreFilter::Store(Runner::Gog),
        installed_only: true,
        sort: LibrarySort::ReleaseDate,
        descending: true,
        ..LibraryFilter::default()
    };
    let store_hits = store_filter.apply(&snapshot, &user, &updates);
    assert!(!store_hits.is_empty());
    assert!(store_hits.iter().all(|g| g.is_installed));

    // 3. Category + favourites filter.
    let cat_filter = LibraryFilter {
        category: Some("Deck Verified".into()),
        favourites_only: true,
        sort: LibrarySort::InstalledFirst,
        ..LibraryFilter::default()
    };
    let cat_hits = cat_filter.apply(&snapshot, &user, &updates);
    assert!(!cat_hits.is_empty());

    let elapsed = start.elapsed();
    assert!(
        elapsed < MAX_SCALE_BUDGET,
        "5,000-game scale pass took {:?} (budget {:?})",
        elapsed,
        MAX_SCALE_BUDGET
    );
}

#[test]
fn v1_6_8_collections_corpus_round_trips_into_user_data() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/compat_corpus/v1_6_8/collections.json");
    let loaded: UserData = json_store::read(&path)
        .expect("read v1_6_8 collections.json")
        .expect("v1_6_8 collections.json exists");

    assert!(loaded.favourites.contains("legendary:sugar-123"));
    assert!(loaded.hidden.contains("sideload:local-retro-01"));
    assert_eq!(loaded.recent.len(), 2);
    assert_eq!(
        loaded.categories.get("Deck Verified").map(BTreeSet::len),
        Some(2)
    );
    assert_eq!(
        loaded
            .playtime
            .get("legendary:sugar-123")
            .map(|p| p.total_minutes),
        Some(420)
    );
    assert_eq!(loaded.backlog_goals.get(&2026).copied(), Some(12));
    assert_eq!(loaded.ratings.get("legendary:sugar-123").copied(), Some(5));

    let tmp = tempfile::tempdir().expect("tempdir");
    let saved = tmp.path().join("collections.json");
    json_store::write(&saved, &loaded).expect("write collections");
    let reloaded: UserData = json_store::read(&saved)
        .expect("reload collections")
        .expect("saved collections exists");
    assert_eq!(loaded.favourites, reloaded.favourites);
    assert_eq!(loaded.hidden, reloaded.hidden);
    assert_eq!(loaded.categories, reloaded.categories);
    assert_eq!(loaded.backlog_goals, reloaded.backlog_goals);
    assert_eq!(loaded.ratings, reloaded.ratings);
}

#[test]
fn v1_7_1_collections_corpus_round_trips_into_user_data() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/compat_corpus/v1_7_1/collections.json");
    let loaded: UserData = json_store::read(&path)
        .expect("read v1_7_1 collections.json")
        .expect("v1_7_1 collections.json exists");

    assert!(loaded.favourites.contains("emulation:snes:chrono-trigger"));
    assert!(loaded.hidden.contains("battlenet:osi"));
    assert_eq!(
        loaded.categories.get("Physical Media").map(BTreeSet::len),
        Some(1)
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let saved = tmp.path().join("collections.json");
    json_store::write(&saved, &loaded).expect("write collections");
    let reloaded: UserData = json_store::read(&saved)
        .expect("reload collections")
        .expect("saved collections exists");
    assert_eq!(loaded.favourites, reloaded.favourites);
    assert_eq!(loaded.hidden, reloaded.hidden);
    assert_eq!(loaded.categories, reloaded.categories);
}

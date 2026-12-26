#![expect(clippy::expect_used, reason = "benchmark fixture setup")]

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use chrono::{FixedOffset, NaiveDate};
use criterion::{BenchmarkId, Criterion, black_box, criterion_group, criterion_main};
use irori_core::{GameInfo, GameMode, Runner};
use irori_services::copies;
use irori_services::search::{Query, SearchIndex};
use irori_services::smart_categories::{
    CategoryIndex, IndexKey, Inputs, Match, Rule, SmartCategory,
};
use irori_services::{LibrarySnapshot, UserData};

const ADJECTIVES: [&str; 10] = [
    "Shadow",
    "Eternal",
    "Hollow",
    "Crimson",
    "Iron",
    "Astral",
    "Silent",
    "Golden",
    "Shattered",
    "Cinder",
];
const NOUNS: [&str; 10] = [
    "Odyssey",
    "Chronicles",
    "Vanguard",
    "Reckoning",
    "Frontier",
    "Labyrinth",
    "Horizon",
    "Sanctuary",
    "Protocol",
    "Dominion",
];
const STUDIOS: [&str; 6] = [
    "Supergiant Games",
    "CD Projekt Red",
    "FromSoftware",
    "Larian Studios",
    "Team Cherry",
    "Remedy Entertainment",
];
const TAGS: [&str; 8] = [
    "RPG",
    "Action",
    "Roguelike",
    "Co-op",
    "Story Rich",
    "Indie",
    "Strategy",
    "Controller",
];

fn synthetic_games(count: usize) -> Vec<Arc<GameInfo>> {
    let runners = [
        Runner::Steam,
        Runner::Gog,
        Runner::Legendary,
        Runner::Nile,
        Runner::Itch,
    ];
    (0..count)
        .map(|i| {
            let runner = runners[i % runners.len()].clone();
            let title = format!(
                "{} {} {}",
                ADJECTIVES[i % ADJECTIVES.len()],
                NOUNS[(i / 10) % NOUNS.len()],
                (i / 100) + 1
            );
            let mut info = GameInfo {
                runner: Some(runner),
                app_name: format!("bench-{i:05}"),
                title,
                developer: Some(STUDIOS[i % STUDIOS.len()].into()),
                publisher: Some(STUDIOS[(i + 2) % STUDIOS.len()].into()),
                folder_name: Some(format!("GameFolder{i:04}Edition")),
                is_installed: i % 3 == 0,
                store_tags: vec![
                    TAGS[i % TAGS.len()].into(),
                    TAGS[(i + 3) % TAGS.len()].into(),
                ],
                game_modes: if i % 2 == 0 {
                    vec![GameMode::Single, GameMode::Coop]
                } else {
                    vec![GameMode::Single]
                },
                ..Default::default()
            };
            if i % 4 == 0 {
                info.alt_titles = vec![format!("Legacy Alias {i}")];
            }
            Arc::new(info.finalize())
        })
        .collect()
}

fn synthetic_user() -> UserData {
    let mut user = UserData::default();
    user.smart_categories.insert(
        "installed-rpg".into(),
        SmartCategory::new(
            "Installed RPGs",
            Match::All,
            vec![
                Rule::Installed { installed: true },
                Rule::Tags {
                    tags: vec!["RPG".into(), "Action".into()],
                },
            ],
            vec![],
        ),
    );
    user.smart_categories.insert(
        "coop-backlog".into(),
        SmartCategory::new(
            "Co-op Backlog",
            Match::All,
            vec![Rule::Mode {
                modes: BTreeSet::from([GameMode::Coop]),
            }],
            vec![Rule::Installed { installed: true }],
        ),
    );
    user.smart_categories.insert(
        "steam-or-gog".into(),
        SmartCategory::new(
            "Steam or GOG",
            Match::Any,
            vec![Rule::Store {
                stores: BTreeSet::from([Runner::Steam, Runner::Gog]),
            }],
            vec![],
        ),
    );
    user.smart_categories.insert(
        "indie-action".into(),
        SmartCategory::new(
            "Indie Action",
            Match::Any,
            vec![
                Rule::Tags {
                    tags: vec!["Indie".into()],
                },
                Rule::Tags {
                    tags: vec!["Roguelike".into()],
                },
            ],
            vec![],
        ),
    );
    user
}

fn bench_search_index_build(c: &mut Criterion) {
    let mut group = c.benchmark_group("search_index_build");
    for size in [300usize, 1_000usize] {
        let games = synthetic_games(size);
        group.bench_with_input(BenchmarkId::from_parameter(size), &games, |b, games| {
            b.iter(|| SearchIndex::build(black_box(games)));
        });
    }
    group.finish();
}

fn bench_search_index_score(c: &mut Criterion) {
    let games = synthetic_games(1_000);
    let index = SearchIndex::build(&games);
    let queries = [
        ("prefix", Query::new("shadow ody").expect("valid query")),
        ("developer", Query::new("supergiant").expect("valid query")),
        ("fuzzy_subseq", Query::new("shdwo").expect("valid query")),
    ];

    let mut group = c.benchmark_group("search_index_score_1000");
    for (label, query) in &queries {
        group.bench_with_input(BenchmarkId::from_parameter(label), query, |b, query| {
            b.iter(|| {
                let mut matched = 0usize;
                for (ix, game) in games.iter().enumerate() {
                    if index.score(ix, black_box(query), game).is_some() {
                        matched += 1;
                    }
                }
                black_box(matched)
            });
        });
    }
    group.finish();
}

fn bench_category_index_build(c: &mut Criterion) {
    let user = synthetic_user();
    let games = synthetic_games(1_000);
    let snapshot = LibrarySnapshot::new(1, copies::group(games, &user, true, &[]), HashMap::new());
    let inputs = Inputs::default();
    let key = IndexKey {
        revision: snapshot.revision,
        today: Some(NaiveDate::from_ymd_opt(2026, 12, 1).expect("valid date")),
        ..Default::default()
    };
    let tz = FixedOffset::east_opt(0).expect("UTC offset");

    c.bench_function("category_index_build_1000", |b| {
        b.iter(|| {
            CategoryIndex::build(
                black_box(key),
                black_box(&snapshot),
                black_box(&user),
                black_box(&inputs),
                &tz,
            )
        });
    });
}

criterion_group!(
    benches,
    bench_search_index_build,
    bench_search_index_score,
    bench_category_index_build
);
criterion_main!(benches);

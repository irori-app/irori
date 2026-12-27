use super::*;
use serde_json::json;

#[test]
fn parses_release_date_and_score() {
    let v = json!({
        "first_release_date": null,
        "game": {"first_release_date": "2022-03-24T00:00:00+0000", "aggregated_rating": 76.7143}
    });
    assert_eq!(
        parse(&v),
        Facts {
            release_date: Some("2022-03-24".into()),
            rating: Some(77),
            fetched: 0
        }
    );
    assert_eq!(
        parse(&json!({"game": {"aggregated_rating": null}})),
        Facts::default()
    );
}

#[test]
fn completes_only_missing_fields_for_epic_steam_and_linked_games() {
    let facts = FactsService {
        known: RwLock::new(HashMap::new()),
        busy: AtomicBool::new(false),
    };
    let epic = GameInfo {
        runner: Some(Runner::Legendary),
        app_name: "Fowl".into(),
        ..Default::default()
    };
    let mut steam = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "730".into(),
        ..Default::default()
    };
    steam.is_installed = true;
    let gog = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "1".into(),
        release_date: Some("2020-01-01".into()),
        rating: Some(85),
        ..Default::default()
    };
    let sideload = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "diablo".into(),
        ..Default::default()
    };
    let games = [
        Arc::new(epic.clone()),
        Arc::new(steam.clone()),
        Arc::new(gog),
        Arc::new(sideload),
    ];
    let missing = facts.missing(&games, &|g| {
        (g.runner() == Runner::Sideload).then_some(2344520)
    });
    assert_eq!(missing.len(), 3);
    // Installed Steam game is prioritized ahead of uninstalled Epic/Sideload games.
    assert_eq!(
        missing[0],
        ("steam:730".into(), "steam".into(), "730".into())
    );
    assert!(missing.contains(&("legendary:Fowl".into(), "epic".into(), "Fowl".into())));
    assert!(missing.contains(&("sideload:diablo".into(), "steam".into(), "2344520".into())));

    let now = util::unix_now();
    {
        let mut known = facts.known.write();
        for key in ["legendary:Fowl", "steam:730", "sideload:diablo"] {
            known.insert(
                key.into(),
                Facts {
                    release_date: Some("2020-01-01".into()),
                    rating: Some(80),
                    fetched: now,
                },
            );
        }
    }
    assert!(
        facts
            .missing(&games, &|g| {
                (g.runner() == Runner::Sideload).then_some(2344520)
            })
            .is_empty()
    );
    let mut g = GameInfo {
        release_date: Some("2019-05-05".into()),
        ..epic
    };
    facts.complete(&mut g);
    assert_eq!(g.release_date.as_deref(), Some("2019-05-05"));
    assert_eq!(g.rating, Some(80));
}

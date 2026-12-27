use super::*;
use irori_core::Runner;

fn steam(app: &str) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Steam),
        app_name: app.into(),
        ..Default::default()
    }
}

fn service() -> SteamTagsService {
    SteamTagsService {
        cache: RwLock::new(Cache::default()),
        busy: AtomicBool::new(false),
    }
}

#[test]
fn steam_games_get_named_tags_in_order_with_english_fallback() {
    let tags = service();
    tags.seed(
        620,
        &[2, 1, 3],
        "english",
        &[(1, "Puzzle"), (2, "Co-op"), (3, "Funny")],
    );
    tags.cache.write().names.insert(
        "german".into(),
        Names {
            names: [(1, Arc::from("Rätsel"))].into(),
            fetched: util::unix_now(),
        },
    );
    let mut game = steam("620");
    tags.complete(&mut game, "german", Some(620), 20);
    let names: Vec<&str> = game.store_tags.iter().map(Arc::as_ref).collect();
    assert_eq!(names, ["Co-op", "Rätsel", "Funny"]);

    // A game of another store gets the tags of the app it is linked to.
    let mut other = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "1".into(),
        ..Default::default()
    };
    tags.complete(&mut other, "english", None, 20);
    assert!(other.store_tags.is_empty(), "not linked");
    tags.complete(&mut other, "english", Some(620), 20);
    let other_names: Vec<&str> = other.store_tags.iter().map(Arc::as_ref).collect();
    assert_eq!(other_names, ["Co-op", "Puzzle", "Funny"]);
    // Interned tag strings share the same underlying Arc<str> allocation.
    assert!(Arc::ptr_eq(&game.store_tags[0], &other.store_tags[0]));
    assert!(Arc::ptr_eq(&game.store_tags[2], &other.store_tags[2]));
}

#[test]
fn only_apps_without_a_fresh_answer_are_asked_for() {
    let tags = service();
    tags.seed(620, &[1], "english", &[(1, "Puzzle")]);
    let now = util::unix_now();
    let apps = [620, 400, 400];
    assert_eq!(tags.missing(&apps, now), [400]);
    assert_eq!(
        tags.missing(&apps, now + APP_FRESH_FOR.as_secs()),
        [400, 620]
    );
    assert!(!tags.names_stale("english", now));
    assert!(tags.names_stale("german", now));
}

#[test]
fn games_keep_their_strongest_tags_only() {
    let ids: Vec<u32> = (1..=30).collect();
    // Without votes, the limit alone, held to 5–20.
    assert_eq!(kept(&ids, &[], 8), (1..=8).collect::<Vec<_>>());
    assert_eq!(kept(&ids, &[], 0).len(), 5);
    assert_eq!(kept(&ids, &[], 99).len(), 20);
    // With votes, tags under a quarter of the strongest's go.
    let votes = [400, 300, 100, 99, 250];
    assert_eq!(kept(&ids[..5], &votes, 20), [1, 2, 3, 5]);
    assert_eq!(kept(&ids[..5], &votes, 5), [1, 2, 3, 5]);
}

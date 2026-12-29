use super::*;
#[tokio::test]
async fn hltb_rom_never_uses_pc_review_providers() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let g = GameInfo {
        runner: Some(Runner::Emulation),
        app_name: "nds-bleach".into(),
        ..Default::default()
    };
    assert!(backend.score_sources(&g, true).is_empty());
}
#[tokio::test]
async fn grouped_progress_matches_all_and_retains_secondary_sources() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let make = |runner, app: &str| {
        Arc::new(
            GameInfo {
                runner: Some(runner),
                app_name: app.into(),
                title: "Example".into(),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let primary = make(Runner::Gog, "100");
    let copy = make(Runner::Steam, "123");
    let hidden = make(Runner::Gog, "200");
    backend.userdata.set_hidden(&hidden.id(), true);
    let library = LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            groups: vec![vec![primary.id(), copy.id()].into()],
            entries: vec![primary, hidden],
            others: vec![copy],
        },
        HashMap::new(),
    );
    let jobs = backend.score_jobs(&library, false, false, &Deadlines::new(), 100);
    assert_eq!(jobs.len(), 2);
    assert_eq!(visible_total(&jobs), 1);
    let sources = &jobs.iter().find(|job| job.visible).unwrap().sources;
    assert_eq!(
        sources
            .iter()
            .filter(|(_, src, _)| *src == Source::Wiki)
            .count(),
        1
    );
    assert!(sources.iter().any(|(_, src, _)| *src == Source::Steam(123)));
}

#[test]
fn misses_expire_and_errors_retry() {
    let end = deadline(100, &Ok(Some(ReviewScores::default())));
    assert!(!due(Some(end), 100 + 29 * 86400, false));
    assert!(due(Some(end), 100 + 30 * 86400, false));
    assert!(due(Some(end), 101, true));
    assert!(deadline(100, &Err(anyhow::anyhow!("timeout"))) < end);
    assert!(deadline(100, &Ok(None)) < end);
}
#[test]
fn all_games_and_independent_sources() {
    let mut games: Vec<_> = (0..566).collect();
    games.sort_by_key(|i| priority(*i == 565, *i == 560));
    assert_eq!(games.len(), 566);
    assert_eq!(games.first(), Some(&565));
    assert_eq!(games.get(1), Some(&560));
    let mut s = ReviewScores {
        metacritic: Some(85),
        ..Default::default()
    };
    assert!(needed(Source::Wiki, s) && needed(Source::Igdb, s));
    assert!(!needed(Source::Steam(1), s));
    s.fill_missing(ReviewScores {
        metacritic: Some(88),
        igdb: Some(80),
        opencritic: Some(82),
    });
    assert_eq!(s.metacritic, Some(85));
    assert!(!needed(Source::Wiki, s) && !needed(Source::GameDb, s));
}

#[tokio::test]
async fn manual_score_lookup_wakes_an_automatic_waiter_without_ending_game() {
    use irori_core::activity::{Origin, Publisher};
    let (writer, activity) = Publisher::new(false);
    let id = irori_core::GameId::new(irori_core::Runner::Gog, "game");
    let _game = writer.begin(&id, Origin::Recovered, None).unwrap();
    let queue = super::Queue::default();
    assert!(queue.defer_auto(false, &activity));
    let mut pass = std::pin::pin!(queue.wait_turn(&activity));
    tokio::select! {
        biased;
        () = &mut pass => panic!("automatic lookup started in a game"),
        () = std::future::ready(()) => {}
    }
    queue
        .manual
        .store(true, std::sync::atomic::Ordering::Release);
    queue.wake.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(1), pass)
        .await
        .unwrap();
    assert!(!queue.defer_auto(true, &activity));
    assert!(activity.busy());
}

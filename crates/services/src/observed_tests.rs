use super::*;

fn id(n: &str) -> GameId {
    GameId::new(Runner::Steam, n)
}
fn pid(n: u32) -> ProcessId {
    ProcessId { pid: n, started: 3 }
}

#[test]
fn read_only_matches_do_not_replace_local_games_or_grant_controls() {
    let (source, reader) = Publisher::new(false);
    let own = source.begin(&id("1"), Origin::Launch, None).unwrap();
    let mut observed = Observations::default();
    observed.apply(
        &source,
        Origin::Steam,
        vec![(id("1"), pid(1)), (id("2"), pid(2))],
    );
    let snap = reader.snapshot();
    let e = snap.get(&id("2")).unwrap();
    assert!(!e.controls() && e.playing());
    assert_eq!(snap.get(&id("1")).unwrap().generation, own.generation());
    observed.apply(
        &source,
        Origin::Steam,
        vec![(id("2"), pid(4)), (id("2"), pid(3))],
    );
    assert_eq!(
        reader.snapshot().get(&id("2")).unwrap().generation,
        e.generation
    );
    assert_eq!(
        reader.snapshot().get(&id("2")).unwrap().process,
        Some(pid(3))
    );
    observed.apply(
        &source,
        Origin::Steam,
        vec![(id("2"), pid(4)), (id("3"), pid(4))],
    );
    assert_eq!(reader.snapshot().entries().len(), 1);
    drop(observed);
    assert!(reader.busy());
    drop(own);
    assert!(!reader.busy());
}

#[tokio::test]
async fn duplicate_observation_wakes_on_release_instead_of_polling_the_owned_game() {
    let (source, activity) = Publisher::new(false);
    let game = id("owned");
    let alias = id("other-library-copy");
    let process = pid(4);
    let session = source
        .begin(&game, Origin::Recovered, Some(process))
        .unwrap();
    let mut changes = activity.subscribe();
    changes.mark_unchanged();
    let mut observed = Observations::default();
    let candidates = vec![(alias.clone(), process)];
    observed.apply(&source, Origin::Steam, candidates.clone());
    assert!(observed.0.is_empty());
    {
        let recheck = observed.recheck(&mut changes);
        tokio::pin!(recheck);
        assert!(futures::poll!(&mut recheck).is_pending());
        drop(session);
        // No clock advancement. If the process is still alive after the
        // owner disappears, the observer can pick it up right away.
        assert!(matches!(
            futures::poll!(&mut recheck),
            std::task::Poll::Ready(Ok(()))
        ));
    }
    observed.apply(&source, Origin::Steam, candidates);
    assert!(!activity.snapshot().get(&alias).unwrap().controls());
    observed.apply(&source, Origin::Steam, Vec::new());
    assert!(!activity.busy());
}

#[test]
fn recovery_is_bounded_independent_from_liveness_and_stops_when_healthy() {
    let mut r = Recovery::default();
    let mut now = tokio::time::Instant::now();
    for (pass, secs) in [
        (Pass::Discover, 15),
        (Pass::Recover, 30),
        (Pass::Recover, 60),
        (Pass::Recover, 60),
        (Pass::Signal, 15),
    ] {
        r.update(Origin::Steam, true, pass, false, now);
        now += Duration::from_secs(secs);
        r.update(
            Origin::Steam,
            true,
            Pass::Validate,
            false,
            now - Duration::from_secs(1),
        );
        assert_eq!(r.deadline, Some(now));
    }
    r.update(Origin::Steam, true, Pass::Recover, true, now);
    assert_eq!(r.deadline, Some(now + Duration::from_secs(15)));
    r.update(Origin::Steam, false, Pass::Signal, false, now);
    assert_eq!(r.deadline, None);
}

#[test]
fn windowless_recovery_is_bounded_even_with_window_signals() {
    let mut r = Recovery::default();
    let now = tokio::time::Instant::now();
    r.update(Origin::External, true, Pass::Discover, false, now);
    for pass in [Pass::Signal, Pass::Validate] {
        r.update(
            Origin::External,
            true,
            pass,
            false,
            now + Duration::from_secs(3),
        );
        assert_eq!(r.deadline, Some(now + Duration::from_secs(5)));
    }
    r.update(
        Origin::External,
        true,
        Pass::Recover,
        false,
        now + Duration::from_secs(5),
    );
    assert_eq!(r.deadline, Some(now + Duration::from_secs(10)));
    r.update(
        Origin::External,
        false,
        Pass::Recover,
        false,
        now + Duration::from_secs(10),
    );
    assert!(r.deadline.is_none());
}

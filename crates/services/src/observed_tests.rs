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

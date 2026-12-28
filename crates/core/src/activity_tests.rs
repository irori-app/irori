use super::*;
use crate::Runner;

fn game(name: &str) -> GameId {
    GameId::new(Runner::Steam, name)
}

#[test]
fn starts_before_launch_and_stale_callbacks_cannot_revive_or_replace() {
    let (source, read) = Publisher::new(false);
    let id = game("17");
    let session = source.begin(&id, Origin::Launch, None).unwrap();
    let callback = session.updater();
    let first = read.snapshot();
    assert!(first.busy());
    assert_eq!(first.get(&id).unwrap().phase, Phase::Starting);
    assert!(first.unique_target().is_none());
    callback.transition(Phase::Playing, None);
    assert_eq!(read.snapshot().unique_target(), Some(id.clone()));
    callback.transition(Phase::Handoff, None);
    assert!(read.busy());
    assert!(read.snapshot().unique_target().is_none());
    callback.transition(Phase::Playing, None);
    session.finishing();
    callback.transition(Phase::Playing, None);
    assert_eq!(read.snapshot().get(&id).unwrap().phase, Phase::Finishing);
    assert!(read.busy());
    let old = session.generation();
    drop(session);
    assert!(!read.busy());
    let new = source.begin(&id, Origin::Launch, None).unwrap();
    let before = read.snapshot();
    assert_ne!(old, new.generation());
    callback.transition(Phase::Finishing, None);
    assert_eq!(read.snapshot().revision, before.revision);
    assert_eq!(read.snapshot().get(&id).unwrap().phase, Phase::Starting);
    assert_eq!(first.get(&id).unwrap().phase, Phase::Starting);
}

#[tokio::test]
async fn adoption_external_and_finalization_share_one_gate() {
    let (source, read) = Publisher::new(true);
    let pid = ProcessId {
        pid: 91,
        started: 100,
    };
    assert!(read.busy());
    assert!(source.begin(&game("2"), Origin::Steam, Some(pid)).is_none());
    let own = source
        .begin(&game("1"), Origin::Recovered, Some(pid))
        .unwrap();
    source.recovered();
    assert!(source.begin(&game("1"), Origin::Steam, Some(pid)).is_none());
    assert!(source.begin(&game("2"), Origin::Steam, Some(pid)).is_none());
    let external = source
        .begin(
            &game("2"),
            Origin::Steam,
            Some(ProcessId {
                pid: 92,
                started: 101,
            }),
        )
        .unwrap();
    assert_eq!(read.snapshot().controlled().count(), 1);
    assert!(read.snapshot().unique_target().is_none());
    own.finishing();
    assert_eq!(read.snapshot().controlled().count(), 0);
    let mut waiter = std::pin::pin!(read.wait_idle());
    tokio::select! {
        biased;
        () = &mut waiter => panic!("must wait for both"),
        () = std::future::ready(()) => {}
    }
    drop(own);
    assert!(read.busy());
    drop(external);
    waiter.await;
    assert!(!read.busy());
}

#[test]
fn counted_action_never_grants_process_control_and_cancel_releases_immediately() {
    let (source, read) = Publisher::new(false);
    let id = game("5");
    drop(source.begin(&id, Origin::Launch, None));
    assert!(!read.busy());
    let action = source.begin(&id, Origin::CountedAction, None).unwrap();
    assert!(!read.snapshot().get(&id).unwrap().playing());
    action.updater().transition(Phase::Playing, None);
    assert!(read.snapshot().get(&id).unwrap().playing());
    assert!(read.snapshot().unique_target().is_none());
    assert!(source.begin(&id, Origin::Launch, None).is_none());
}

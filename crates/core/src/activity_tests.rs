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

#[tokio::test]
async fn prefetch_has_no_rights_after_a_whole_game_but_visible_work_survives() {
    let (source, read) = Publisher::new(false);
    let first = read.speculate().unwrap();
    let promoted = read.speculate().unwrap();
    let queued = promoted.clone();
    let session = source.begin(&game("1"), Origin::Launch, None).unwrap();
    assert!(read.speculate().is_none());
    assert!(queued.check().is_err());
    promoted.promote();
    assert!(queued.check().is_ok());
    drop(session);
    assert!(first.check().is_err());
    assert_eq!(
        first.read(async { panic!("stale work ran") }).await,
        None::<()>
    );
    assert_eq!(read.speculate().unwrap().read(async { 42 }).await, Some(42));
}

#[tokio::test]
async fn an_exclusive_read_is_cancelled_during_a_game() {
    let (source, read) = Publisher::new(false);
    let work = read.speculate().unwrap();
    let (result, session) = tokio::join!(work.read(std::future::pending::<()>()), async {
        tokio::task::yield_now().await;
        source.begin(&game("1"), Origin::Launch, None).unwrap()
    },);
    assert_eq!(result, None);
    drop(session);
}

#[tokio::test]
async fn maintenance_wait_is_shared_and_cancelled_by_another_launch() {
    let (source, read) = Publisher::new(false);
    let id = game("7");
    let session = source.begin(&id, Origin::Recovered, None).unwrap();
    session.finishing();
    assert!(!read.maintenance_ready());
    drop(session);
    assert!(!read.busy(), "the visible screen must resume immediately");
    assert!(read.speculate().is_some());
    let mut a = std::pin::pin!(read.wait_maintenance());
    let mut b = std::pin::pin!(read.wait_maintenance());
    tokio::select! {
        biased;
        () = &mut a => panic!("first worker must wait"),
        () = &mut b => panic!("second worker must wait"),
        () = std::future::ready(()) => {}
    }
    let cancelled = source.begin(&id, Origin::Launch, None).unwrap();
    assert!(!read.maintenance_ready());
    drop(cancelled);
    tokio::time::timeout(Duration::from_millis(250), async {
        tokio::join!(a, b);
    })
    .await
    .unwrap();
    assert!(
        read.maintenance_ready(),
        "an aborted launch must not delay the desktop"
    );
}

#[tokio::test]
async fn one_quiet_period_only_after_the_last_game_and_its_saves() {
    let (source, read) = Publisher::new(false);
    let s = source.begin(&game("7"), Origin::Recovered, None).unwrap();
    let other = source.begin(&game("9"), Origin::Recovered, None).unwrap();
    drop(s);
    assert!(read.snapshot().resume.is_none());
    other.finishing();
    assert!(read.busy());
    drop(other);
    let resumed = read.snapshot().resume.clone().unwrap();
    tokio::join!(read.wait_maintenance(), read.wait_maintenance());
    assert!(Instant::now() >= resumed.at && resumed.timer.initialized());
    assert!(read.maintenance_ready());
}

#[test]
fn a_local_confirmation_displaces_only_the_same_observed_process() {
    let (source, read) = Publisher::new(false);
    let pid = ProcessId {
        pid: 7,
        started: 123,
    };
    let recycled = ProcessId {
        started: 125,
        ..pid
    };
    let own = source.begin(&game("1"), Origin::Launch, None).unwrap();
    let external = source.begin(&game("2"), Origin::Steam, Some(pid)).unwrap();
    let other = source
        .begin(&game("3"), Origin::External, Some(recycled))
        .unwrap();
    own.updater().transition(Phase::Playing, Some(pid));
    let snap = read.snapshot();
    assert!(snap.get(&game("2")).is_none());
    assert_eq!(snap.controlled().count(), 1);
    assert_eq!(snap.get(&game("3")).unwrap().generation, other.generation());
    external
        .updater()
        .transition(Phase::Playing, Some(recycled));
    drop(external);
    assert_eq!(read.snapshot().revision, snap.revision);
    drop(other);
    assert_eq!(read.snapshot().unique_target(), Some(game("1")));
}

#[test]
fn an_external_handoff_cannot_claim_another_launch() {
    let (source, read) = Publisher::new(false);
    let local = ProcessId {
        pid: 92,
        started: 400,
    };
    let old = ProcessId {
        pid: 93,
        started: 500,
    };
    let own = source
        .begin(&game("1"), Origin::Recovered, Some(local))
        .unwrap();
    let observer = source.begin(&game("2"), Origin::Steam, Some(old)).unwrap();
    observer.updater().transition(Phase::Playing, Some(local));
    assert_eq!(read.snapshot().unique_target(), Some(game("1")));
    assert_eq!(
        read.snapshot().get(&game("1")).unwrap().generation,
        own.generation()
    );
}

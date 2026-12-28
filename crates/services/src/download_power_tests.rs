use std::sync::Arc;

use futures::future::BoxFuture;
use parking_lot::Mutex;

use super::*;
use crate::power::{Permission, PowerSystem};

#[test]
fn counts_down_only_for_a_finished_unpaused_queue() {
    let sleep = Some(PowerAction::Sleep);
    assert!(countdown_due(sleep, true, false, false));
    assert!(!countdown_due(None, true, false, false), "no choice");
    assert!(!countdown_due(sleep, false, false, false), "work left");
    assert!(!countdown_due(sleep, true, true, false), "paused");
    assert!(!countdown_due(sleep, true, false, true), "already counting");
}

#[derive(Default)]
struct FakeSystem {
    done: Mutex<Vec<PowerAction>>,
}

impl PowerSystem for FakeSystem {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        Box::pin(async { Vec::new() })
    }

    fn perform(&self, action: PowerAction) -> BoxFuture<'_, anyhow::Result<()>> {
        self.done.lock().push(action);
        Box::pin(async { Ok(()) })
    }
}

fn backend() -> (Backend, Arc<FakeSystem>) {
    crate::tests::isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let system = Arc::new(FakeSystem::default());
    b.set_power_system(system.clone());
    b.set_power_countdown(Duration::from_millis(100));
    (b, system)
}

fn settle() {
    std::thread::sleep(Duration::from_millis(400));
}

#[test]
fn acts_once_after_the_countdown() {
    let (b, system) = backend();
    b.set_when_downloads_done(Some(PowerAction::Sleep));
    b.queue_ran();
    let countdown = b.downloads().countdown.expect("counting down");
    assert_eq!(countdown.action, PowerAction::Sleep);
    assert!(
        system.done.lock().is_empty(),
        "nothing before the countdown ends"
    );
    settle();
    assert_eq!(*system.done.lock(), [PowerAction::Sleep]);
    let after = b.downloads();
    assert_eq!(after.countdown, None);
    assert_eq!(after.when_done, None, "the choice is used once");
    b.queue_ran();
    settle();
    assert_eq!(system.done.lock().len(), 1);
}

#[test]
fn cancelling_keeps_the_computer_on() {
    let (b, system) = backend();
    b.set_when_downloads_done(Some(PowerAction::PowerOff));
    b.queue_ran();
    assert!(b.downloads().countdown.is_some());
    b.set_when_downloads_done(None);
    assert_eq!(b.downloads().countdown, None);
    settle();
    assert!(system.done.lock().is_empty());
}

#[test]
fn never_while_a_game_runs() {
    let (b, system) = backend();
    b.set_when_downloads_done(Some(PowerAction::PowerOff));
    // A game running when the queue empties: no countdown at all.
    let session = crate::power::OpenSession::new(&b);
    b.queue_ran();
    assert_eq!(b.downloads().countdown, None);
    assert_eq!(b.downloads().when_done, None);
    drop(session);
    // One starting during the countdown: nothing when it ends.
    b.set_when_downloads_done(Some(PowerAction::Sleep));
    b.queue_ran();
    let session = crate::power::OpenSession::new(&b);
    settle();
    assert!(system.done.lock().is_empty());
    assert_eq!(b.downloads().countdown, None);
    drop(session);
}

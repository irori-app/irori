use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use parking_lot::Mutex;

use super::*;

#[derive(Default)]
struct FakeSystem {
    done: Mutex<Vec<PowerAction>>,
}

impl PowerSystem for FakeSystem {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        Box::pin(async { Vec::new() })
    }

    fn perform(&self, action: PowerAction) -> BoxFuture<'_, Result<()>> {
        self.done.lock().push(action);
        Box::pin(async { Ok(()) })
    }
}

#[test]
fn backend_waits_for_its_open_sessions() {
    crate::tests::isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let system = Arc::new(FakeSystem::default());
    let session = OpenSession::new(&b);
    assert_eq!(b.open_session_count(), 1);
    let (b2, s) = (b.clone(), system.clone());
    let task = b.spawn(async move {
        b2.power_with(&*s, PowerAction::LogOut, Duration::from_secs(60))
            .await
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(system.done.lock().is_empty(), "the session is still open");
    drop(session);
    assert_eq!(b.open_session_count(), 0);
    b.runtime().block_on(task).unwrap().unwrap();
    assert_eq!(*system.done.lock(), [PowerAction::LogOut]);
}

//! [`Backend`] entry points for system power actions and open session gating.

use std::time::Duration;

use anyhow::Result;
pub use irori_platform::power::*;

use crate::Backend;

/// A game session from its start until everything after it (saves, mods,
/// [`irori_core::Event::GameExited`]) is done. Powering off waits until none
/// is open.
pub(crate) struct OpenSession(Backend);

impl OpenSession {
    pub(crate) fn new(backend: &Backend) -> Self {
        backend.open_sessions.send_modify(|n| *n += 1);
        Self(backend.clone())
    }
}

impl Drop for OpenSession {
    fn drop(&mut self) {
        self.0
            .open_sessions
            .send_modify(|n| *n = n.saturating_sub(1));
    }
}

impl Backend {
    /// Act on another system than this computer: a fake one in tests, so
    /// nothing powers off.
    pub fn set_power_system(&self, system: std::sync::Arc<dyn PowerSystem>) {
        *self.power_system.write() = system;
    }

    fn power_system(&self) -> std::sync::Arc<dyn PowerSystem> {
        self.power_system.read().clone()
    }

    /// The actions this computer allows now, in the order to offer them.
    pub async fn power_actions(&self) -> Vec<PowerAction> {
        offered(&self.power_system().permissions().await)
    }

    /// Stop every running game and wait until all sessions have ended in full
    /// (recorded, saves uploaded, mods restored), ready for a clean session
    /// exit.
    pub async fn stop_games_for_exit(&self) -> Result<()> {
        self.stop_games_with_timeout(SESSIONS_END_TIMEOUT).await
    }

    async fn stop_games_with_timeout(&self, timeout: Duration) -> Result<()> {
        let sessions = self.open_sessions.subscribe();
        let games = self.running_games();
        for result in futures::future::join_all(games.iter().map(|id| self.stop(id))).await {
            if let Err(e) = result {
                tracing::warn!("stopping a game before exit: {e:#}");
            }
        }
        wait_for_sessions(sessions, timeout).await
    }

    /// Stop every running game, wait until their sessions have ended in full
    /// (recorded, saves uploaded), then take `action`.
    pub async fn power(&self, action: PowerAction) -> Result<()> {
        self.power_with(&*self.power_system(), action, SESSIONS_END_TIMEOUT)
            .await
    }

    pub(crate) async fn power_with(
        &self,
        system: &dyn PowerSystem,
        action: PowerAction,
        timeout: Duration,
    ) -> Result<()> {
        let sessions = self.open_sessions.subscribe();
        let games = self.running_games();
        for result in futures::future::join_all(games.iter().map(|id| self.stop(id))).await {
            if let Err(e) = result {
                tracing::warn!("stopping a game before {action:?}: {e:#}");
            }
        }
        after_sessions(sessions, timeout, system, action).await
    }

    /// Whether a game runs, or a session is still ending (saves, mods).
    pub(crate) fn game_running(&self) -> bool {
        !self.running_games().is_empty() || *self.open_sessions.borrow() > 0
    }

    /// Take `action` only while no game runs: unlike [`Backend::power`] it
    /// never stops one. `Ok(false)` when a game ran and nothing was done.
    pub(crate) async fn power_when_idle(&self, action: PowerAction) -> Result<bool> {
        if self.game_running() {
            return Ok(false);
        }
        self.power_system().perform(action).await.map(|()| true)
    }

    /// How many game sessions are open (running, or still ending).
    #[cfg(test)]
    pub(crate) fn open_session_count(&self) -> usize {
        *self.open_sessions.borrow()
    }
}

#[cfg(test)]
mod tests {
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
}

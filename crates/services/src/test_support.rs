//! Explicit simulation for cross-crate GUI harnesses. Never used by the launcher.
use crate::Backend;

impl Backend {
    /// An isolated UI fixture can drive the real session stream without
    /// launching a process, writing play time or claiming a window.
    pub fn session_for_tests(
        &self,
        id: &irori_core::GameId,
        origin: irori_core::activity::Origin,
    ) -> Option<irori_core::activity::Session> {
        if !self.isolated {
            return None;
        }
        let process = origin
            .observed()
            .then_some(irori_core::activity::ProcessId { pid: 1, started: 1 });
        self.session_events.begin(id, origin, process)
    }
}

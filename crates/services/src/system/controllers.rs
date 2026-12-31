//! Controller discovery, profile sync and recovery for interactive sessions.
use crate::{Backend, sc_controller, universal};
use irori_settings_schema::controller_prefs;

impl Backend {
    /// Discover external Linux SC Controller daemon and `.sccprofile` profiles.
    pub fn sc_controller_status(&self) -> sc_controller::ScControllerStatus {
        if self.isolated {
            return sc_controller::ScControllerStatus::default();
        }
        sc_controller::detect()
    }

    /// Sync SDL controller remap profile files to disk (skipped in isolated test backends).
    pub fn sync_controller_profiles(&self, prefs: &controller_prefs::ControllerPrefs) {
        if !self.isolated {
            prefs.sync_profile_files(irori_core::Paths::get());
        }
    }

    pub(super) fn recover_controller_session(&self) {
        let notices = self.bus.clone();
        self.spawn(async move {
            if let Err(err) = Box::pin(universal::recover()).await {
                tracing::warn!("controller recovery: {err:#}");
                notices.startup_notice(
                    irori_core::Notice::new(irori_core::NoticeLevel::Warning, "Controller").keys(
                        "shell.notice.controller_recovery",
                        None,
                        &[],
                    ),
                );
            }
        });
    }
}

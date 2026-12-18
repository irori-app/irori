//! [`Backend`] entry points for probing and selecting connected displays.

use std::sync::Arc;

pub use irori_platform::displays::*;

use crate::Backend;

impl Backend {
    /// The displays, read once and kept until `refresh` asks again (a
    /// display plugged in, a mode changed).
    pub async fn displays(&self, refresh: bool) -> Arc<DisplayReport> {
        cached_displays(refresh).await
    }

    /// Persist `preferred` (`connector` or display id; `None` = Auto) into
    /// `BigPicturePrefs` and (on Linux) mirror the connector into `session.conf`
    /// while applying live output switching on Sway / KWin when available.
    pub async fn apply_preferred_display(
        &self,
        preferred: Option<String>,
        linux_connector: Option<String>,
    ) -> anyhow::Result<DisplayApplyOutcome> {
        let pref_clone = preferred.clone();
        self.settings.update_app(move |app| {
            app.big_picture.preferred_display = pref_clone;
        });

        #[cfg(target_os = "linux")]
        {
            let conn_clone = linux_connector.clone();
            match self
                .spawn_blocking(move || {
                    irori_core::session_config::write_session_output(conn_clone.as_deref())
                })
                .await
            {
                Ok(Ok(())) => {}
                Ok(Err(err)) => tracing::debug!("writing session output config failed: {err:#}"),
                Err(err) => tracing::debug!("session output write task failed: {err}"),
            }

            if self.isolated {
                return Ok(DisplayApplyOutcome::AppliedLive);
            }

            Ok(irori_platform::displays::apply_linux_preferred_display(
                linux_connector.as_deref(),
            )
            .await)
        }
        #[cfg(target_os = "macos")]
        {
            let _ = linux_connector;
            if self.isolated {
                return Ok(DisplayApplyOutcome::AppliedLive);
            }
            Ok(DisplayApplyOutcome::SavedForNextSession)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = linux_connector;
            Ok(DisplayApplyOutcome::AppliedLive)
        }
    }
}

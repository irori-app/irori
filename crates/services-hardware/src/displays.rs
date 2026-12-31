//! [`HardwareService`] entry points for probing and selecting connected displays.

use std::sync::Arc;

pub use irori_platform::displays::*;

use crate::HardwareService;

impl HardwareService {
    /// The displays, read once and kept until `refresh` asks again (a
    /// display plugged in, a mode changed).
    pub async fn displays(&self, refresh: bool) -> Arc<DisplayReport> {
        cached_displays(refresh).await
    }

    /// Whether the active OS/compositor supports switching resolution and
    /// refresh rate programmatically.
    pub fn supports_display_mode_switch(&self) -> bool {
        if self.isolated {
            return true;
        }
        supports_display_mode_switch()
    }

    /// Apply a display resolution/refresh-rate mode temporarily, returning the
    /// previous mode so a 15-second confirmation prompt can revert safely.
    pub async fn apply_display_mode(
        &self,
        connector: String,
        mode: DisplayMode,
        fallback_previous: Option<DisplayMode>,
    ) -> anyhow::Result<DisplayModeApply> {
        if self.isolated {
            return Ok(DisplayModeApply {
                connector,
                previous: fallback_previous.unwrap_or(mode),
                applied: mode,
                persist_required: false,
            });
        }
        let applied = apply_display_mode(&connector, mode).await?;
        drop(cached_displays(true).await);
        Ok(applied)
    }

    /// Confirm an applied display mode (persists to registry on Windows).
    pub async fn confirm_display_mode(
        &self,
        connector: String,
        mode: DisplayMode,
    ) -> anyhow::Result<()> {
        if self.isolated {
            return Ok(());
        }
        confirm_display_mode(&connector, mode).await
    }

    /// Revert `connector` back to `previous` when the user cancels or the
    /// 15-second timer expires.
    pub async fn revert_display_mode(
        &self,
        connector: String,
        previous: DisplayMode,
    ) -> anyhow::Result<()> {
        if self.isolated {
            return Ok(());
        }
        revert_display_mode(&connector, previous).await?;
        drop(cached_displays(true).await);
        Ok(())
    }

    /// Persist `preferred` (`connector` or display id; `None` = Auto) into
    /// `BigPicturePrefs` and (on Linux) mirror the connector into `session.conf`
    /// while applying live output switching on Sway / KWin when available.
    pub async fn apply_preferred_display(
        &self,
        preferred: Option<String>,
        _linux_connector: Option<String>,
    ) -> anyhow::Result<DisplayApplyOutcome> {
        let pref_clone = preferred.clone();
        self.settings.update_app(move |app| {
            app.big_picture.preferred_display = pref_clone;
        });

        #[cfg(target_os = "linux")]
        {
            let conn_clone = _linux_connector.clone();
            match self
                .spawn_blocking(move || {
                    irori_core_io::session_config::write_session_output(conn_clone.as_deref())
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

            Ok(
                irori_platform::displays::apply_linux_preferred_display(
                    _linux_connector.as_deref(),
                )
                .await,
            )
        }
        #[cfg(target_os = "macos")]
        {
            if self.isolated {
                return Ok(DisplayApplyOutcome::AppliedLive);
            }
            Ok(DisplayApplyOutcome::SavedForNextSession)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            Ok(DisplayApplyOutcome::AppliedLive)
        }
    }
}

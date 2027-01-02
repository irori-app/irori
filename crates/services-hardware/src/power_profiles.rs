//! [`HardwareService`] entry points for live system power profile switching.

use anyhow::Result;
pub use irori_platform::power_profile::{PowerProfile, PowerProfileState};

use crate::HardwareService;

impl HardwareService {
    /// Active system power profile and selectable options; `None` when
    /// unsupported, unavailable, or running in isolated tests.
    pub async fn power_profile(&self) -> Option<PowerProfileState> {
        if self.isolated {
            return None;
        }
        irori_platform::power_profile::read().await
    }

    /// Switch the system power profile and return the confirmed state.
    pub async fn set_power_profile(&self, profile: PowerProfile) -> Result<PowerProfileState> {
        if self.isolated {
            return Ok(PowerProfileState {
                active: profile,
                available: vec![
                    PowerProfile::PowerSaver,
                    PowerProfile::Balanced,
                    PowerProfile::Performance,
                ],
            });
        }
        irori_platform::power_profile::write(profile).await
    }
}

//! On-demand system power profile control (`Power Saver`, `Balanced`,
//! `Performance`) for the in-game overlay drawer.
//!
//! - Linux: queries and updates `org.freedesktop.UPower.PowerProfiles`
//!   (`/org/freedesktop/UPower/PowerProfiles`) on the system D-Bus via `zbus`
//!   (`async-io`), falling back to `net.hadess.PowerProfiles`
//!   (`/net/hadess/PowerProfiles`). Zero polling, zero root privileges.
//! - Windows: queries and applies the standard Win32 power schemes via
//!   `PowerGetActiveScheme` / `PowerSetActiveScheme`. Custom OEM schemes are
//!   left untouched (`read()` returns `None`).
//! - Other platforms: returns `None` (control hidden).

#![cfg_attr(
    windows,
    expect(
        unsafe_code,
        reason = "Win32 PowerGetActiveScheme, PowerSetActiveScheme, and LocalFree FFI"
    )
)]

use anyhow::Result;

/// Canonical system power profile exposed in the in-game drawer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerProfile {
    PowerSaver,
    Balanced,
    Performance,
}

impl PowerProfile {
    #[cfg(any(target_os = "linux", windows, test))]
    const CANONICAL_ORDER: [Self; 3] = [Self::PowerSaver, Self::Balanced, Self::Performance];

    #[cfg(any(target_os = "linux", test))]
    fn from_dbus_name(raw: &str) -> Option<Self> {
        match raw.trim() {
            "power-saver" => Some(Self::PowerSaver),
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            _ => None,
        }
    }

    #[cfg(any(target_os = "linux", test))]
    fn dbus_name(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    #[cfg(any(windows, test))]
    fn from_windows_guid_u128(guid: u128) -> Option<Self> {
        match guid {
            WIN_GUID_POWER_SAVER => Some(Self::PowerSaver),
            WIN_GUID_BALANCED => Some(Self::Balanced),
            WIN_GUID_HIGH_PERFORMANCE => Some(Self::Performance),
            _ => None,
        }
    }

    #[cfg(any(windows, test))]
    fn windows_guid_u128(self) -> u128 {
        match self {
            Self::PowerSaver => WIN_GUID_POWER_SAVER,
            Self::Balanced => WIN_GUID_BALANCED,
            Self::Performance => WIN_GUID_HIGH_PERFORMANCE,
        }
    }
}

#[cfg(any(windows, test))]
const WIN_GUID_POWER_SAVER: u128 = 0xa184_1308_3541_4fab_bc81_f715_56f2_0b4a;
#[cfg(any(windows, test))]
const WIN_GUID_BALANCED: u128 = 0x381b_4222_f694_41f0_9685_ff5b_b260_df2e;
#[cfg(any(windows, test))]
const WIN_GUID_HIGH_PERFORMANCE: u128 = 0x8c5e_7fda_e8bf_4a96_9a85_a6e2_3a8c_635c;

/// Current system power profile and the list of selectable profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerProfileState {
    pub active: PowerProfile,
    pub available: Vec<PowerProfile>,
}

impl PowerProfileState {
    /// Step to the previous (`-1`) or next (`+1`) available profile, wrapping
    /// around. Returns `None` when fewer than two profiles can be selected.
    pub fn step(&self, delta: isize) -> Option<PowerProfile> {
        if self.available.len() < 2 {
            return None;
        }
        let ix = self
            .available
            .iter()
            .position(|&p| p == self.active)
            .unwrap_or(0) as isize;
        let len = self.available.len() as isize;
        let next = (ix + delta).rem_euclid(len) as usize;
        self.available.get(next).copied()
    }
}

#[cfg(any(target_os = "linux", test))]
fn normalize_available(
    active: PowerProfile,
    reported: impl IntoIterator<Item = PowerProfile>,
) -> Vec<PowerProfile> {
    let mut seen = [false; 3];
    for p in reported.into_iter().chain(std::iter::once(active)) {
        match p {
            PowerProfile::PowerSaver => seen[0] = true,
            PowerProfile::Balanced => seen[1] = true,
            PowerProfile::Performance => seen[2] = true,
        }
    }
    PowerProfile::CANONICAL_ORDER
        .into_iter()
        .zip(seen)
        .filter_map(|(profile, present)| present.then_some(profile))
        .collect()
}

#[cfg(target_os = "linux")]
mod platform {
    use std::collections::HashMap;

    use anyhow::{Context as _, Result, bail};
    use zbus::zvariant::OwnedValue;
    use zbus::{Connection, Proxy};

    use super::{PowerProfile, PowerProfileState, normalize_available};

    const ENDPOINTS: [(&str, &str, &str); 2] = [
        (
            "org.freedesktop.UPower.PowerProfiles",
            "/org/freedesktop/UPower/PowerProfiles",
            "org.freedesktop.UPower.PowerProfiles",
        ),
        (
            "net.hadess.PowerProfiles",
            "/net/hadess/PowerProfiles",
            "net.hadess.PowerProfiles",
        ),
    ];

    async fn connect_proxy() -> Result<Proxy<'static>> {
        let system = Connection::system()
            .await
            .context("Could not connect to system D-Bus for power profiles")?;
        let mut last_err = None;
        for (bus, path, iface) in ENDPOINTS {
            match Proxy::new(&system, bus, path, iface).await {
                Ok(proxy) => match proxy.get_property::<String>("ActiveProfile").await {
                    Ok(_) => return Ok(proxy),
                    Err(err) => last_err = Some(err),
                },
                Err(err) => last_err = Some(err),
            }
        }
        match last_err {
            Some(err) => Err(err).context("Power profiles daemon unavailable on system D-Bus"),
            None => bail!("Power profiles daemon unavailable on system D-Bus"),
        }
    }

    async fn read_proxy(proxy: &Proxy<'static>) -> Result<PowerProfileState> {
        let active_name: String = proxy
            .get_property("ActiveProfile")
            .await
            .context("Could not read ActiveProfile")?;
        let active = PowerProfile::from_dbus_name(&active_name)
            .with_context(|| format!("Unsupported power profile: {active_name}"))?;
        let raw_profiles = proxy
            .get_property::<Vec<HashMap<String, OwnedValue>>>("Profiles")
            .await
            .unwrap_or_default();
        let parsed = raw_profiles.into_iter().filter_map(|mut entry| {
            let val = entry.remove("Profile")?;
            let name = String::try_from(val).ok()?;
            PowerProfile::from_dbus_name(&name)
        });
        let available = normalize_available(active, parsed);
        Ok(PowerProfileState { active, available })
    }

    pub(super) async fn read() -> Option<PowerProfileState> {
        let proxy = connect_proxy().await.ok()?;
        read_proxy(&proxy).await.ok()
    }

    pub(super) async fn write(profile: PowerProfile) -> Result<PowerProfileState> {
        let proxy = connect_proxy().await?;
        proxy
            .set_property("ActiveProfile", profile.dbus_name())
            .await
            .context("Power profiles daemon refused ActiveProfile update")?;
        let state = read_proxy(&proxy).await?;
        anyhow::ensure!(
            state.active == profile,
            "Power profile change did not take effect"
        );
        Ok(state)
    }
}

#[cfg(windows)]
mod platform {
    use anyhow::{Context as _, Result, bail};
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::System::Power::{PowerGetActiveScheme, PowerSetActiveScheme};
    use windows_sys::core::GUID;

    use super::{PowerProfile, PowerProfileState};

    fn active_profile_sync() -> Option<PowerProfile> {
        let mut guid_ptr: *mut GUID = std::ptr::null_mut();
        // SAFETY: PowerGetActiveScheme writes a LocalAlloc-allocated GUID pointer
        // on ERROR_SUCCESS; we read it only when non-null and free it immediately.
        let (status, guid_opt) = unsafe {
            let status = PowerGetActiveScheme(std::ptr::null_mut(), &mut guid_ptr);
            let guid_opt = if status == ERROR_SUCCESS && !guid_ptr.is_null() {
                let guid = *guid_ptr;
                LocalFree(guid_ptr.cast());
                Some(guid)
            } else {
                if !guid_ptr.is_null() {
                    LocalFree(guid_ptr.cast());
                }
                None
            };
            (status, guid_opt)
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let guid = guid_opt?;
        PowerProfile::from_windows_guid_u128(guid.to_u128())
    }

    fn set_profile_sync(profile: PowerProfile) -> Result<PowerProfileState> {
        let target = GUID::from_u128(profile.windows_guid_u128());
        // SAFETY: target points to a valid stack-allocated GUID for the duration of the call.
        let status = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &target) };
        if status != ERROR_SUCCESS {
            bail!("PowerSetActiveScheme failed with Win32 error {status}");
        }
        let active = active_profile_sync()
            .context("Could not confirm active Windows power plan after change")?;
        anyhow::ensure!(
            active == profile,
            "Windows power plan change did not take effect"
        );
        Ok(PowerProfileState {
            active,
            available: PowerProfile::CANONICAL_ORDER.to_vec(),
        })
    }

    pub(super) async fn read() -> Option<PowerProfileState> {
        let active = irori_core::task::spawn_blocking(active_profile_sync)
            .await
            .ok()
            .flatten()?;
        Some(PowerProfileState {
            active,
            available: PowerProfile::CANONICAL_ORDER.to_vec(),
        })
    }

    pub(super) async fn write(profile: PowerProfile) -> Result<PowerProfileState> {
        irori_core::task::spawn_blocking(move || set_profile_sync(profile))
            .await
            .context("Power profile worker failed")?
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use anyhow::Result;

    use super::{PowerProfile, PowerProfileState};

    pub(super) async fn read() -> Option<PowerProfileState> {
        None
    }

    pub(super) async fn write(_profile: PowerProfile) -> Result<PowerProfileState> {
        anyhow::bail!("Power profile control is unavailable on this platform")
    }
}

/// Read the active system power profile and selectable options; `None` when
/// unsupported or unavailable.
pub async fn read() -> Option<PowerProfileState> {
    platform::read().await
}

/// Switch the active system power profile and return the confirmed state.
pub async fn write(profile: PowerProfile) -> Result<PowerProfileState> {
    platform::write(profile).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbus_name_round_trip_and_unknown_rejection() {
        for profile in PowerProfile::CANONICAL_ORDER {
            assert_eq!(
                PowerProfile::from_dbus_name(profile.dbus_name()),
                Some(profile)
            );
        }
        assert_eq!(
            PowerProfile::from_dbus_name("  balanced \n"),
            Some(PowerProfile::Balanced)
        );
        assert_eq!(PowerProfile::from_dbus_name("custom-oem"), None);
        assert_eq!(PowerProfile::from_dbus_name(""), None);
    }

    #[test]
    fn normalize_available_orders_deduplicates_and_keeps_active() {
        let list = normalize_available(
            PowerProfile::Balanced,
            [
                PowerProfile::Performance,
                PowerProfile::PowerSaver,
                PowerProfile::Performance,
            ],
        );
        assert_eq!(
            list,
            vec![
                PowerProfile::PowerSaver,
                PowerProfile::Balanced,
                PowerProfile::Performance,
            ]
        );

        let two = normalize_available(PowerProfile::PowerSaver, [PowerProfile::Balanced]);
        assert_eq!(two, vec![PowerProfile::PowerSaver, PowerProfile::Balanced]);
    }

    #[test]
    fn state_step_wraps_and_refuses_single_option() {
        let state = PowerProfileState {
            active: PowerProfile::Balanced,
            available: vec![
                PowerProfile::PowerSaver,
                PowerProfile::Balanced,
                PowerProfile::Performance,
            ],
        };
        assert_eq!(state.step(1), Some(PowerProfile::Performance));
        assert_eq!(state.step(-1), Some(PowerProfile::PowerSaver));

        let at_end = PowerProfileState {
            active: PowerProfile::Performance,
            available: state.available.clone(),
        };
        assert_eq!(at_end.step(1), Some(PowerProfile::PowerSaver));

        let single = PowerProfileState {
            active: PowerProfile::Balanced,
            available: vec![PowerProfile::Balanced],
        };
        assert_eq!(single.step(1), None);
    }

    #[test]
    fn windows_guid_mapping_round_trips_canonical_schemes() {
        for profile in PowerProfile::CANONICAL_ORDER {
            let guid = profile.windows_guid_u128();
            assert_eq!(PowerProfile::from_windows_guid_u128(guid), Some(profile));
        }
        assert_eq!(PowerProfile::from_windows_guid_u128(0xdead_beef), None);
    }
}

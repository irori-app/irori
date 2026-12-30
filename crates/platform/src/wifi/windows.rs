//! Windows native Wi-Fi backend using Win32 `WlanAPI` (`windows-sys`),
//! locale-independent and subprocess-free.

#![cfg_attr(windows, expect(unsafe_code, reason = "Win32 WlanAPI Wi-Fi FFI"))]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt as _;
use std::ptr;

use anyhow::{Context as _, Result, bail};
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::NetworkManagement::WiFi::{
    DOT11_SSID, WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_CONNECTED,
    WLAN_AVAILABLE_NETWORK_HAS_PROFILE, WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_PARAMETERS,
    WLAN_INTERFACE_INFO_LIST, WLAN_PHY_RADIO_STATE, WLAN_PROFILE_USER, WLAN_RADIO_STATE,
    WlanCloseHandle, WlanConnect, WlanDeleteProfile, WlanDisconnect, WlanEnumInterfaces,
    WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle, WlanQueryInterface, WlanScan,
    WlanSetInterface, WlanSetProfile, dot11_BSS_type_infrastructure, dot11_radio_state_off,
    dot11_radio_state_on, wlan_connection_mode_profile, wlan_interface_state_not_ready,
    wlan_intf_opcode_radio_state,
};
use windows_sys::core::GUID;

use super::{WifiFailure, WifiNetwork, WifiStatus, dedup_and_sort_networks, xml_escape_wlan};

struct WlanClient(HANDLE);

impl WlanClient {
    fn open() -> Result<Self> {
        let mut negotiated = 0u32;
        let mut handle: HANDLE = ptr::null_mut();
        // SAFETY: `WlanOpenHandle` writes into the stack locals and returns a
        // Win32 status code.
        let code = unsafe { WlanOpenHandle(2, ptr::null(), &mut negotiated, &mut handle) };
        if code != ERROR_SUCCESS || handle.is_null() {
            return Err(anyhow::anyhow!("WlanOpenHandle failed (code {code})")
                .context(WifiFailure::Unavailable));
        }
        Ok(Self(handle))
    }

    fn first_interface(&self) -> Result<Option<(GUID, i32)>> {
        let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
        // SAFETY: `self.0` is a valid open WlanAPI handle; `list_ptr` is freed
        // with `WlanFreeMemory` below.
        let code = unsafe { WlanEnumInterfaces(self.0, ptr::null(), &mut list_ptr) };
        if code != ERROR_SUCCESS || list_ptr.is_null() {
            return Ok(None);
        }
        // SAFETY: `list_ptr` is non-null and holds `dwNumberOfItems` items
        // populated by `WlanEnumInterfaces`.
        let result = unsafe {
            let count = (*list_ptr).dwNumberOfItems;
            if count == 0 {
                None
            } else {
                let info = (*list_ptr).InterfaceInfo[0];
                Some((info.InterfaceGuid, info.isState))
            }
        };
        // SAFETY: `list_ptr` was allocated by `WlanEnumInterfaces`.
        unsafe { WlanFreeMemory(list_ptr.cast()) };
        Ok(result)
    }
}

impl Drop for WlanClient {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: closing our owned WlanAPI client handle once.
            unsafe { WlanCloseHandle(self.0, ptr::null()) };
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn ssid_string(ssid: &DOT11_SSID) -> String {
    let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
    let slice = ssid.ucSSID.get(..len).unwrap_or(&[]);
    String::from_utf8_lossy(slice).trim().to_string()
}

fn status_sync() -> WifiStatus {
    let Ok(client) = WlanClient::open() else {
        return WifiStatus::default();
    };
    let Ok(Some((guid, iface_state))) = client.first_interface() else {
        return WifiStatus::default();
    };
    let enabled = iface_state != wlan_interface_state_not_ready;
    if !enabled {
        return WifiStatus {
            available: true,
            enabled: false,
            active_ssid: None,
            redacted_ssids: false,
            networks: Vec::new(),
        };
    }

    let mut net_list_ptr: *mut WLAN_AVAILABLE_NETWORK_LIST = ptr::null_mut();
    // SAFETY: `client.0` is valid and `guid` is valid; freed with `WlanFreeMemory`.
    let code =
        unsafe { WlanGetAvailableNetworkList(client.0, &guid, 0, ptr::null(), &mut net_list_ptr) };
    if code != ERROR_SUCCESS || net_list_ptr.is_null() {
        return WifiStatus {
            available: true,
            enabled: true,
            active_ssid: None,
            redacted_ssids: false,
            networks: Vec::new(),
        };
    }

    let mut active_ssid = None;
    let mut raw = Vec::new();
    // SAFETY: `WlanGetAvailableNetworkList` returns a contiguous trailing array
    // of `dwNumberOfItems` `WLAN_AVAILABLE_NETWORK` records.
    unsafe {
        let count = (*net_list_ptr).dwNumberOfItems as usize;
        let first = ptr::addr_of!((*net_list_ptr).Network).cast::<WLAN_AVAILABLE_NETWORK>();
        for idx in 0..count {
            let item = *first.add(idx);
            let ssid = ssid_string(&item.dot11Ssid);
            if ssid.is_empty() {
                continue;
            }
            let connected = (item.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED) != 0;
            let known = (item.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE) != 0 || connected;
            let secured = item.bSecurityEnabled != 0;
            if connected {
                active_ssid = Some(ssid.clone());
            }
            raw.push(WifiNetwork {
                ssid,
                signal_percent: item.wlanSignalQuality.min(100) as u8,
                secured,
                security: if secured { "WPA2/WPA3" } else { "Open" }.to_string(),
                band: String::new(),
                known,
                connected,
            });
        }
        WlanFreeMemory(net_list_ptr.cast());
    }

    WifiStatus {
        available: true,
        enabled: true,
        active_ssid,
        redacted_ssids: false,
        networks: dedup_and_sort_networks(raw),
    }
}

pub(super) async fn status() -> WifiStatus {
    irori_core::task::spawn_blocking(status_sync)
        .await
        .unwrap_or_default()
}

pub(super) async fn scan() -> Result<WifiStatus> {
    irori_core::task::spawn_blocking(|| -> Result<()> {
        let client = WlanClient::open()?;
        if let Some((guid, _)) = client.first_interface()? {
            // SAFETY: valid handle and GUID; null optional SSID/IE pointers.
            let code = unsafe { WlanScan(client.0, &guid, ptr::null(), ptr::null(), ptr::null()) };
            if code != ERROR_SUCCESS {
                tracing::debug!("WlanScan returned error code {code}");
            }
        }
        Ok(())
    })
    .await
    .context("Wi-Fi scan worker failed")??;
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    Ok(status().await)
}

pub(super) async fn set_enabled(enabled: bool) -> Result<()> {
    irori_core::task::spawn_blocking(move || -> Result<()> {
        let client = WlanClient::open()?;
        let (guid, _) = client.first_interface()?.context(WifiFailure::NoAdapter)?;
        // Query how many PHYs the adapter exposes (2.4/5/6 GHz) so toggling
        // off disables every radio instead of leaving secondary PHYs active.
        let mut data_size = 0u32;
        let mut data_ptr: *mut core::ffi::c_void = ptr::null_mut();
        // SAFETY: valid handle & GUID; `data_ptr` is freed via `WlanFreeMemory`.
        let q_code = unsafe {
            WlanQueryInterface(
                client.0,
                &guid,
                wlan_intf_opcode_radio_state,
                ptr::null(),
                &mut data_size,
                &mut data_ptr,
                ptr::null_mut(),
            )
        };
        let phy_count = if q_code == ERROR_SUCCESS
            && !data_ptr.is_null()
            && (data_size as usize) >= std::mem::size_of::<WLAN_RADIO_STATE>()
        {
            // SAFETY: `WlanQueryInterface` returned a valid `WLAN_RADIO_STATE`
            // buffer which we free right after reading `dwNumberOfPhys`.
            let n = unsafe { (*data_ptr.cast::<WLAN_RADIO_STATE>()).dwNumberOfPhys };
            // SAFETY: freeing buffer allocated by `WlanQueryInterface`.
            unsafe { WlanFreeMemory(data_ptr) };
            n.clamp(1, 64)
        } else {
            if !data_ptr.is_null() {
                // SAFETY: freeing buffer allocated by `WlanQueryInterface`.
                unsafe { WlanFreeMemory(data_ptr) };
            }
            1
        };

        let mut last_err = None;
        let mut any_ok = false;
        for phy_ix in 0..phy_count {
            let state = WLAN_PHY_RADIO_STATE {
                dwPhyIndex: phy_ix,
                dot11SoftwareRadioState: if enabled {
                    dot11_radio_state_on
                } else {
                    dot11_radio_state_off
                },
                dot11HardwareRadioState: 0,
            };
            // SAFETY: passing a valid `WLAN_PHY_RADIO_STATE` struct pointer & size.
            let code = unsafe {
                WlanSetInterface(
                    client.0,
                    &guid,
                    wlan_intf_opcode_radio_state,
                    std::mem::size_of::<WLAN_PHY_RADIO_STATE>() as u32,
                    (&state as *const WLAN_PHY_RADIO_STATE).cast(),
                    ptr::null(),
                )
            };
            if code == ERROR_SUCCESS {
                any_ok = true;
            } else {
                last_err = Some(code);
            }
        }
        if !any_ok && let Some(code) = last_err {
            bail!("Windows refused Wi-Fi radio toggle (code {code})");
        }
        Ok(())
    })
    .await
    .context("Wi-Fi toggle worker failed")?
}

fn build_profile_xml(ssid: &str, password: Option<&str>) -> String {
    let escaped_ssid = xml_escape_wlan(ssid);
    let security_block = match password.filter(|p| !p.is_empty()) {
        Some(pass) => {
            let escaped_pass = xml_escape_wlan(pass);
            format!(
                "<authEncryption>\
                    <authentication>WPA2PSK</authentication>\
                    <encryption>AES</encryption>\
                    <useOneX>false</useOneX>\
                 </authEncryption>\
                 <sharedKey>\
                    <keyType>passPhrase</keyType>\
                    <protected>false</protected>\
                    <keyMaterial>{escaped_pass}</keyMaterial>\
                 </sharedKey>"
            )
        }
        None => "<authEncryption>\
                    <authentication>open</authentication>\
                    <encryption>none</encryption>\
                    <useOneX>false</useOneX>\
                 </authEncryption>"
            .to_string(),
    };
    format!(
        r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{escaped_ssid}</name>
  <SSIDConfig><SSID><name>{escaped_ssid}</name></SSID></SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>auto</connectionMode>
  <MSM><security>{security_block}</security></MSM>
</WLANProfile>"#
    )
}

fn save_profile(
    client: &WlanClient,
    guid: &GUID,
    ssid: &str,
    password: Option<&str>,
) -> Result<()> {
    let xml = build_profile_xml(ssid, password);
    let xml_w = wide(&xml);
    let mut reason = 0u32;
    // SAFETY: `xml_w` is NUL-terminated UTF-16 alive for this call.
    let code = unsafe {
        WlanSetProfile(
            client.0,
            guid,
            WLAN_PROFILE_USER,
            xml_w.as_ptr(),
            ptr::null(),
            1,
            ptr::null(),
            &mut reason,
        )
    };
    if code != ERROR_SUCCESS {
        bail!("Could not save Wi-Fi profile (code {code}, reason {reason})");
    }
    Ok(())
}

pub(super) async fn connect(ssid: &str, password: Option<&str>) -> Result<()> {
    let ssid_owned = ssid.to_string();
    let pass_owned = password.map(str::to_string);
    irori_core::task::spawn_blocking(move || -> Result<()> {
        let client = WlanClient::open()?;
        let (guid, _) = client.first_interface()?.context(WifiFailure::NoAdapter)?;
        if pass_owned.is_some() {
            save_profile(&client, &guid, &ssid_owned, pass_owned.as_deref())?;
        }
        let profile_w = wide(&ssid_owned);
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: profile_w.as_ptr(),
            pDot11Ssid: ptr::null_mut(),
            pDesiredBssidList: ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        // SAFETY: `profile_w` outlives `WlanConnect`.
        let mut code = unsafe { WlanConnect(client.0, &guid, &params, ptr::null()) };
        // Unsecured open networks without a saved profile return ERROR_NOT_FOUND;
        // register an open profile and retry.
        if code == ERROR_NOT_FOUND && pass_owned.is_none() {
            save_profile(&client, &guid, &ssid_owned, None)?;
            // SAFETY: `profile_w` outlives `WlanConnect`.
            code = unsafe { WlanConnect(client.0, &guid, &params, ptr::null()) };
        }
        if code != ERROR_SUCCESS {
            bail!("Could not connect to Wi-Fi network (code {code})");
        }
        Ok(())
    })
    .await
    .context("Wi-Fi connect worker failed")?
}

pub(super) async fn disconnect() -> Result<()> {
    irori_core::task::spawn_blocking(|| -> Result<()> {
        let client = WlanClient::open()?;
        let (guid, _) = client.first_interface()?.context(WifiFailure::NoAdapter)?;
        // SAFETY: valid WlanAPI handle and GUID.
        let code = unsafe { WlanDisconnect(client.0, &guid, ptr::null()) };
        if code != ERROR_SUCCESS {
            bail!("Could not disconnect Wi-Fi (code {code})");
        }
        Ok(())
    })
    .await
    .context("Wi-Fi disconnect worker failed")?
}

pub(super) async fn forget(ssid: &str) -> Result<()> {
    let ssid_owned = ssid.to_string();
    irori_core::task::spawn_blocking(move || -> Result<()> {
        let client = WlanClient::open()?;
        let (guid, _) = client.first_interface()?.context(WifiFailure::NoAdapter)?;
        let profile_w = wide(&ssid_owned);
        // SAFETY: `profile_w` is NUL-terminated UTF-16 alive for this call.
        let code = unsafe { WlanDeleteProfile(client.0, &guid, profile_w.as_ptr(), ptr::null()) };
        if code != ERROR_SUCCESS {
            bail!("Could not forget Wi-Fi profile (code {code})");
        }
        Ok(())
    })
    .await
    .context("Wi-Fi forget worker failed")?
}

pub(super) async fn open_settings() -> Result<()> {
    let spec = irori_core::cmd_spec::CommandSpec::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg("ms-settings:network-wifi");
    irori_core_io::process::open_detached(&spec)
        .await
        .context("opening Windows Wi-Fi settings")
}

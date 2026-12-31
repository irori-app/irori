//! Windows Bluetooth backend via `Win32_Devices_Bluetooth` paired device
//! enumeration + 1-click launch of `ms-settings:bluetooth`.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 Bluetooth device enumeration FFI")
)]

use std::ptr;

use anyhow::{Context as _, Result, bail};
use windows_sys::Win32::Devices::Bluetooth::{
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS,
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindFirstRadio,
    BluetoothFindNextDevice, BluetoothFindRadioClose,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};

use super::{
    BluetoothDevice, BluetoothStatus, classify_bluetooth_cod, classify_device_kind, sort_devices,
};

fn status_sync() -> BluetoothStatus {
    let mut radio: HANDLE = ptr::null_mut();
    let radio_params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    // SAFETY: `radio_params` has its exact struct size; any returned handles
    // are closed right after probing.
    let radio_find = unsafe { BluetoothFindFirstRadio(&radio_params, &mut radio) };
    if radio_find.is_null() {
        return BluetoothStatus::default();
    }
    // SAFETY: closing handles just returned by `BluetoothFindFirstRadio`.
    unsafe {
        if !radio.is_null() {
            CloseHandle(radio);
        }
        BluetoothFindRadioClose(radio_find);
    }

    let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: 1,
        fReturnRemembered: 1,
        fReturnUnknown: 0,
        fReturnConnected: 1,
        fIssueInquiry: 0,
        cTimeoutMultiplier: 0,
        hRadio: ptr::null_mut(),
    };
    let mut info = BLUETOOTH_DEVICE_INFO {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };

    let mut devices = Vec::new();
    // SAFETY: `search` and `info` carry exact struct sizes; handle closed below.
    let find = unsafe { BluetoothFindFirstDevice(&search, &mut info) };
    if !find.is_null() {
        loop {
            let end = info
                .szName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szName.len());
            let name = String::from_utf16_lossy(info.szName.get(..end).unwrap_or(&[]))
                .trim()
                .to_string();
            // SAFETY: reading the `rgBytes` union field populated by Win32.
            let b = unsafe { info.Address.Anonymous.rgBytes };
            let address = format!(
                "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                b[5], b[4], b[3], b[2], b[1], b[0]
            );
            let display_name = if name.is_empty() {
                address.clone()
            } else {
                name
            };
            devices.push(BluetoothDevice {
                kind: classify_bluetooth_cod(info.ulClassofDevice)
                    .unwrap_or_else(|| classify_device_kind(None, None, &display_name)),
                address,
                name: display_name,
                paired: info.fRemembered != 0 || info.fAuthenticated != 0,
                connected: info.fConnected != 0,
                battery_percent: None,
            });
            // SAFETY: enumerating next device from valid handle.
            if unsafe { BluetoothFindNextDevice(find, &mut info) } == 0 {
                break;
            }
        }
        // SAFETY: closing enumeration handle once.
        unsafe { BluetoothFindDeviceClose(find) };
    }

    sort_devices(&mut devices);
    BluetoothStatus {
        available: true,
        powered: true,
        discovering: false,
        can_manage_inline: false,
        devices,
    }
}

pub(super) async fn status() -> BluetoothStatus {
    irori_core::task::spawn_blocking(status_sync)
        .await
        .unwrap_or_default()
}

pub(super) async fn disconnect(_address: &str) -> Result<()> {
    bail!(super::BluetoothFailure::Unavailable)
}

pub(super) async fn set_powered(_powered: bool) -> Result<()> {
    open_settings().await
}

pub(super) async fn set_discovery(_discovering: bool) -> Result<()> {
    Ok(())
}

pub(super) async fn connect(_address: &str) -> Result<()> {
    open_settings().await
}

pub(super) async fn pair_and_connect(_address: &str) -> Result<()> {
    open_settings().await
}

pub(super) async fn remove(_address: &str) -> Result<()> {
    open_settings().await
}

pub(super) async fn open_settings() -> Result<()> {
    let spec = irori_core::cmd_spec::CommandSpec::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg("ms-settings:bluetooth");
    irori_core_io::process::open_detached(&spec)
        .await
        .context("opening Windows Bluetooth settings")
}

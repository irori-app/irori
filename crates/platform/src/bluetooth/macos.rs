//! macOS Bluetooth backend using `/usr/sbin/system_profiler SPBluetoothDataType -json`
//! + 1-click launch of macOS System Settings Bluetooth pane.

use anyhow::{Result, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::{self, RunOptions};

use super::{BluetoothFailure, BluetoothStatus, parse_macos_bluetooth_json};

pub(super) async fn status() -> BluetoothStatus {
    let spec = CommandSpec::new("/usr/sbin/system_profiler").args(["SPBluetoothDataType", "-json"]);
    let Ok(out) = process::run(&spec, RunOptions::default()).await else {
        return BluetoothStatus::default();
    };
    if !out.success() {
        return BluetoothStatus::default();
    }
    parse_macos_bluetooth_json(&out.stdout)
}

pub(super) async fn disconnect(_address: &str) -> Result<()> {
    bail!(BluetoothFailure::Unavailable)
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
    let spec = CommandSpec::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.BluetoothSettings");
    irori_core_io::process::open_detached(&spec).await
}

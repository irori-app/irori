//! macOS Wi-Fi backend using `/usr/sbin/networksetup` and
//! `/usr/sbin/system_profiler SPAirPortDataType -json` (no external dylibs).

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::{self, RunOptions};

use super::{WifiFailure, WifiStatus, parse_macos_airport_json};

async fn wifi_device() -> Option<String> {
    let spec = CommandSpec::new("/usr/sbin/networksetup").arg("-listallhardwareports");
    let out = process::run(&spec, RunOptions::default()).await.ok()?;
    if !out.success() {
        return None;
    }
    let mut is_wifi = false;
    for line in out.stdout.lines() {
        let trimmed = line.trim();
        if let Some(port) = trimmed.strip_prefix("Hardware Port:") {
            let p = port.trim().to_ascii_lowercase();
            is_wifi = p.contains("wi-fi") || p.contains("airport");
        } else if is_wifi && let Some(dev) = trimmed.strip_prefix("Device:") {
            let dev = dev.trim();
            if !dev.is_empty() {
                return Some(dev.to_string());
            }
        }
    }
    None
}

pub(super) async fn status() -> WifiStatus {
    let spec = CommandSpec::new("/usr/sbin/system_profiler").args(["SPAirPortDataType", "-json"]);
    let Ok(out) = process::run(&spec, RunOptions::default()).await else {
        return WifiStatus::default();
    };
    if !out.success() {
        return WifiStatus::default();
    }
    let mut st = parse_macos_airport_json(&out.stdout);
    if let Some(dev) = wifi_device().await {
        let pwr = CommandSpec::new("/usr/sbin/networksetup").args(["-getairportpower", &dev]);
        if let Ok(p_out) = process::run(&pwr, RunOptions::default()).await
            && p_out.success()
        {
            st.available = true;
            st.enabled = p_out.stdout.to_ascii_lowercase().contains(": on");
        }
    }
    st
}

pub(super) async fn scan() -> Result<WifiStatus> {
    Ok(status().await)
}

pub(super) async fn set_enabled(enabled: bool) -> Result<()> {
    let dev = wifi_device().await.context(WifiFailure::NoAdapter)?;
    let spec = CommandSpec::new("/usr/sbin/networksetup").args([
        "-setairportpower",
        &dev,
        if enabled { "on" } else { "off" },
    ]);
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("networksetup: {}", out.error_summary());
    }
    Ok(())
}

pub(super) async fn connect(ssid: &str, password: Option<&str>) -> Result<()> {
    let dev = wifi_device().await.context(WifiFailure::NoAdapter)?;
    let mut spec =
        CommandSpec::new("/usr/sbin/networksetup").args(["-setairportnetwork", &dev, ssid]);
    if let Some(pass) = password.filter(|p| !p.is_empty()) {
        spec = spec.arg(pass);
    }
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("Could not join Wi-Fi network '{ssid}'");
    }
    Ok(())
}

pub(super) async fn disconnect() -> Result<()> {
    // Disassociate cleanly by cycling power off/on only if requested; macOS
    // removed `airport -z` in Sonoma 14.4+, so open System Settings as safe path.
    open_settings().await
}

pub(super) async fn forget(ssid: &str) -> Result<()> {
    let dev = wifi_device().await.context(WifiFailure::NoAdapter)?;
    let spec = CommandSpec::new("/usr/sbin/networksetup").args([
        "-removepreferredwirelessnetwork",
        &dev,
        ssid,
    ]);
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("Could not remove preferred network '{ssid}'");
    }
    Ok(())
}

pub(super) async fn open_settings() -> Result<()> {
    let spec = CommandSpec::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.wifi-settings-extension");
    irori_core_io::process::open_detached(&spec).await
}

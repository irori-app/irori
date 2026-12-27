//! Linux Wi-Fi backend via `org.freedesktop.NetworkManager` over `zbus` (`async-io`).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use ashpd::zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use ashpd::zbus::{Connection, Proxy};

use super::{
    WifiFailure, WifiNetwork, WifiStatus, band_from_freq_mhz, dedup_and_sort_networks,
    nm_key_mgmt_for_rsn,
};

const NM_SERVICE: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_AP_IFACE: &str = "org.freedesktop.NetworkManager.AccessPoint";
const DBUS_PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";
const NM_DEVICE_TYPE_WIFI: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
struct AccessPointInfo {
    ssid: String,
    strength: u8,
    freq: u32,
    flags: u32,
    wpa_flags: u32,
    rsn_flags: u32,
}

fn parse_ap_props(props: &HashMap<String, OwnedValue>) -> Option<AccessPointInfo> {
    let ssid_bytes = props
        .get("Ssid")
        .and_then(|v| Vec::<u8>::try_from(v.clone()).ok())?;
    let ssid = String::from_utf8_lossy(&ssid_bytes).trim().to_string();
    if ssid.is_empty() {
        return None;
    }
    let strength = props
        .get("Strength")
        .and_then(|v| u8::try_from(v).ok())
        .unwrap_or(0);
    let freq = props
        .get("Frequency")
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let flags = props
        .get("Flags")
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let wpa_flags = props
        .get("WpaFlags")
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let rsn_flags = props
        .get("RsnFlags")
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    Some(AccessPointInfo {
        ssid,
        strength,
        freq,
        flags,
        wpa_flags,
        rsn_flags,
    })
}

async fn fetch_ap_info(bus: &Connection, ap_path: &OwnedObjectPath) -> Option<AccessPointInfo> {
    let reply = bus
        .call_method(
            Some(NM_SERVICE),
            ap_path.as_ref(),
            Some(DBUS_PROPS_IFACE),
            "GetAll",
            &(NM_AP_IFACE,),
        )
        .await
        .ok()?;
    let props: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;
    parse_ap_props(&props)
}

async fn system_bus() -> Result<Connection> {
    Connection::system()
        .await
        .context("System D-Bus is unavailable")
        .context(WifiFailure::Unavailable)
}

async fn find_wifi_device(bus: &Connection) -> Result<Option<OwnedObjectPath>> {
    let nm = Proxy::new(bus, NM_SERVICE, NM_PATH, NM_SERVICE).await?;
    let devices: Vec<OwnedObjectPath> = nm.call("GetDevices", &()).await?;
    for path in devices {
        let dev = Proxy::new(
            bus,
            NM_SERVICE,
            path.clone(),
            "org.freedesktop.NetworkManager.Device",
        )
        .await?;
        if let Ok(kind) = dev.get_property::<u32>("DeviceType").await
            && kind == NM_DEVICE_TYPE_WIFI
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

async fn known_wifi_ssids(bus: &Connection) -> HashMap<String, OwnedObjectPath> {
    let mut out = HashMap::new();
    let Ok(settings) = Proxy::new(
        bus,
        NM_SERVICE,
        "/org/freedesktop/NetworkManager/Settings",
        "org.freedesktop.NetworkManager.Settings",
    )
    .await
    else {
        return out;
    };
    let Ok(paths): Result<Vec<OwnedObjectPath>, _> = settings.call("ListConnections", &()).await
    else {
        return out;
    };
    for path in paths {
        let Ok(conn) = Proxy::new(
            bus,
            NM_SERVICE,
            path.clone(),
            "org.freedesktop.NetworkManager.Settings.Connection",
        )
        .await
        else {
            continue;
        };
        let Ok(cfg): Result<HashMap<String, HashMap<String, OwnedValue>>, _> =
            conn.call("GetSettings", &()).await
        else {
            continue;
        };
        if let Some(wireless) = cfg.get("802-11-wireless")
            && let Some(raw_ssid) = wireless.get("ssid")
            && let Ok(bytes) = Vec::<u8>::try_from(raw_ssid.clone())
        {
            let ssid = String::from_utf8_lossy(&bytes).trim().to_string();
            if !ssid.is_empty() {
                out.insert(ssid, path);
            }
        }
    }
    out
}

pub(super) async fn status() -> WifiStatus {
    match status_inner().await {
        Ok(st) => st,
        Err(e) => {
            tracing::debug!("NetworkManager Wi-Fi unavailable: {e:#}");
            WifiStatus::default()
        }
    }
}

async fn status_inner() -> Result<WifiStatus> {
    let bus = system_bus().await?;
    let Some(dev_path) = find_wifi_device(&bus).await? else {
        return Ok(WifiStatus::default());
    };
    let nm = Proxy::new(&bus, NM_SERVICE, NM_PATH, NM_SERVICE).await?;
    let enabled: bool = nm.get_property("WirelessEnabled").await.unwrap_or(false);
    if !enabled {
        return Ok(WifiStatus {
            available: true,
            enabled: false,
            active_ssid: None,
            redacted_ssids: false,
            networks: Vec::new(),
        });
    }

    let wifi = Proxy::new(
        &bus,
        NM_SERVICE,
        dev_path.clone(),
        "org.freedesktop.NetworkManager.Device.Wireless",
    )
    .await?;
    let active_ap: Option<OwnedObjectPath> = wifi
        .get_property::<OwnedObjectPath>("ActiveAccessPoint")
        .await
        .ok()
        .filter(|p| p.as_str() != "/");

    let known_map = known_wifi_ssids(&bus).await;
    let known: HashSet<String> = known_map.keys().cloned().collect();
    let aps: Vec<OwnedObjectPath> = wifi
        .call("GetAllAccessPoints", &())
        .await
        .unwrap_or_default();

    let ap_infos =
        futures::future::join_all(aps.iter().map(|ap_path| fetch_ap_info(&bus, ap_path))).await;

    let mut active_ssid = None;
    let mut networks = Vec::with_capacity(aps.len());
    for (ap_path, info) in aps.into_iter().zip(ap_infos) {
        let Some(info) = info else {
            continue;
        };
        let secured = (info.flags & 0x1) != 0 || info.wpa_flags != 0 || info.rsn_flags != 0;
        let security = if !secured {
            "Open"
        } else if (info.rsn_flags & 0x400) != 0 {
            "WPA3"
        } else if info.rsn_flags != 0 {
            "WPA2"
        } else {
            "WPA"
        }
        .to_string();
        let connected = active_ap.as_ref() == Some(&ap_path);
        if connected {
            active_ssid = Some(info.ssid.clone());
        }
        let known_ap = known.contains(&info.ssid) || connected;
        networks.push(WifiNetwork {
            known: known_ap,
            ssid: info.ssid,
            signal_percent: info.strength.min(100),
            secured,
            security,
            band: band_from_freq_mhz(info.freq).to_string(),
            connected,
        });
    }

    Ok(WifiStatus {
        available: true,
        enabled: true,
        active_ssid,
        redacted_ssids: false,
        networks: dedup_and_sort_networks(networks),
    })
}

pub(super) async fn scan() -> Result<WifiStatus> {
    let bus = system_bus().await?;
    if let Some(dev_path) = find_wifi_device(&bus).await? {
        let wifi = Proxy::new(
            &bus,
            NM_SERVICE,
            dev_path,
            "org.freedesktop.NetworkManager.Device.Wireless",
        )
        .await?;
        let opts: HashMap<&str, Value<'_>> = HashMap::new();
        if let Err(err) = wifi.call::<_, _, ()>("RequestScan", &(opts,)).await {
            tracing::debug!("NetworkManager RequestScan failed: {err}");
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
    status_inner().await
}

pub(super) async fn set_enabled(enabled: bool) -> Result<()> {
    let bus = system_bus().await?;
    let nm = Proxy::new(&bus, NM_SERVICE, NM_PATH, NM_SERVICE).await?;
    nm.set_property("WirelessEnabled", enabled)
        .await
        .context("could not toggle Wi-Fi radio")?;
    Ok(())
}

async fn find_best_ap(
    bus: &Connection,
    dev_path: &OwnedObjectPath,
    target_ssid: &str,
) -> Option<(OwnedObjectPath, u32)> {
    let wifi = Proxy::new(
        bus,
        NM_SERVICE,
        dev_path.clone(),
        "org.freedesktop.NetworkManager.Device.Wireless",
    )
    .await
    .ok()?;
    let aps: Vec<OwnedObjectPath> = wifi.call("GetAllAccessPoints", &()).await.ok()?;
    let ap_infos =
        futures::future::join_all(aps.iter().map(|ap_path| fetch_ap_info(bus, ap_path))).await;
    let mut best: Option<(OwnedObjectPath, u8, u32)> = None;
    for (ap_path, info) in aps.into_iter().zip(ap_infos) {
        let Some(info) = info else {
            continue;
        };
        if info.ssid != target_ssid {
            continue;
        }
        if best.as_ref().is_none_or(|(_, s, _)| info.strength > *s) {
            best = Some((ap_path, info.strength, info.rsn_flags));
        }
    }
    best.map(|(p, _, rsn)| (p, rsn))
}

/// Wait for a NetworkManager `Connection.Active` object to finish activating
/// (`State == 2`) or fail/deactivate (`State == 4`) using its `StateChanged`
/// D-Bus signal (event-driven, bounded at 15s).
async fn wait_for_activation(bus: &Connection, active_path: &OwnedObjectPath) -> Result<()> {
    use futures::StreamExt as _;

    const NM_ACTIVE_STATE_ACTIVATED: u32 = 2;
    const NM_ACTIVE_STATE_DEACTIVATED: u32 = 4;

    let active = Proxy::new(
        bus,
        NM_SERVICE,
        active_path.clone(),
        "org.freedesktop.NetworkManager.Connection.Active",
    )
    .await?;
    let mut stream = active.receive_signal("StateChanged").await.ok();
    match active.get_property::<u32>("State").await {
        Ok(NM_ACTIVE_STATE_ACTIVATED) => return Ok(()),
        Ok(NM_ACTIVE_STATE_DEACTIVATED) => {
            bail!(WifiFailure::WrongPassword)
        }
        _ => {}
    }
    let wait_fut = async {
        if let Some(ref mut signals) = stream {
            while let Some(sig) = signals.next().await {
                if let Ok((state, _reason)) = sig.body().deserialize::<(u32, u32)>() {
                    if state == NM_ACTIVE_STATE_ACTIVATED {
                        return Ok(());
                    }
                    if state == NM_ACTIVE_STATE_DEACTIVATED {
                        bail!(WifiFailure::WrongPassword);
                    }
                }
            }
        }
        match active.get_property::<u32>("State").await {
            Ok(NM_ACTIVE_STATE_ACTIVATED) => Ok(()),
            _ => bail!(WifiFailure::WrongPassword),
        }
    };
    tokio::time::timeout(Duration::from_secs(15), wait_fut)
        .await
        .context("Timed out waiting for Wi-Fi connection")
        .context(WifiFailure::Timeout)?
}

async fn delete_connection_profile(bus: &Connection, path: &OwnedObjectPath) {
    if let Ok(conn) = Proxy::new(
        bus,
        NM_SERVICE,
        path.clone(),
        "org.freedesktop.NetworkManager.Settings.Connection",
    )
    .await
        && let Err(err) = conn.call::<_, _, ()>("Delete", &()).await
    {
        tracing::debug!("NetworkManager Delete connection failed: {err}");
    }
}

pub(super) async fn connect(ssid: &str, password: Option<&str>) -> Result<()> {
    let bus = system_bus().await?;
    let dev_path = find_wifi_device(&bus)
        .await?
        .context(WifiFailure::NoAdapter)?;
    let nm = Proxy::new(&bus, NM_SERVICE, NM_PATH, NM_SERVICE).await?;
    let known = known_wifi_ssids(&bus).await;

    // If a saved connection exists and no new password was supplied, activate it.
    if password.is_none()
        && let Some(conn_path) = known.get(ssid)
    {
        let root = ObjectPath::try_from("/")?;
        let active_path: OwnedObjectPath = nm
            .call(
                "ActivateConnection",
                &(conn_path.as_ref(), dev_path.as_ref(), root),
            )
            .await
            .context("NetworkManager could not activate saved Wi-Fi connection")?;
        wait_for_activation(&bus, &active_path).await?;
        return Ok(());
    }

    // Replace any stale saved profile for the same SSID when supplying a new password.
    if let Some(existing) = known.get(ssid) {
        delete_connection_profile(&bus, existing).await;
    }

    let ap_info = find_best_ap(&bus, &dev_path, ssid).await;
    let rsn_flags = ap_info.as_ref().map_or(0, |(_, rsn)| *rsn);

    let mut connection_section: HashMap<&str, Value<'_>> = HashMap::new();
    connection_section.insert("id", Value::from(ssid));
    connection_section.insert("type", Value::from("802-11-wireless"));

    let mut wifi_section: HashMap<&str, Value<'_>> = HashMap::new();
    wifi_section.insert("ssid", Value::from(ssid.as_bytes().to_vec()));
    wifi_section.insert("mode", Value::from("infrastructure"));

    let mut settings: HashMap<&str, HashMap<&str, Value<'_>>> = HashMap::new();
    settings.insert("connection", connection_section);
    settings.insert("802-11-wireless", wifi_section);

    if let Some(pass) = password.filter(|p| !p.is_empty()) {
        let mut sec: HashMap<&str, Value<'_>> = HashMap::new();
        sec.insert("key-mgmt", Value::from(nm_key_mgmt_for_rsn(rsn_flags)));
        sec.insert("psk", Value::from(pass));
        settings.insert("802-11-wireless-security", sec);
    }

    let root = ObjectPath::try_from("/")?;
    let specific: ObjectPath<'_> = ap_info.as_ref().map_or(root, |(p, _)| p.as_ref());
    let (conn_path, active_path): (OwnedObjectPath, OwnedObjectPath) = nm
        .call(
            "AddAndActivateConnection",
            &(settings, dev_path.as_ref(), specific),
        )
        .await
        .context("Wi-Fi connection failed")
        .context(WifiFailure::WrongPassword)?;

    if let Err(err) = wait_for_activation(&bus, &active_path).await {
        // Remove the newly created profile when authentication fails so retries
        // do not accumulate broken profiles.
        delete_connection_profile(&bus, &conn_path).await;
        return Err(err);
    }
    Ok(())
}

pub(super) async fn disconnect() -> Result<()> {
    let bus = system_bus().await?;
    let dev_path = find_wifi_device(&bus)
        .await?
        .context(WifiFailure::NoAdapter)?;
    let dev = Proxy::new(
        &bus,
        NM_SERVICE,
        dev_path,
        "org.freedesktop.NetworkManager.Device",
    )
    .await?;
    dev.call::<_, _, ()>("Disconnect", &())
        .await
        .context("could not disconnect Wi-Fi")?;
    Ok(())
}

pub(super) async fn forget(ssid: &str) -> Result<()> {
    let bus = system_bus().await?;
    let known = known_wifi_ssids(&bus).await;
    let Some(path) = known.get(ssid) else {
        bail!("No saved Wi-Fi profile for '{ssid}'");
    };
    let conn = Proxy::new(
        &bus,
        NM_SERVICE,
        path.clone(),
        "org.freedesktop.NetworkManager.Settings.Connection",
    )
    .await?;
    conn.call::<_, _, ()>("Delete", &())
        .await
        .context("could not delete saved Wi-Fi profile")?;
    Ok(())
}

pub(super) async fn open_settings() -> Result<()> {
    bail!(WifiFailure::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ap_props_extracts_all_fields_and_rejects_empty_ssid() {
        let mut props: HashMap<String, OwnedValue> = HashMap::new();
        props.insert(
            "Ssid".into(),
            Value::from(b"Irori-5G".to_vec()).try_into().unwrap(),
        );
        props.insert("Strength".into(), Value::from(82u8).try_into().unwrap());
        props.insert("Frequency".into(), Value::from(5180u32).try_into().unwrap());
        props.insert("Flags".into(), Value::from(1u32).try_into().unwrap());
        props.insert("WpaFlags".into(), Value::from(0u32).try_into().unwrap());
        props.insert("RsnFlags".into(), Value::from(0x400u32).try_into().unwrap());
        let parsed = parse_ap_props(&props).expect("valid AP props should parse");
        assert_eq!(parsed.ssid, "Irori-5G");
        assert_eq!(parsed.strength, 82);
        assert_eq!(parsed.freq, 5180);
        assert_eq!(parsed.flags, 1);
        assert_eq!(parsed.wpa_flags, 0);
        assert_eq!(parsed.rsn_flags, 0x400);

        props.insert(
            "Ssid".into(),
            Value::from(b"   ".to_vec()).try_into().unwrap(),
        );
        assert_eq!(parse_ap_props(&props), None);
    }
}

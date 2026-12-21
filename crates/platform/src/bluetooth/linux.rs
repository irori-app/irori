//! Linux Bluetooth backend via `org.bluez` over `zbus` (`async-io`).

use std::collections::HashMap;

use anyhow::{Context as _, Result, bail};
use ashpd::zbus::zvariant::{OwnedObjectPath, OwnedValue};
use ashpd::zbus::{Connection, Proxy};

use super::{
    BluetoothDevice, BluetoothFailure, BluetoothStatus, classify_device_kind, sort_devices,
};

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

async fn get_objects() -> Result<(Connection, Objects)> {
    let system = Connection::system()
        .await
        .context("The system bus can't be reached")
        .context(BluetoothFailure::Unavailable)?;
    let manager = Proxy::new(
        &system,
        "org.bluez",
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )
    .await
    .context("Bluetooth (BlueZ) isn't running")
    .context(BluetoothFailure::Unavailable)?;
    let objects: Objects = manager
        .call("GetManagedObjects", &())
        .await
        .context("Bluetooth (BlueZ) didn't answer")
        .context(BluetoothFailure::Unavailable)?;
    Ok((system, objects))
}

fn find_adapter(objects: &Objects) -> Option<(OwnedObjectPath, bool, bool)> {
    objects.iter().find_map(|(path, ifaces)| {
        let adapter = ifaces.get("org.bluez.Adapter1")?;
        let powered = adapter
            .get("Powered")
            .and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
            .unwrap_or(false);
        let discovering = adapter
            .get("Discovering")
            .and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
            .unwrap_or(false);
        Some((path.clone(), powered, discovering))
    })
}

fn find_device(objects: &Objects, address: &str) -> Option<OwnedObjectPath> {
    objects.iter().find_map(|(path, ifaces)| {
        let dev = ifaces.get("org.bluez.Device1")?;
        let found = String::try_from(dev.get("Address")?.try_clone().ok()?).ok()?;
        found.eq_ignore_ascii_case(address).then(|| path.clone())
    })
}

pub(super) async fn status() -> BluetoothStatus {
    let Ok((_, objects)) = get_objects().await else {
        return BluetoothStatus::default();
    };
    let Some((_, powered, discovering)) = find_adapter(&objects) else {
        return BluetoothStatus::default();
    };
    let mut devices = Vec::new();
    for ifaces in objects.values() {
        let Some(dev) = ifaces.get("org.bluez.Device1") else {
            continue;
        };
        let Some(address) = dev
            .get("Address")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
        else {
            continue;
        };
        let alias = dev
            .get("Alias")
            .or_else(|| dev.get("Name"))
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
            .unwrap_or_default();
        let paired = dev
            .get("Paired")
            .and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
            .unwrap_or(false);
        let connected = dev
            .get("Connected")
            .and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
            .unwrap_or(false);
        let name = alias.trim().to_string();
        // Skip unnamed raw BLE beacons unless paired/connected.
        if !paired && !connected && (name.is_empty() || name.eq_ignore_ascii_case(&address)) {
            continue;
        }
        let icon = dev
            .get("Icon")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok());
        let battery_percent = ifaces
            .get("org.bluez.Battery1")
            .and_then(|b| b.get("Percentage"))
            .and_then(|v| u8::try_from(v.try_clone().ok()?).ok())
            .map(|p| p.min(100));
        let display_name = if name.is_empty() {
            address.clone()
        } else {
            name
        };
        devices.push(BluetoothDevice {
            kind: classify_device_kind(icon.as_deref(), None, &display_name),
            address: address.to_ascii_uppercase(),
            name: display_name,
            paired,
            connected,
            battery_percent,
        });
    }
    sort_devices(&mut devices);
    BluetoothStatus {
        available: true,
        powered,
        discovering,
        can_manage_inline: true,
        devices,
    }
}

pub(super) async fn set_powered(powered: bool) -> Result<()> {
    let (system, objects) = get_objects().await?;
    let (adapter_path, _, _) = find_adapter(&objects).context(BluetoothFailure::NoAdapter)?;
    let adapter = Proxy::new(&system, "org.bluez", adapter_path, "org.bluez.Adapter1").await?;
    adapter
        .set_property("Powered", powered)
        .await
        .context("Could not toggle Bluetooth adapter")?;
    Ok(())
}

pub(super) async fn set_discovery(discovering: bool) -> Result<()> {
    let (system, objects) = get_objects().await?;
    let (adapter_path, _, currently) =
        find_adapter(&objects).context(BluetoothFailure::NoAdapter)?;
    if discovering == currently {
        return Ok(());
    }
    let adapter = Proxy::new(&system, "org.bluez", adapter_path, "org.bluez.Adapter1").await?;
    let method = if discovering {
        "StartDiscovery"
    } else {
        "StopDiscovery"
    };
    adapter
        .call::<_, _, ()>(method, &())
        .await
        .with_context(|| format!("BlueZ {method} failed"))?;
    Ok(())
}

pub(super) async fn connect(address: &str) -> Result<()> {
    let (system, objects) = get_objects().await?;
    let path = find_device(&objects, address).context("Bluetooth device not found")?;
    let device = Proxy::new(&system, "org.bluez", path, "org.bluez.Device1").await?;
    device
        .call::<_, _, ()>("Connect", &())
        .await
        .context("Could not connect Bluetooth device")
        .context(BluetoothFailure::ConnectFailed)?;
    Ok(())
}

pub(super) async fn disconnect(address: &str) -> Result<()> {
    let (system, objects) = get_objects().await?;
    let Some(path) = find_device(&objects, address) else {
        bail!("This device isn't connected over Bluetooth anymore");
    };
    let device = Proxy::new(&system, "org.bluez", path, "org.bluez.Device1").await?;
    device
        .call::<_, _, ()>("Disconnect", &())
        .await
        .context("Bluetooth didn't let the device go")?;
    Ok(())
}

pub(super) async fn pair_and_connect(address: &str) -> Result<()> {
    let (system, objects) = get_objects().await?;
    let path = find_device(&objects, address).context("Bluetooth device not found")?;
    let device = Proxy::new(&system, "org.bluez", path, "org.bluez.Device1").await?;
    let paired: bool = device.get_property("Paired").await.unwrap_or(false);
    if !paired {
        device
            .call::<_, _, ()>("Pair", &())
            .await
            .context("Bluetooth pairing failed")
            .context(BluetoothFailure::PairFailed)?;
    }
    if let Err(err) = device.set_property("Trusted", true).await {
        tracing::debug!("failed to mark Bluetooth device {address} trusted: {err}");
    }
    device
        .call::<_, _, ()>("Connect", &())
        .await
        .context("Paired, but connecting failed")
        .context(BluetoothFailure::ConnectFailed)?;
    Ok(())
}

pub(super) async fn remove(address: &str) -> Result<()> {
    let (system, objects) = get_objects().await?;
    let (adapter_path, _, _) = find_adapter(&objects).context(BluetoothFailure::NoAdapter)?;
    let dev_path = find_device(&objects, address).context("Bluetooth device not found")?;
    let adapter = Proxy::new(&system, "org.bluez", adapter_path, "org.bluez.Adapter1").await?;
    adapter
        .call::<_, _, ()>("RemoveDevice", &(dev_path.as_ref(),))
        .await
        .context("Could not remove Bluetooth device")?;
    Ok(())
}

pub(super) async fn open_settings() -> Result<()> {
    bail!(BluetoothFailure::Unavailable)
}

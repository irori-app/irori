//! Linux Bluetooth backend via `org.bluez` over `zbus` (`async-io`).

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use ashpd::zbus::zvariant::{OwnedObjectPath, OwnedValue};
use ashpd::zbus::{Connection, Proxy};
use futures::lock::Mutex;

use super::{
    BluetoothDevice, BluetoothFailure, BluetoothStatus, classify_device_kind, sort_devices,
};

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

// BlueZ assigns a discovery session to the D-Bus sender. Keep the owning
// proxy (and thus the connection and exact adapter) until StopDiscovery.
static DISCOVERY: Mutex<Option<Discovery>> = Mutex::new(None);

#[derive(Clone)]
struct Discovery {
    adapter: Proxy<'static>,
}

async fn get_objects() -> Result<(Connection, Objects)> {
    let system = Connection::system()
        .await
        .context("The system bus can't be reached")
        .context(BluetoothFailure::Unavailable)?;
    let objects = managed_objects(&system).await?;
    Ok((system, objects))
}

async fn managed_objects(system: &Connection) -> Result<Objects> {
    let manager = Proxy::new(
        system,
        "org.bluez",
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )
    .await
    .context("Bluetooth (BlueZ) isn't running")
    .context(BluetoothFailure::Unavailable)?;
    manager
        .call("GetManagedObjects", &())
        .await
        .context("Bluetooth (BlueZ) didn't answer")
        .context(BluetoothFailure::Unavailable)
}

fn find_adapter(
    objects: &Objects,
    scanning_on: Option<&str>,
) -> Option<(OwnedObjectPath, bool, bool)> {
    // ObjectManager returns a map in arbitrary order. Prefer a powered
    // adapter, with a stable tie-breaker across snapshots.
    objects
        .iter()
        .filter(|(path, _)| scanning_on.is_none_or(|active| active == path.as_str()))
        .filter_map(|(path, ifaces)| {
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
        .min_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)))
}

fn find_device(objects: &Objects, address: &str) -> Option<OwnedObjectPath> {
    objects.iter().find_map(|(path, ifaces)| {
        let dev = ifaces.get("org.bluez.Device1")?;
        let found = String::try_from(dev.get("Address")?.try_clone().ok()?).ok()?;
        found.eq_ignore_ascii_case(address).then(|| path.clone())
    })
}

pub(super) async fn status() -> BluetoothStatus {
    let session = DISCOVERY.lock().await.clone();
    let snapshot = match &session {
        Some(owner) => managed_objects(owner.adapter.connection()).await,
        None => get_objects().await.map(|(_, objects)| objects),
    };
    match snapshot {
        Ok(objects) => status_from_objects(
            &objects,
            session.as_ref().map(|owner| owner.adapter.path().as_str()),
        ),
        Err(err) => {
            tracing::debug!("Bluetooth status unavailable: {err:#}");
            unavailable()
        }
    }
}

fn unavailable() -> BluetoothStatus {
    // Linux has no open_settings fallback. Keep the unavailable state
    // distinct from the native-settings action on Windows and macOS.
    BluetoothStatus {
        can_manage_inline: true,
        ..BluetoothStatus::default()
    }
}

fn status_from_objects(objects: &Objects, scanning_on: Option<&str>) -> BluetoothStatus {
    let Some((_, powered, discovering)) = find_adapter(objects, scanning_on) else {
        return unavailable();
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
        let name = ["Alias", "Name"].into_iter().find_map(|key| {
            let value = String::try_from(dev.get(key)?.try_clone().ok()?).ok()?;
            let name = value.trim();
            (!name.is_empty() && !name.eq_ignore_ascii_case(&address)).then(|| name.to_owned())
        });
        let paired = dev
            .get("Paired")
            .and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
            .unwrap_or(false);
        let connected = dev
            .get("Connected")
            .and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
            .unwrap_or(false);
        // Skip unnamed raw BLE beacons unless paired/connected.
        if !paired && !connected && name.is_none() {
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
        let display_name = name.unwrap_or_else(|| address.clone());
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
    let (adapter_path, _, _) = find_adapter(&objects, None).context(BluetoothFailure::NoAdapter)?;
    let adapter = Proxy::new(&system, "org.bluez", adapter_path, "org.bluez.Adapter1").await?;
    adapter
        .set_property("Powered", powered)
        .await
        .context("Could not toggle Bluetooth adapter")?;
    Ok(())
}

async fn start_discovery() -> Result<Discovery> {
    let system = ashpd::zbus::connection::Builder::system()?
        .method_timeout(Duration::from_secs(10))
        .build()
        .await
        .context(BluetoothFailure::Unavailable)?;
    let objects = managed_objects(&system).await?;
    let (path, powered, _) = find_adapter(&objects, None).context(BluetoothFailure::NoAdapter)?;
    if !powered {
        bail!(BluetoothFailure::Unavailable);
    }
    // Discovering is adapter-wide. Even when another client is scanning,
    // acquire our own session so their exit cannot end our scan.
    let adapter = Proxy::new_owned(system, "org.bluez", path, "org.bluez.Adapter1").await?;
    adapter
        .call::<_, _, ()>("StartDiscovery", &())
        .await
        .context("BlueZ StartDiscovery failed")?;
    Ok(Discovery { adapter })
}

async fn update_discovery<T>(
    session: &mut Option<T>,
    enable: bool,
    start: impl AsyncFnOnce() -> Result<T>,
    stop: impl AsyncFnOnce(T) -> Result<()>,
) -> Result<()> {
    if enable {
        if session.is_none() {
            *session = Some(start().await?);
        }
    } else if let Some(owner) = session.take() {
        // Release the sender even when BlueZ has restarted or the radio
        // disappeared, so the next attempt always gets a fresh connection.
        stop(owner).await?;
    }
    Ok(())
}

pub(super) async fn set_discovery(discovering: bool) -> Result<()> {
    let mut session = DISCOVERY.lock().await;
    update_discovery(&mut session, discovering, start_discovery, async |owner| {
        owner
            .adapter
            .call::<_, _, ()>("StopDiscovery", &())
            .await
            .context("BlueZ StopDiscovery failed")
    })
    .await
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
    let (adapter_path, _, _) = find_adapter(&objects, None).context(BluetoothFailure::NoAdapter)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use ashpd::zbus::zvariant::Str;

    #[test]
    fn scan_operations_can_run_on_backend_workers() {
        fn require_send(_: impl Future + Send) {}
        require_send(set_discovery(true));
        require_send(status());
    }

    #[test]
    fn discovery_retains_the_same_owner_and_ignores_unowned_stops() -> Result<()> {
        async_io::block_on(async {
            let mut session = None;
            let mut started = 0;
            let mut stopped = Vec::new();
            for enabled in [false, true, true, false, false, true, false] {
                update_discovery(
                    &mut session,
                    enabled,
                    async || {
                        started += 1;
                        Ok(started)
                    },
                    async |id| {
                        stopped.push(id);
                        Ok(())
                    },
                )
                .await?;
                assert_eq!(session.is_some(), enabled);
            }
            assert_eq!(started, 2);
            assert_eq!(stopped, [1, 2]);
            Ok(())
        })
    }

    #[test]
    fn failed_start_or_stop_leaves_discovery_retryable() -> Result<()> {
        async_io::block_on(async {
            let mut session: Option<u8> = None;
            assert!(
                update_discovery(
                    &mut session,
                    true,
                    async || bail!("offline"),
                    async |_| Ok(())
                )
                .await
                .is_err()
            );
            assert!(session.is_none());
            update_discovery(&mut session, true, async || Ok(1), async |_| Ok(())).await?;
            assert!(
                update_discovery(
                    &mut session,
                    false,
                    async || Ok(2),
                    async |_| bail!("removed")
                )
                .await
                .is_err()
            );
            assert!(session.is_none());
            update_discovery(&mut session, true, async || Ok(3), async |_| Ok(())).await?;
            assert_eq!(session, Some(3));
            Ok(())
        })
    }

    fn adapter(objects: &mut Objects, path: &str, powered: bool) -> Result<()> {
        objects.insert(
            OwnedObjectPath::try_from(path)?,
            HashMap::from([(
                "org.bluez.Adapter1".into(),
                HashMap::from([
                    ("Powered".into(), powered.into()),
                    ("Discovering".into(), true.into()),
                ]),
            )]),
        );
        Ok(())
    }

    #[test]
    fn powered_adapter_wins_regardless_of_map_order() -> Result<()> {
        let mut objects = Objects::new();
        adapter(&mut objects, "/org/bluez/hci0", false)?;
        adapter(&mut objects, "/org/bluez/hci2", true)?;
        adapter(&mut objects, "/org/bluez/hci1", true)?;
        let (selected, powered, _) = find_adapter(&objects, None).context("adapter missing")?;
        assert!(powered);
        assert_eq!(selected.as_str(), "/org/bluez/hci1");
        // A newly powered adapter must not mask the loss of our adapter.
        assert!(!status_from_objects(&objects, Some("/org/bluez/hci0")).powered);
        assert!(!status_from_objects(&objects, Some("/org/bluez/hci3")).available);
        Ok(())
    }

    #[test]
    fn missing_linux_adapter_never_offers_unsupported_os_settings() {
        let status = status_from_objects(&Objects::new(), None);
        assert!(!status.available && status.can_manage_inline);
    }

    #[test]
    fn device_appears_as_soon_as_bluez_resolves_its_name() -> Result<()> {
        let mut objects = Objects::new();
        adapter(&mut objects, "/org/bluez/hci0", true)?;
        let device = OwnedObjectPath::try_from("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF")?;
        let address = "AA:BB:CC:DD:EE:FF";
        let mut props = HashMap::from([
            ("Address".into(), OwnedValue::from(Str::from(address))),
            ("Alias".into(), OwnedValue::from(Str::from(address))),
        ]);
        objects.insert(
            device.clone(),
            HashMap::from([("org.bluez.Device1".into(), props.clone())]),
        );
        assert!(status_from_objects(&objects, None).devices.is_empty());
        props.insert("Name".into(), Str::from("New controller").into());
        objects.insert(device, HashMap::from([("org.bluez.Device1".into(), props)]));
        let status = status_from_objects(&objects, Some("/org/bluez/hci0"));
        let pad = status.devices.first().context("missing new device")?;
        assert_eq!(pad.name, "New controller");
        assert!(!pad.paired && !pad.connected);
        Ok(())
    }
}

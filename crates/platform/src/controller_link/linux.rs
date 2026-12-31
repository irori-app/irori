//! InputPlumber's system bus interface. Never enable ManageAllDevices.
use super::{Change, Snapshot};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use zbus::{
    Connection, Proxy,
    fdo::{DBusProxy, ObjectManagerProxy},
    names::BusName,
};

const NAME: &str = "org.shadowblip.InputPlumber";
const COMPOSITE: &str = "org.shadowblip.Input.CompositeDevice";
const ROOT: &str = "/org/shadowblip/InputPlumber";

async fn connect() -> Result<Connection> {
    let bus = Connection::system().await?;
    ensure!(
        DBusProxy::new(&bus)
            .await?
            .name_has_owner(BusName::try_from(NAME)?)
            .await?,
        "InputPlumber unavailable"
    );
    Ok(bus)
}
async fn managed(bus: &Connection) -> Result<Vec<(String, Proxy<'_>)>> {
    let all = ObjectManagerProxy::builder(bus)
        .destination(NAME)?
        .path(ROOT)?
        .build()
        .await?
        .get_managed_objects()
        .await?;
    let mut devices = Vec::new();
    for (path, interfaces) in all {
        if !interfaces.keys().any(|key| key.as_str() == COMPOSITE) {
            continue;
        }
        let proxy = Proxy::new(bus, NAME, path, COMPOSITE).await?;
        let id: String = proxy.get_property("PersistentId").await?;
        devices.push((id, proxy));
    }
    Ok(devices)
}

fn stable(id: &str) -> bool {
    !id.trim().is_empty()
        && !id.starts_with('/')
        && id.len() <= 256
        && !id.chars().any(char::is_control)
}

async fn device<'a>(bus: &'a Connection, selection: &str) -> Result<(String, Proxy<'a>)> {
    let mut matches = managed(bus)
        .await?
        .into_iter()
        .filter(|(id, _)| selection.is_empty() || id == selection);
    let (id, proxy) = matches.next().context("no managed controller")?;
    ensure!(
        stable(&id) && matches.next().is_none(),
        "ambiguous controller"
    );
    Ok((id, proxy))
}

async fn target_types(bus: &Connection, p: &Proxy<'_>) -> Result<Vec<String>> {
    let paths: Vec<String> = p.get_property("TargetDevices").await?;
    let mut targets = Vec::new();
    for path in paths {
        let target = Proxy::new(bus, NAME, path, "org.shadowblip.Input.Target").await?;
        let kind: String = target.get_property("DeviceType").await?;
        if kind != "dbus" {
            targets.push(kind)
        }
    }
    ensure!(!targets.is_empty(), "no active output");
    targets.sort();
    Ok(targets)
}

fn normalize(yaml: &str) -> Result<String> {
    ensure!(yaml.len() <= 512 * 1024, "profile too large");
    let mut profile: Value = serde_yaml_ng::from_str(yaml)?;
    profile.sort_all_objects();
    ensure!(
        profile["kind"] == "DeviceProfile"
            && profile["version"] == 1
            && profile["mapping"].is_array(),
        "unsupported device profile"
    );
    Ok(serde_json::to_string(&profile)?)
}
async fn snapshot(bus: &Connection, p: &Proxy<'_>, id: String) -> Result<Snapshot> {
    let raw: String = p.call("GetProfileYaml", &()).await?;
    Ok(Snapshot {
        device: id,
        profile: normalize(&raw)?,
        outputs: target_types(bus, p).await?,
    })
}

fn desired(
    before: &Snapshot,
    configuration: &str,
    output: &str,
    caps: &[String],
    supported: &[String],
) -> Result<Snapshot> {
    let mut next: Value = serde_json::from_str(configuration)?;
    let mut outputs = before.outputs.clone();
    let mut needs = Vec::new();
    for row in next["mapping"].as_array().context("empty mapping")? {
        let pad = &row["source_event"]["gamepad"];
        let cap = if let Some(button) = pad["button"].as_str() {
            format!("Gamepad:Button:{button}")
        } else if let Some(axis) = pad["axis"]["name"].as_str() {
            format!("Gamepad:Axis:{axis}")
        } else {
            format!(
                "Gamepad:Trigger:{}",
                pad["trigger"]["name"].as_str().context("trigger")?
            )
        };
        ensure!(caps.contains(&cap), "unsupported control");
        for event in row["target_events"].as_array().context("missing targets")? {
            for kind in ["keyboard", "mouse"] {
                if event.get(kind).is_some() {
                    needs.push(kind)
                }
            }
        }
    }
    if !output.is_empty() {
        ensure!(
            matches!(output, "xb360" | "ds5" | "deck" | "xbox-series")
                && supported.iter().any(|x| x == output),
            "unsupported target"
        );
        outputs.retain(|k| {
            matches!(
                k.as_str(),
                "keyboard" | "mouse" | "touchpad" | "touchscreen"
            )
        });
        outputs.push(output.to_owned());
    }
    for kind in needs {
        if !outputs.iter().any(|x| x == kind) {
            outputs.push(kind.to_owned())
        }
    }
    outputs.sort();
    ensure!(
        outputs
            .iter()
            .chain(&before.outputs)
            .all(|k| supported.contains(k)),
        "unsupported output"
    );
    if outputs != before.outputs {
        next["target_devices"] = serde_json::to_value(&outputs)?;
    }
    next.sort_all_objects();
    Ok(Snapshot {
        device: before.device.clone(),
        profile: serde_json::to_string(&next)?,
        outputs,
    })
}

pub(super) async fn inspect(link: &str, configuration: &str, output: &str) -> Result<Change> {
    let bus = connect().await?;
    let (id, p) = device(&bus, link).await?;
    let before = snapshot(&bus, &p, id).await?;
    let caps: Vec<String> = p.get_property("Capabilities").await?;
    let supported = available(&bus).await?;
    let after = desired(&before, configuration, output, &caps, &supported)?;
    Ok(Change { before, after })
}

async fn available(bus: &Connection) -> Result<Vec<String>> {
    let manager = Proxy::new(
        bus,
        NAME,
        "/org/shadowblip/InputPlumber/Manager",
        "org.shadowblip.InputManager",
    )
    .await?;
    Ok(manager.get_property("SupportedTargetDeviceIds").await?)
}

pub(super) async fn choices() -> Result<super::Choices> {
    let bus = connect().await?;
    let mut targets = Vec::new();
    let mut capabilities = std::collections::BTreeMap::new();
    for (id, proxy) in managed(&bus).await? {
        if stable(&id) {
            let name: String = proxy.get_property("Name").await.unwrap_or_default();
            if let Ok(caps) = proxy.get_property::<Vec<String>>("Capabilities").await {
                capabilities.insert(id.clone(), caps);
            }
            targets.push((id, name));
        }
    }
    targets.sort();
    ensure!(
        targets.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "ambiguous controller"
    );
    Ok(super::Choices {
        targets,
        capabilities,
        outputs: available(&bus).await?,
    })
}

pub(super) async fn read(expected: &Snapshot) -> Result<Snapshot> {
    let bus = connect().await?;
    let (id, p) = device(&bus, &expected.device).await?;
    snapshot(&bus, &p, id).await
}

pub(super) async fn set(from: &Snapshot, state: &Snapshot) -> Result<()> {
    let bus = connect().await?;
    let (_, p) = device(&bus, &state.device).await?;
    ensure!(
        snapshot(&bus, &p, state.device.clone()).await? == *from,
        super::Occupied
    );
    let config: Value = serde_json::from_str(&state.profile)?;
    // A previous profile without target_devices inherits the *current* outputs.
    // Explicitly put those back before loading the unmodified prior profile.
    if config.get("target_devices").is_none() && target_types(&bus, &p).await? != state.outputs {
        p.call::<_, _, ()>("SetTargetDevices", &(&state.outputs,))
            .await?;
    }
    p.call::<_, _, ()>("LoadProfileFromYaml", &(state.profile.as_str(),))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_ignores_ephemeral_and_invalid_ids() {
        for id in [
            "",
            "  ",
            "/org/shadowblip/InputPlumber/CompositeDevice0",
            "pad\n2",
        ] {
            assert!(!stable(id));
        }
        assert!(stable("045E:028E-1"));
    }

    #[test]
    fn profile_order_does_not_affect_ownership() {
        let yaml = "version: 1\nkind: DeviceProfile\nname: Test\nmapping: []";
        let json = r#"{"mapping":[],"name":"Test","kind":"DeviceProfile","version":1}"#;
        assert_eq!(normalize(yaml).unwrap(), normalize(json).unwrap());
    }
    #[test]
    fn swaps_preserve_auxiliary_outputs_and_require_capabilities() {
        let orig = Snapshot {
            device: "physical".into(),
            profile: String::new(),
            outputs: vec!["keyboard".into(), "xb360".into()],
        };
        let config = r#"{"mapping":[{"source_event":{"gamepad":{"button":"East"}},"target_events":[{"mouse":{"button":"Left"}}]}]}"#;
        let supported = ["ds5", "mouse", "xb360", "keyboard"].map(str::to_owned);
        assert!(desired(&orig, config, "ds5", &[], &supported).is_err());
        let out = desired(
            &orig,
            config,
            "ds5",
            &["Gamepad:Button:East".into()],
            &supported,
        )
        .unwrap();
        assert_eq!(out.outputs, ["ds5", "keyboard", "mouse"]);
        assert!(normalize("null").is_err());
    }
}

//! OpenJoystickDriver 0.9.3 local protocol (ojd-sdk-rs 0.2). Use the signed
//! application's grant only. No token files, WebSocket or network controller.
use super::{Change, Snapshot};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};
const API: &str = "openjoystickdriver/v1alpha7";

async fn receive(stream: &mut BufReader<UnixStream>, kind: &str) -> Result<Value> {
    let mut line = Vec::new();
    stream.take(65537).read_until(b'\n', &mut line).await?;
    ensure!(
        line.len() <= 65536 && line.last() == Some(&b'\n'),
        "invalid OJD frame"
    );
    let msg: Value = serde_json::from_slice(&line)?;
    if kind == "Controller" {
        ensure!(
            msg["type"] == "ADDED"
                && msg["object"]["apiVersion"] == API
                && msg["object"]["kind"] == kind,
            "invalid controller event"
        );
        return Ok(msg["object"].clone());
    }
    ensure!(
        msg["apiVersion"] == API && msg["kind"] == kind,
        "OJD protocol or access mismatch"
    );
    Ok(msg)
}

async fn send(stream: &mut BufReader<UnixStream>, mut msg: Value) -> Result<()> {
    msg["apiVersion"] = json!(API);
    let mut bytes = serde_json::to_vec(&msg)?;
    bytes.push(b'\n');
    stream.get_mut().write_all(&bytes).await?;
    Ok(())
}

async fn request(path: &Path, msg: Value, kind: &str) -> Result<Value> {
    let mut stream = BufReader::new(UnixStream::connect(path).await?);
    receive(&mut stream, "Challenge").await?;
    send(&mut stream,json!({"kind":"Hello","scopes":["Read","Control"],"client":{"name":"Irori","version":env!("CARGO_PKG_VERSION")}})).await?;
    let reply = receive(&mut stream, "Welcome").await?;
    let scopes = reply["scopes"].as_array().context("no grant")?;
    ensure!(
        scopes.contains(&json!("Read")) && scopes.contains(&json!("Control")),
        "missing grant"
    );
    send(&mut stream, msg).await?;
    receive(&mut stream, kind).await
}

#[cfg(target_os = "macos")]
async fn socket() -> Result<std::path::PathBuf> {
    let bundled = Path::new("/Applications/OpenJoystickDriver.app/Contents/MacOS/ojd");
    let cli = if tokio::fs::try_exists(bundled).await? {
        bundled.to_owned()
    } else {
        irori_core_io::host::find_program("ojd")
            .await
            .context("ojd unavailable")?
    };
    let out = tokio::process::Command::new(cli)
        .args(["--json", "access", "status"])
        .kill_on_drop(true)
        .output()
        .await?;
    ensure!(
        out.status.success() && out.stdout.len() <= 65536,
        "OJD disabled"
    );
    let status: Value = serde_json::from_slice(&out.stdout)?;
    ensure!(status["enabled"] != false, "OJD endpoint disabled");
    let path = Path::new(
        status["socketPath"]
            .as_str()
            .context("OJD endpoint disabled")?,
    );
    ensure!(path.is_absolute(), "invalid socket");
    Ok(path.to_owned())
}
#[cfg(target_os = "macos")]
async fn list() -> Result<Vec<Value>> {
    let msg = request(
        &socket().await?,
        json!({"kind":"Subscription","stream":"Profiles"}),
        "Profiles",
    )
    .await?;
    Ok(msg["profiles"]
        .as_array()
        .context("invalid profiles")?
        .clone())
}

#[cfg(target_os = "macos")]
pub(super) async fn choices() -> Result<super::Choices> {
    Ok(profile_choices(&list().await?))
}

fn profile_choices(rows: &[Value]) -> super::Choices {
    let mut targets = Vec::new();
    for row in rows {
        let (Some(id), Some(name), Some(model)) = (
            row["id"].as_str(),
            row["name"].as_str(),
            row["model"].as_str(),
        ) else {
            continue;
        };
        if !id.is_empty() && !model.is_empty() && !name.is_empty() {
            targets.push((id.to_owned(), format!("{name} · {model}")));
        }
    }
    super::Choices {
        targets,
        ..Default::default()
    }
}

fn current(rows: &[Value], model: &str) -> Result<Snapshot> {
    let mut active = rows
        .iter()
        .filter(|v| v["model"] == model && v["isActive"] == true);
    let id = active
        .next()
        .map(|p| p["id"].as_str().context("missing id"))
        .transpose()?
        .unwrap_or_default();
    ensure!(active.next().is_none(), super::Occupied);
    Ok(Snapshot {
        device: model.to_owned(),
        profile: id.to_owned(),
        outputs: Vec::new(),
    })
}
fn select(rows: &[Value], link: &str) -> Result<Change> {
    ensure!(!link.trim().is_empty(), "link required");
    let mut matches = rows.iter().filter(|p| p["id"] == link || p["name"] == link);
    let selected = matches.next().context("profile missing")?;
    ensure!(matches.next().is_none(), "ambiguous profile name");
    let model = selected["model"].as_str().context("model missing")?;
    let id = selected["id"].as_str().context("id missing")?;
    ensure!(!id.is_empty() && !model.is_empty(), "unknown profile");
    let before = current(rows, model)?;
    let after = Snapshot {
        profile: id.to_owned(),
        ..before.clone()
    };
    Ok(Change { before, after })
}
fn validate_controller(device: &Value, model: &str) -> Result<()> {
    let vendor = device["vendorID"].as_u64().context("missing vendor")?;
    let product = device["productID"].as_u64().context("missing product")?;
    ensure!(
        format!("{vendor:04X}:{product:04X}").eq_ignore_ascii_case(model),
        "controller model mismatch"
    );
    ensure!(
        device["ownedByAnotherClient"] == false
            && device["holdsExclusively"] == false
            && device["alsoListedBySystem"] == false,
        super::Occupied
    );
    ensure!(
        device["session"] == "Active" && device["waitsForGuidePress"] == false,
        "inactive controller"
    );
    Ok(())
}

#[cfg(target_os = "macos")]
async fn verify_model(model: &str) -> Result<()> {
    let device = request(
        &socket().await?,
        json!({"kind":"Subscription","stream":"Controllers"}),
        "Controller",
    )
    .await?;
    validate_controller(&device, model)
}

#[cfg(target_os = "macos")]
pub(super) async fn inspect(link: &str, _: &str, _: &str) -> Result<Change> {
    let change = select(&list().await?, link)?;
    verify_model(&change.before.device).await?;
    Ok(change)
}
#[cfg(target_os = "macos")]
pub(super) async fn read(expected: &Snapshot) -> Result<Snapshot> {
    verify_model(&expected.device).await?;
    current(&list().await?, &expected.device)
}
#[cfg(target_os = "macos")]
pub(super) async fn set(from: &Snapshot, state: &Snapshot) -> Result<()> {
    let rows = list().await?;
    ensure!(current(&rows, &state.device)? == *from, super::Occupied);
    let (action, id) = if state.profile.is_empty() {
        ("Deactivate", from.profile.clone())
    } else {
        ("Activate", state.profile.clone())
    };
    ensure!(
        rows.iter()
            .any(|r| r["id"] == id && r["model"] == state.device),
        "missing profile"
    );
    let reply = request(
        &socket().await?,
        json!({"kind":"ProfileRequest","action":action,"profile":id}),
        "ProfileResult",
    )
    .await?;
    ensure!(reply["profile"]["id"] == id, "unexpected profile");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_uses_ids_for_repeated_names_and_ignores_incomplete_profiles() {
        let rows = [
            json!({"id":"1","name":"Racing","model":"045E:028E"}),
            json!({"id":"2","name":"Racing","model":"054C:05C4"}),
            json!({"id":"3","name":"Racing"}),
        ];
        let choices = profile_choices(&rows);
        assert_eq!(choices.targets.len(), 2);
        assert_eq!(choices.targets[1].1, "Racing · 054C:05C4");
        assert_eq!(
            select(&rows, &choices.targets[1].0).unwrap().after.device,
            "054C:05C4"
        );
    }

    #[test]
    fn rejects_wrong_model_and_duplicate_system_input() {
        let mut device = json!({"vendorID":1118,"productID":654,"session":"Active","ownedByAnotherClient":false,"holdsExclusively":false,"alsoListedBySystem":false,"waitsForGuidePress":false});
        assert!(validate_controller(&device, "045e:028e").is_ok());
        assert!(validate_controller(&device, "0000:0000").is_err());
        device["alsoListedBySystem"] = json!(true);
        assert!(validate_controller(&device, "045e:028e").is_err());
    }
    #[test]
    fn rejects_multiple_active_scopes() {
        let mut rows = vec![
            json!({"id":"a","model":"test","isActive":true}),
            json!({"name":"Racing","id":"b","model":"test","isActive":false}),
        ];
        let c = select(&rows, "Racing").unwrap();
        assert_eq!(c.before.profile, "a");
        assert_eq!(c.after.profile, "b");
        rows.push(json!({"id":"c","model":"test","isActive":true}));
        assert!(select(&rows, "Racing").is_err());
    }
    #[tokio::test]
    async fn signed_client_protocol() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("ojd");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let serve = async {
            let mut stream = BufReader::new(listener.accept().await.unwrap().0);
            send(&mut stream, json!({"kind":"Challenge","nonce":"test"}))
                .await
                .unwrap();
            let hello = receive(&mut stream, "Hello").await.unwrap();
            assert!(hello.get("proof").is_none());
            send(
                &mut stream,
                json!({"kind":"Welcome","scopes":["Read","Control"]}),
            )
            .await
            .unwrap();
            let req = receive(&mut stream, "ProfileRequest").await.unwrap();
            assert_eq!(req["action"], "Activate");
            send(
                &mut stream,
                json!({"kind":"ProfileResult","profile":{"id":"abc"}}),
            )
            .await
            .unwrap();
        };
        let req = request(
            &path,
            json!({"kind":"ProfileRequest","action":"Activate","profile":"abc"}),
            "ProfileResult",
        );
        let (_, answer) = tokio::join!(serve, req);
        assert_eq!(answer.unwrap()["profile"]["id"], "abc");
    }
}

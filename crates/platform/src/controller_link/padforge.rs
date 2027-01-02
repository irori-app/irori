//! PadForge.Control's Commands tier. An unpinned named profile cannot be
//! restored by deactivate, so never take ownership of one.
use super::{Change, Snapshot};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

pub(super) fn state(line: &str, link: &str) -> Result<Snapshot> {
    let root: Value = serde_json::from_str(line.strip_prefix("ok ").context("no state")?)?;
    ensure!(
        matches!(root["engine"].as_str(), Some("running" | "idle"))
            && root["automation"]["on"] == true,
        "PadForge unavailable"
    );
    let p = &root["profile"];
    let id = p["id"].as_str().unwrap_or_default();
    let name = p["name"].as_str().unwrap_or_default();
    let profile = if p["pinned"].as_bool().context("unknown pin")? {
        ensure!(
            id.eq_ignore_ascii_case(link) || name.eq_ignore_ascii_case(link),
            super::Occupied
        );
        link.to_owned()
    } else {
        ensure!(
            (name.is_empty() || name.eq_ignore_ascii_case("default"))
                && (id.is_empty() || id == "00000000-0000-0000-0000-000000000000"),
            super::Occupied
        );
        String::new()
    };
    Ok(Snapshot {
        device: link.to_owned(),
        profile,
        outputs: Vec::new(),
    })
}

pub(super) fn prepare(line: &str, link: &str) -> Result<Change> {
    ensure!(
        !link.trim().is_empty()
            && link == link.trim()
            && link.len() <= 256
            && !link.chars().any(char::is_control),
        "invalid PadForge link"
    );
    let before = state(line, link)?;
    let root: Value = serde_json::from_str(line.strip_prefix("ok ").context("no state")?)?;
    ensure!(
        root["controllers"].as_array().is_some_and(|slots| slots
            .iter()
            .any(|slot| slot["on"] == true && slot["online"].as_u64().is_some_and(|n| n > 0))),
        "no live PadForge controller"
    );
    ensure!(before.profile.is_empty(), super::Occupied);
    let after = Snapshot {
        profile: link.to_owned(),
        ..before.clone()
    };
    Ok(Change { before, after })
}

pub(super) fn command(state: &Snapshot) -> Result<String> {
    if state.profile.is_empty() {
        return Ok("deactivate".into());
    }
    ensure!(
        state.profile == state.device
            && state.profile.len() <= 256
            && !state.profile.chars().any(char::is_control),
        "invalid profile"
    );
    Ok(format!("activate {}", state.profile))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restore_only_the_profile_owned_by_this_session() {
        let base = r#"ok {"engine":"running","controllers":[{"on":true,"online":1}],"automation":{"on":true},"profile":{"pinned":false,"name":"Default","id":null}}"#;
        let change = prepare(base, "Road race").unwrap();
        assert_eq!(command(&change.after).unwrap(), "activate Road race");
        assert_eq!(command(&change.before).unwrap(), "deactivate");
        let pinned = base
            .replace("false", "true")
            .replace("Default", "Road race");
        assert_eq!(state(&pinned, "Road race").unwrap(), change.after);
        assert!(state(&pinned, "Other").is_err());
        assert!(prepare(&pinned, "Road race").is_err());
        assert!(prepare(&base.replace("Default", "Other"), "Road race").is_err());
        assert!(prepare(base, "game\nexit").is_err());
        assert!(prepare("error waiting", "game").is_err());
    }
}

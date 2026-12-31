//! Portable JSON is lossless. Only import DeviceProfile mappings that can be
//! reproduced by our converter. Never edit the source file or execute its YAML.
use super::*;
use irori_settings_schema::controller_prefs::universal::{Binding, PADDLES, button};
use serde_json::json;
use std::collections::BTreeMap;

pub fn export_raw(path: &Path, value: &Value) -> Result<()> {
    Layout::preview(value).context("invalid layout")?;
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() <= MAX_BYTES, "profile too large");
    json_store::write_bytes(path, &bytes)
}

pub fn export_yaml(path: &Path, layout: &Layout) -> Result<()> {
    Layout::decode(&serde_json::to_value(layout)?).context("invalid layout")?;
    let converted: Value = serde_json::from_str(&profile::configuration(layout))?;
    let yaml = serde_yaml_ng::to_string(&converted)?;
    ensure!(yaml.len() <= MAX_BYTES, "profile too large");
    let decoded = import_data(yaml.as_bytes())?;
    let back = Layout::decode(&decoded).context("invalid conversion")?;
    ensure!(
        normalized(&back)? == normalized(layout)?,
        "conversion mismatch"
    );
    json_store::write_bytes(path, yaml.as_bytes())
}

fn normalized(layout: &Layout) -> Result<BTreeMap<String, String>> {
    let doc: Value = serde_json::from_str(&profile::configuration(layout))?;
    mappings(&doc)
}

fn mappings(doc: &Value) -> Result<BTreeMap<String, String>> {
    let mut rows = BTreeMap::new();
    for item in doc["mapping"].as_array().context("missing mapping")? {
        let mut row = item.clone();
        row.sort_all_objects();
        let obj = row.as_object_mut().context("invalid row")?;
        obj.remove("name");
        let key = obj
            .remove("source_event")
            .context("missing source")?
            .to_string();
        ensure!(
            rows.insert(key, row.to_string()).is_none(),
            "duplicate mapping"
        );
    }
    Ok(rows)
}

fn logical(name: &str) -> Option<String> {
    [
        "south",
        "east",
        "west",
        "north",
        "left_shoulder",
        "right_shoulder",
        "left_stick_click",
        "right_stick_click",
        "start",
        "select",
        "guide",
        "dpad_left",
        "dpad_up",
        "dpad_down",
        "dpad_right",
    ]
    .into_iter()
    .map(|id| format!("button.{id}"))
    .chain(PADDLES.into_iter().map(str::to_owned))
    .find(|id| button(id) == Some(name))
}

fn key(name: &str) -> Option<String> {
    let suffix = name.strip_prefix("Key")?;
    Some(
        match suffix {
            "Esc" => "Escape",
            _ if suffix.len() == 1 => name,
            _ => suffix,
        }
        .to_owned(),
    )
}

fn source(pad: &Value) -> Option<String> {
    if let Some(name) = pad["button"].as_str() {
        return logical(name);
    }
    Some(
        match pad["axis"]["name"]
            .as_str()
            .or_else(|| pad["trigger"]["name"].as_str())?
        {
            "LeftStick" => "stick.left",
            "RightStick" => "stick.right",
            "LeftTrigger" => "trigger.left",
            "RightTrigger" => "trigger.right",
            _ => return None,
        }
        .into(),
    )
}

fn mapping(doc: &Value) -> Result<Vec<Binding>> {
    let mut bindings = Vec::<Binding>::new();
    for row in doc["mapping"].as_array().context("no mapping")? {
        let pad = &row["source_event"]["gamepad"];
        let input = source(pad).context("unsupported source")?;
        let target = row["target_events"]
            .as_array()
            .and_then(|targets| targets.first())
            .context("missing target")?;
        let mut b = Binding {
            input: input.clone(),
            ..Default::default()
        };
        if let Some(k) = target["keyboard"].as_str() {
            let k = key(k).context("key")?;
            if let Some(dir) = pad["axis"]["direction"].as_str() {
                let index = ["up", "left", "down", "right"]
                    .iter()
                    .position(|&d| d == dir)
                    .context("direction")?;
                if let Some(entry) = bindings.iter_mut().find(|b| b.input == input) {
                    *entry
                        .keys
                        .as_mut()
                        .and_then(|ks| ks.get_mut(index))
                        .context("mixed actions")? = k;
                    continue;
                }
                let mut keys = <[String; 4]>::default();
                *keys.get_mut(index).context("direction")? = k;
                b.action = "keys.4way".into();
                b.keys = Some(keys);
                b.deadzone = pad["axis"]["deadzone"].as_number().cloned();
            } else {
                b.action = "key".into();
                b.key = Some(k);
            }
        } else if let Some(btn) = target["gamepad"]["button"].as_str() {
            b.action = logical(btn).context("unknown target")?;
        } else if let Some(btn) = target["mouse"]["button"].as_str() {
            b.action = format!("mouse.{}", btn.to_ascii_lowercase());
        } else {
            b.action = "mouse.move".into();
            b.speed_px_s = Some(u16::try_from(
                target["mouse"]["motion"]["speed_pps"]
                    .as_u64()
                    .context("speed")?,
            )?);
        }
        b.threshold = pad["trigger"]["deadzone"].as_number().cloned();
        bindings.push(b);
    }
    Ok(bindings)
}

pub(super) fn import_data(bytes: &[u8]) -> Result<Value> {
    ensure!(bytes.len() <= MAX_BYTES, "profile too large");
    if let Ok(raw) = serde_json::from_slice::<Value>(bytes)
        && raw.get("kind").is_none()
    {
        Layout::preview(&raw).context("unsupported profile")?;
        return Ok(raw);
    }
    let mut doc: Value = serde_yaml_ng::from_slice(bytes)?;
    ensure!(
        doc["version"] == 1 && doc["kind"] == "DeviceProfile",
        "unknown format"
    );
    ensure!(
        doc.as_object()
            .context("profile")?
            .keys()
            .all(|k| matches!(k.as_str(), "version" | "kind" | "name" | "mapping")),
        "unrepresentable profile fields"
    );
    // Canonicalize object ordering only. Comparing the full rows rejects e.g.
    // extra events, differing directional thresholds and unrecognized filters.
    doc.sort_all_objects();
    let name = doc["name"].as_str().context("missing name")?;
    let mut id = format!(
        "yaml.{}",
        name.chars()
            .filter(char::is_ascii_alphanumeric)
            .take(70)
            .collect::<String>()
    );
    let mut revision = 1;
    if let Some((key, rev)) = name
        .strip_prefix("Irori ")
        .and_then(|s| s.rsplit_once(" r"))
    {
        id = key.to_string();
        revision = rev.parse()?;
    }
    let raw = json!({"schema_version":1,"revision":revision,"name":name,"id":id,"bindings":mapping(&doc)?});
    let layout = Layout::decode(&raw).context("unsupported device profile")?;
    ensure!(normalized(&layout)? == mappings(&doc)?, "lossy conversion");
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_settings_schema::controller_prefs::universal::{DESK, Preferences, SWAP};

    #[test]
    fn yaml_subset_is_reversible_and_refuses_unknown_fields() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("copy.yaml");
        for id in [DESK, SWAP] {
            let layout = Preferences::default().resolve(id).unwrap();
            export_yaml(&file, &layout).unwrap();
            let imported = Layout::decode(&import_file(&file).unwrap()).unwrap();
            assert_eq!(imported.bindings, layout.bindings);
            let mut invalid: Value =
                serde_json::from_str(&profile::configuration(&layout)).unwrap();
            invalid["mapping"][0]["extra"] = json!(true);
            let bytes = serde_yaml_ng::to_string(&invalid).unwrap();
            std::fs::write(&file, &bytes).unwrap();
            assert!(import_file(&file).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), bytes);
        }
    }

    #[test]
    fn json_round_trip_retains_revision_and_future_extensions_without_grants() {
        let mut layout = Preferences::default().resolve(DESK).unwrap();
        layout.id = "portable".into();
        layout.revision = 49;
        let mut raw = json!(layout);
        raw["extensions"] = json!({"future":{"inverted":true}});
        let temp = tempfile::tempdir().unwrap();
        for os in ["linux", "windows", "macos", "linux"] {
            let path = temp.path().join(format!("{os}.json"));
            export_raw(&path, &raw).unwrap();
            let next = import_file(&path).unwrap();
            assert_eq!(next, raw);
            assert!(Layout::decode(&next).is_none());
            raw = next;
        }
    }
}

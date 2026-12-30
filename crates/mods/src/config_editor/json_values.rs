use super::*;

pub(super) fn parse_json_sections(raw: &str) -> Result<Vec<ConfigSection>> {
    let val: Value = irori_core_io::json_store::from_str(raw).context("parsing JSON config")?;
    let Some(obj) = val.as_object() else {
        return Ok(Vec::new());
    };
    let mut general = Vec::new();
    let mut sections = Vec::new();
    for (k, v) in obj {
        if let Some(sub) = v.as_object() {
            let mut entries = Vec::new();
            for (sk, sv) in sub {
                if let Some(cv) = json_to_config_value(sv) {
                    entries.push(ConfigEntry {
                        key: sk.clone(),
                        label: humanize_key(sk),
                        value: cv,
                        comment: None,
                        original: None,
                        declared: None,
                    });
                }
            }
            if !entries.is_empty() {
                sections.push(ConfigSection {
                    name: k.clone(),
                    entries,
                });
            }
        } else if let Some(cv) = json_to_config_value(v) {
            general.push(ConfigEntry {
                key: k.clone(),
                label: humanize_key(k),
                value: cv,
                comment: None,
                original: None,
                declared: None,
            });
        }
    }
    if !general.is_empty() {
        sections.insert(
            0,
            ConfigSection {
                name: "General".into(),
                entries: general,
            },
        );
    }
    Ok(sections)
}

fn json_to_config_value(v: &Value) -> Option<ConfigValue> {
    match v {
        Value::Bool(b) => Some(ConfigValue::Bool(*b)),
        Value::Number(n) => n
            .as_i64()
            .map(ConfigValue::Integer)
            .or_else(|| n.as_f64().map(ConfigValue::Float)),
        Value::String(s) => Some(ConfigValue::Text(s.clone())),
        _ => None,
    }
}

fn config_value_to_json(v: &ConfigValue) -> Value {
    match v {
        ConfigValue::Bool(b) => Value::Bool(*b),
        ConfigValue::Integer(n) => Value::from(*n),
        ConfigValue::Float(f) => Value::from(*f),
        ConfigValue::Text(s) => Value::String(s.clone()),
    }
}

pub(super) fn update_json_key(
    raw: &str,
    section: &str,
    key: &str,
    new_value: &ConfigValue,
) -> Result<String> {
    let mut root: Value =
        irori_core_io::json_store::from_str(raw).context("parsing JSON config")?;
    let Some(obj) = root.as_object_mut() else {
        bail!("JSON config root must be an object");
    };
    if section == "General" {
        obj.insert(key.to_string(), config_value_to_json(new_value));
    } else if let Some(sub) = obj.get_mut(section).and_then(Value::as_object_mut) {
        sub.insert(key.to_string(), config_value_to_json(new_value));
    } else {
        let mut sub = serde_json::Map::new();
        sub.insert(key.to_string(), config_value_to_json(new_value));
        obj.insert(section.to_string(), Value::Object(sub));
    }
    serde_json::to_string_pretty(&root).context("serializing JSON config")
}

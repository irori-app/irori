//! Checked conversion to InputPlumber DeviceProfile v1. JSON is valid YAML.
use irori_settings_schema::controller_prefs::universal::{Layout, button};
use serde_json::{Value, json};

fn keyboard(key: &str) -> Value {
    if key.starts_with("Key") {
        json!({"keyboard":key})
    } else if key == "Escape" {
        json!({"keyboard":"KeyEsc"})
    } else {
        json!({"keyboard":format!("Key{key}")})
    }
}

pub(super) fn configuration(layout: &Layout) -> String {
    let mut mapping = Vec::new();
    for binding in &layout.bindings {
        let input = &binding.input;
        let side = if input.ends_with(".left") {
            "Left"
        } else {
            "Right"
        };
        let axis = format!("{side}Stick");
        let mut add = |source: Value, target: Value| {
            mapping.push(json!({"name":format!("irori-{}",mapping.len()),"source_event":{"gamepad":source},"target_events":[target]}));
        };
        if let Some(keys) = &binding.keys {
            let threshold = binding
                .deadzone
                .as_ref()
                .and_then(|n| n.as_f64())
                .unwrap_or(0.3);
            for (direction, key) in ["up", "left", "down", "right"].into_iter().zip(keys) {
                add(
                    json!({"axis":{"name":axis,"direction":direction,"deadzone":threshold}}),
                    keyboard(key),
                );
            }
            continue;
        }
        let source = if let Some(b) = button(input) {
            json!({"button":b})
        } else if input.starts_with("trigger.") {
            let threshold = binding
                .threshold
                .as_ref()
                .and_then(|n| n.as_f64())
                .unwrap_or(0.2);
            json!({"trigger":{"name":format!("{side}Trigger"),"deadzone":threshold}})
        } else {
            json!({"axis":{"name":axis}})
        };
        let target = match binding.action.as_str() {
            "key" => keyboard(binding.key.as_deref().unwrap_or_default()),
            "mouse.move" => {
                json!({"mouse":{"motion":{"speed_pps":binding.speed_px_s.unwrap_or(800)}}})
            }
            "mouse.left" => json!({"mouse":{"button":"Left"}}),
            "mouse.right" => json!({"mouse":{"button":"Right"}}),
            action => json!({"gamepad":{"button":button(action)}}),
        };
        add(source, target);
    }
    json!({"version":1,"kind":"DeviceProfile","name":format!("Irori {} r{}",layout.id,layout.revision),"mapping":mapping}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_settings_schema::controller_prefs::universal::{DESK, Preferences, SWAP};
    #[test]
    fn both_builtins_translate_to_device_profile() {
        let p = Preferences::default();
        let convert =
            |key| serde_json::from_str::<Value>(&configuration(&p.resolve(key).unwrap())).unwrap();
        let keyboard = convert(DESK);
        let rows = keyboard["mapping"].as_array().unwrap();
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[0]["target_events"][0]["keyboard"], "KeyW");
        assert_eq!(
            rows[4]["target_events"][0]["mouse"]["motion"]["speed_pps"],
            800
        );
        assert_eq!(
            rows[5]["source_event"]["gamepad"]["trigger"]["name"],
            "RightTrigger"
        );
        assert_eq!(
            convert(SWAP)["mapping"][0]["target_events"][0]["gamepad"]["button"],
            "East"
        );
    }
}

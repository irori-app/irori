//! Portable layouts, separate from local hardware identities and application grants.
use super::ControllerPrefs;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const PADDLES: [&str; 6] = [
    "button.left_paddle1",
    "button.left_paddle2",
    "button.left_paddle3",
    "button.right_paddle1",
    "button.right_paddle2",
    "button.right_paddle3",
];
pub const MAX_BYTES: usize = 64 * 1024;
pub const SWAP: &str = "irori.swap-ab";
pub const DESK: &str = "irori.keyboard-mouse";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub mode: String,
    pub active: String,
    // Retain future fields on settings round trips even when we cannot execute them.
    pub profiles: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub revision: u32,
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub input: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<[String; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_px_s: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<serde_json::Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadzone: Option<serde_json::Number>,
}

pub fn button(input: &str) -> Option<&'static str> {
    Some(match input.strip_prefix("button.")? {
        "south" => "South",
        "east" => "East",
        "north" => "North",
        "west" => "West",
        "left_shoulder" => "LeftBumper",
        "right_shoulder" => "RightBumper",
        "left_stick_click" => "LeftStick",
        "right_stick_click" => "RightStick",
        "start" => "Start",
        "select" => "Select",
        "guide" => "Guide",
        "left_paddle1" => "LeftPaddle1",
        "left_paddle2" => "LeftPaddle2",
        "left_paddle3" => "LeftPaddle3",
        "right_paddle1" => "RightPaddle1",
        "right_paddle2" => "RightPaddle2",
        "right_paddle3" => "RightPaddle3",
        "dpad_up" => "DPadUp",
        "dpad_down" => "DPadDown",
        "dpad_left" => "DPadLeft",
        "dpad_right" => "DPadRight",
        _ => return None,
    })
}
fn key(s: &str) -> bool {
    matches!(
        s,
        "Space" | "Enter" | "Escape" | "Tab" | "Up" | "Down" | "Left" | "Right"
    ) || matches!(s.as_bytes(), [b'K', b'e', b'y', b'A'..=b'Z'])
}
fn ratio(n: &Option<serde_json::Number>) -> bool {
    n.as_ref()
        .and_then(|n| n.as_f64())
        .is_none_or(|v| (0.0..1.0).contains(&v))
}

impl Binding {
    fn valid(&self) -> bool {
        let stick = matches!(self.input.as_str(), "stick.left" | "stick.right");
        let trigger = matches!(self.input.as_str(), "trigger.left" | "trigger.right");
        let btn = button(&self.input).is_some();
        let action = self.action.as_str();
        if self.key.is_some() != (action == "key")
            || self.keys.is_some() != (action == "keys.4way")
            || (self.speed_px_s.is_some() && action != "mouse.move")
            || (self.threshold.is_some() && !trigger)
            || (self.deadzone.is_some() && action != "keys.4way")
            || !ratio(&self.deadzone)
            || !ratio(&self.threshold)
        {
            return false;
        }
        match action {
            "key" => (btn || trigger) && self.key.as_deref().is_some_and(key),
            "keys.4way" => {
                stick
                    && self.keys.as_ref().is_some_and(|keys| {
                        keys.iter().all(|k| key(k))
                            && keys.iter().collect::<BTreeSet<_>>().len() == 4
                    })
            }
            "mouse.move" => stick && self.speed_px_s.is_none_or(|s| (1..=8000).contains(&s)),
            "mouse.left" | "mouse.right" => trigger || btn,
            _ => (btn || trigger) && button(action).is_some() && !action.contains("_paddle"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Native,
    Auto,
    External,
    Off,
}

pub fn mode(global: &str, local: &str) -> Mode {
    match if local.is_empty() { global } else { local } {
        "auto" => Mode::Auto,
        "external" => Mode::External,
        "off" => Mode::Off,
        _ => Mode::Native,
    }
}

impl Layout {
    /// Local future extensions can be inspected with the known fields only.
    /// Execution and portable re-export always use the strict decoder.
    pub fn preview(raw: &Value) -> Option<Self> {
        let mut known = raw.clone();
        if let Some(ext) = known.as_object_mut()?.remove("extensions")
            && !ext.is_object()
        {
            return None;
        }
        Self::decode(&known)
    }
    pub fn decode(raw: &Value) -> Option<Self> {
        let profile: Self = serde_json::from_value(raw.clone()).ok()?;
        let mut seen = BTreeSet::new();
        (profile.schema_version == 1
            && profile.revision > 0
            && !profile.id.is_empty()
            && profile.id.len() <= 80
            && profile
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !profile.name.trim().is_empty()
            && profile.name.len() <= 128
            && !profile.name.chars().any(char::is_control)
            && (1..=32).contains(&profile.bindings.len())
            && profile
                .bindings
                .iter()
                .all(|b| b.valid() && seen.insert(&b.input)))
        .then_some(profile)
    }

    pub fn from_native(
        prefs: &ControllerPrefs,
        device: &str,
        id: &str,
        name: &str,
    ) -> Option<Self> {
        let map = prefs
            .remaps_for_profile(prefs.active_game_profile_id())?
            .get(device)?;
        let bindings = map.iter()
            .filter(|(src, dst)| src != dst)
            .map(|(src, dst)| {
                json!({"input": format!("button.{src}"), "action": format!("button.{dst}")})
            })
            .collect::<Vec<_>>();
        Self::decode(
            &json!({"schema_version":1,"revision":1,"id":id,"name":name,"bindings":bindings}),
        )
    }
}

impl Preferences {
    pub fn is_empty(&self) -> bool {
        self.mode.is_empty() && self.active.is_empty() && self.profiles.is_empty()
    }
    pub fn resolve(&self, local: &str) -> Option<Layout> {
        let id = if local.is_empty() {
            &self.active
        } else {
            local
        };
        let raw = match id {
            SWAP => json!({"schema_version":1,"id":SWAP,"revision":1,"name":"A ⇄ B","bindings":[
                {"input":"button.south","action":"button.east"},{"input":"button.east","action":"button.south"}]}),
            DESK => json!({"schema_version":1,"id":DESK,"revision":1,"name":"WASD","bindings":[
                {"input":"stick.left","action":"keys.4way","keys":["KeyW","KeyA","KeyS","KeyD"],"deadzone":0.30},
                {"input":"stick.right","action":"mouse.move","speed_px_s":800},
                {"input":"trigger.right","action":"mouse.left","threshold":0.20},
                {"input":"trigger.left","action":"mouse.right","threshold":0.20},
                {"input":"button.south","action":"key","key":"Space"}]}),
            _ => self
                .profiles
                .iter()
                .find(|v| v.get("id").and_then(Value::as_str) == Some(id))?
                .clone(),
        };
        Layout::decode(&raw)
    }

    pub fn choices(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            (SWAP.to_owned(), "A ⇄ B".into()),
            (DESK.to_owned(), "WASD".into()),
        ];
        rows.extend(self.profiles.iter().filter_map(|v| {
            Some((
                v.get("id")?.as_str()?.to_owned(),
                v.get("name")?.as_str()?.to_owned(),
            ))
        }));
        rows
    }

    /// Optimistic update. A stale editor cannot overwrite a newer revision, a template,
    /// or an unknown extension. Existing game references continue to use the same ID.
    pub fn revise(&mut self, base: &Layout, next: &Layout) -> Option<Layout> {
        if next.id != base.id || next.revision != base.revision || next == base {
            return None;
        }
        let entry = self.profiles.iter_mut().find(|v| v["id"] == base.id)?;
        if Layout::decode(entry).as_ref() != Some(base) {
            return None;
        }
        let mut updated = next.clone();
        updated.revision = base.revision.checked_add(1)?;
        let value = serde_json::to_value(&updated).ok()?;
        Layout::decode(&value)?;
        *entry = value;
        Some(updated)
    }

    /// New imports never select or overwrite a profile, including the built-ins.
    pub fn insert(&mut self, value: Value) -> bool {
        if self.profiles.len() >= 64
            || Layout::preview(&value).is_none()
            || self
                .choices()
                .iter()
                .any(|(id, _)| value.get("id").and_then(Value::as_str) == Some(id))
        {
            return false;
        }
        self.profiles.push(value);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_and_overrides() {
        let prefs: ControllerPrefs = serde_json::from_str("{}").unwrap();
        assert!(
            serde_json::to_value(&prefs)
                .unwrap()
                .get("universal")
                .is_none()
        );
        assert_eq!(mode(&prefs.universal.mode, ""), Mode::Native);
        assert_eq!(mode("external", "native"), Mode::Native);
        assert_eq!(mode("off", "auto"), Mode::Auto);
        assert_eq!(mode("auto", "off"), Mode::Off);
        assert_eq!(mode("future", ""), Mode::Native);
    }
    #[test]
    fn imports_never_activate_or_overwrite() {
        let mut p = Preferences::default();
        for id in [SWAP, DESK] {
            let mut value = serde_json::to_value(p.resolve(id).unwrap()).unwrap();
            assert!(!p.insert(value.clone()));
            value["id"] = json!("custom");
            let mut prefs = Preferences::default();
            assert!(prefs.insert(value.clone()));
            assert_eq!(
                serde_json::to_value(prefs.resolve("custom").unwrap()).unwrap(),
                value
            );
            assert!(!prefs.insert(value));
            assert!(prefs.resolve("").is_none());
        }
    }
    #[test]
    fn native_copy_uses_logical_buttons_without_device_id() {
        let mut prefs = ControllerPrefs::default();
        prefs
            .calibrations
            .entry("private-pad".into())
            .or_default()
            .insert("south".into(), "left_stick_click".into());
        let layout = Layout::from_native(&prefs, "private-pad", "copy", "Copy").unwrap();
        assert_eq!(layout.bindings[0].input, "button.south");
        assert_eq!(layout.bindings[0].action, "button.left_stick_click");
        assert!(
            !serde_json::to_string(&layout)
                .unwrap()
                .contains("private-pad")
        );
    }
    #[test]
    fn future_extensions_are_preserved_without_running() {
        let mut p = Preferences::default();
        let mut value = serde_json::to_value(p.resolve(SWAP).unwrap()).unwrap();
        value["id"] = json!("future");
        value["extensions"] = json!({"controller-v2":{"extra":true}});
        assert!(p.insert(value.clone()));
        assert!(p.resolve("future").is_none());
        assert_eq!(p.profiles.first(), Some(&value));
        assert!(Layout::preview(&value).is_some());
    }
    #[test]
    fn portable_copy_skips_identity_bindings() {
        let mut p = ControllerPrefs::default();
        p.calibrations.insert(
            "pad".into(),
            [
                ("south".into(), "east".into()),
                ("north".into(), "north".into()),
            ]
            .into(),
        );
        let copy = Layout::from_native(&p, "pad", "copy", "Copy").unwrap();
        assert_eq!(copy.bindings.len(), 1);
        assert_eq!(copy.bindings[0].input, "button.south");
    }

    #[test]
    fn reject_conflicts_unsafe_actions_and_out_of_range_values() {
        let p = Preferences::default();
        let raw = serde_json::to_value(p.resolve(DESK).unwrap()).unwrap();
        for (path, value) in [
            ("/bindings/0/input", json!("stick.right")),
            ("/bindings/0/deadzone", json!(2)),
            ("/bindings/2/threshold", json!(-1)),
            ("/bindings/4/key", json!("Run")),
            ("/schema_version", json!(2)),
            ("/id", json!("../x")),
        ] {
            let mut bad = raw.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(Layout::decode(&bad).is_none());
        }
    }
}

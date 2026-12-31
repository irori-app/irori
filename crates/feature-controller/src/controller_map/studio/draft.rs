//! Drafts never mutate a saved profile. Each history entry is one reversible edit.
use super::{Binding, Layout, PadButton, Preferences, button};
use irori_ui::gamepad::LivePadSnapshot;
use irori_ui::gamepad::bindings::CALIBRATION_ORDER;
use irori_ui::gamepad::telemetry::button_bit;
use std::collections::VecDeque;

pub(super) const KEYS: [&str; 34] = [
    "Space", "Enter", "Escape", "Tab", "Up", "Left", "Down", "Right", "KeyA", "KeyB", "KeyC",
    "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL", "KeyM", "KeyN", "KeyO",
    "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
];

pub(super) fn source(btn: PadButton) -> String {
    match btn {
        PadButton::LeftTrigger => "trigger.left".into(),
        PadButton::RightTrigger => "trigger.right".into(),
        _ => format!("button.{}", btn.id()),
    }
}

pub(super) fn physical(code: &str) -> Option<PadButton> {
    match code {
        "trigger.left" => Some(PadButton::LeftTrigger),
        "trigger.right" => Some(PadButton::RightTrigger),
        _ => PadButton::from_any_id(code.strip_prefix("button.")?),
    }
}

pub(super) fn step(i: usize, n: usize, delta: i32) -> usize {
    (i as i64 + i64::from(delta)).rem_euclid(n.max(1) as i64) as usize
}

pub(in crate::controller_map) fn fresh_id(p: &Preferences) -> String {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut suffix = 0;
    loop {
        let id = format!("irori.custom-{time:x}-{suffix}");
        if !p.profiles.iter().any(|v| v["id"] == id) {
            return id;
        }
        suffix += 1;
    }
}

pub(in crate::controller_map) fn copy_title(name: &str, suffix: &str) -> String {
    let mut name = name.to_owned();
    name.truncate(name.floor_char_boundary(128usize.saturating_sub(suffix.len())));
    name.push_str(suffix);
    name
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Support {
    Direct,
    Link,
    Unsupported,
    Unknown,
}

pub(super) fn native_pair(b: &Binding) -> Option<(PadButton, PadButton)> {
    b.input.strip_prefix("button.")?;
    Some((physical(&b.input)?, physical(&b.action)?))
}

/// SDL stores one physical token per logical button. Only copy closed
/// permutations: one-way edits would duplicate a button or strand its peer.
pub(super) fn native_swap(layout: &Layout, b: &Binding) -> Option<(PadButton, PadButton)> {
    let (start, mut next) = native_pair(b)?;
    if next == start {
        return None;
    }
    for _ in &layout.bindings {
        let (from, to) = native_pair(
            layout
                .bindings
                .iter()
                .find(|other| physical(&other.input) == Some(next))?,
        )?;
        if to == start {
            return native_pair(b);
        }
        if from == to {
            return None;
        }
        next = to;
    }
    None
}

pub(super) fn compatibility(
    layout: &Layout,
    b: &Binding,
    destination: usize,
    caps: Option<&[String]>,
    outputs: &[String],
) -> Support {
    use Support::*;
    match destination {
        0 => {
            if native_swap(layout, b).is_some() {
                Direct
            } else {
                Unsupported
            }
        }
        1 => {
            let name = if let Some(btn) = button(&b.input) {
                format!("Gamepad:Button:{btn}")
            } else {
                match b.input.as_str() {
                    "stick.left" => "Gamepad:Axis:LeftStick".into(),
                    "stick.right" => "Gamepad:Axis:RightStick".into(),
                    "trigger.left" => "Gamepad:Trigger:LeftTrigger".into(),
                    "trigger.right" => "Gamepad:Trigger:RightTrigger".into(),
                    _ => return Unknown,
                }
            };
            let required = match b.action.as_str() {
                "key" | "keys.4way" => Some("keyboard"),
                "mouse.move" | "mouse.left" | "mouse.right" => Some("mouse"),
                _ => None,
            };
            if caps.is_some_and(|caps| !caps.contains(&name))
                || (!outputs.is_empty()
                    && required.is_some_and(|target| !outputs.iter().any(|o| o == target)))
            {
                Unsupported
            } else if caps.is_none() && b.input.contains("_paddle") {
                Unknown
            } else {
                Direct
            }
        }
        2 if !b.input.contains("_paddle") => Link,
        3 if native_pair(b).is_some() => Link,
        _ => Unknown,
    }
}

pub(super) struct Draft {
    pub base: Layout,
    pub layout: Layout,
    pub input: String,
    history: VecDeque<(String, Vec<Binding>)>,
}

impl Draft {
    pub fn new(layout: Layout) -> Self {
        let input = layout
            .bindings
            .first()
            .map(|b| b.input.clone())
            .unwrap_or_else(|| "button.south".into());
        Self {
            base: layout.clone(),
            layout,
            input,
            history: VecDeque::new(),
        }
    }

    pub fn selected(&self) -> Option<&Binding> {
        self.layout.bindings.iter().find(|b| b.input == self.input)
    }

    pub fn actions(&self) -> Vec<String> {
        if self.input.starts_with("stick.") {
            return ["", "keys.4way", "mouse.move"].map(str::to_owned).to_vec();
        }
        let mut all = ["", "key", "mouse.left", "mouse.right"]
            .map(str::to_owned)
            .to_vec();
        all.extend(
            CALIBRATION_ORDER
                .into_iter()
                .map(source)
                .filter(|k| k.starts_with("button.") && k != &self.input),
        );
        all
    }

    fn replace(&mut self, next: Option<Binding>) {
        if self.selected() == next.as_ref() {
            return;
        }
        if self.history.len() >= 64 {
            self.history.pop_front();
        }
        let bindings = &mut self.layout.bindings;
        self.history
            .push_back((self.input.clone(), bindings.clone()));
        let pos = bindings
            .iter()
            .position(|b| b.input == self.input)
            .unwrap_or(bindings.len());
        if pos < bindings.len() {
            bindings.remove(pos);
        }
        if let Some(binding) = next {
            bindings.insert(pos, binding);
        }
    }
    pub fn undo(&mut self) {
        if let Some((input, bindings)) = self.history.pop_back() {
            self.input = input;
            self.layout.bindings = bindings;
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }
    pub fn choose(&mut self, action: &str) {
        if action.is_empty() {
            self.replace(None);
            return;
        }
        if !self.actions().iter().any(|s| s == action)
            || self.selected().is_some_and(|b| b.action == action)
        {
            return;
        }
        let mut next = Binding {
            input: self.input.clone(),
            action: action.into(),
            ..Default::default()
        };
        if self.input.starts_with("trigger.") {
            next.threshold = serde_json::Number::from_f64(0.2);
        }
        match action {
            "keys.4way" => {
                next.keys = Some(["KeyW", "KeyA", "KeyS", "KeyD"].map(str::to_owned));
                next.deadzone = serde_json::Number::from_f64(0.3);
            }
            "mouse.move" => next.speed_px_s = Some(800),
            "key" => next.key = Some("Space".into()),
            _ => {}
        }
        self.replace(Some(next));
    }

    pub fn adjust_key(&mut self, slot: usize, delta: i32) {
        let Some(mut b) = self.selected().cloned() else {
            return;
        };
        let choices = key_choices(&b, slot);
        let field = if let Some(keys) = &mut b.keys {
            keys.get_mut(slot)
        } else {
            b.key.as_mut()
        };
        if let Some(current) = field {
            let i = choices.iter().position(|k| k == current).unwrap_or(0);
            let Some(choice) = choices.get(step(i, choices.len(), delta)) else {
                return;
            };
            *current = (*choice).to_owned();
            self.replace(Some(b));
        }
    }

    pub fn adjust_amount(&mut self, delta: i32) {
        let Some(mut b) = self.selected().cloned() else {
            return;
        };
        if b.action == "mouse.move" {
            b.speed_px_s =
                Some((i32::from(b.speed_px_s.unwrap_or(800)) + delta * 50).clamp(1, 8000) as u16);
        } else {
            let next = (ratio(&b) * 100.).round() as i32 + delta;
            let n = serde_json::Number::from_f64(f64::from(next.clamp(0, 99)) / 100.);
            if b.keys.is_some() {
                b.deadzone = n
            } else if b.input.starts_with("trigger.") {
                b.threshold = n
            } else {
                return;
            }
        }
        self.replace(Some(b));
    }
}
pub(super) fn key_choices(b: &Binding, slot: usize) -> Vec<&'static str> {
    KEYS.iter()
        .copied()
        .filter(|key| {
            b.keys.as_ref().is_none_or(|keys| {
                !keys
                    .iter()
                    .enumerate()
                    .any(|(i, existing)| i != slot && existing == key)
            })
        })
        .collect()
}
pub(super) fn ratio(b: &Binding) -> f64 {
    b.deadzone
        .as_ref()
        .or(b.threshold.as_ref())
        .and_then(|n| n.as_f64())
        .unwrap_or(if b.keys.is_some() { 0.3 } else { 0.2 })
}

/// Simulate only in the editor. The UI never synthesizes a system key or click.
pub(super) fn active(b: &Binding, s: &LivePadSnapshot) -> Vec<Binding> {
    let pressed = match b.input.as_str() {
        "stick.left" | "stick.right" => {
            let (x, y) = if b.input == "stick.left" {
                s.left_stick
            } else {
                s.right_stick
            };
            if let Some(keys) = &b.keys {
                return keys
                    .iter()
                    .zip([-y, -x, y, x])
                    .filter(|(_, v)| *v > 0. && *v >= ratio(b) as f32)
                    .map(|(key, _)| Binding {
                        input: b.input.clone(),
                        action: "key".into(),
                        key: Some(key.clone()),
                        ..Default::default()
                    })
                    .collect();
            }
            x.hypot(y) > 0.05
        }
        "trigger.left" => s.left_trigger > 0. && s.left_trigger >= ratio(b) as f32,
        "trigger.right" => s.right_trigger > 0. && s.right_trigger >= ratio(b) as f32,
        code => physical(code).is_some_and(|btn| s.pressed_mask & button_bit(btn) != 0),
    };
    if pressed { vec![b.clone()] } else { Vec::new() }
}

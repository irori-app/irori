use super::*;
use crate::{BpAutoAccent, home::PRESETS};
use irori_addon_options::{Choice, Control, Field, Label, Schema};
use irori_settings_schema::settings::Density;

fn choice(list: &[&str], current: &str) -> Control {
    Control::Select {
        default: current.into(),
        choices: list
            .iter()
            .map(|&value| {
                let mut text = value.to_owned();
                if let Some(first) = text.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                Choice {
                    value: value.into(),
                    label: Label::Text(text),
                }
            })
            .collect(),
    }
}

fn scaled(min: i32, max: i32, step: i32, value: f32) -> Result<Control> {
    let default = (value * 100.).round() as i32;
    ensure!(
        (min..=max).contains(&default)
            && (default - min) % step == 0
            && (value - default as f32 / 100.).abs() < 0.00001,
        "value outside published scale"
    );
    Ok(Control::Number {
        min,
        max,
        step,
        default,
    })
}

impl Design {
    /// Only typed pack options. A control always starts with the exact
    /// reviewed value, including contrast corrections.
    /// Only validate defaults exposed to users. A creator must be able to
    /// adjust two low-contrast colors independently before reviewing the ZIP.
    pub fn check_options(&self) -> Result<()> {
        if self.draft.scope.desktop() {
            for (k, n, max) in [
                (Target::Lift, self.draft.desktop.lift, 6.),
                (Target::Radius, self.draft.desktop.radius, 24.),
            ] {
                ensure!(
                    !self.controls.contains_key(&k)
                        || (n.fract() == 0. && (0.0..=max).contains(&n)),
                    "{k:?}: choose an integer from 0 to {max}"
                );
            }
        }
        ensure!(
            !self.draft.scope.screen()
                || !self.controls.contains_key(&Target::GameAccent)
                || matches!(
                    self.draft.screen.auto_accent,
                    BpAutoAccent::Off | BpAutoAccent::AccentOnly
                ),
            "automatic accent requires Off or AccentOnly"
        );
        Ok(())
    }
    pub(super) fn apply_controls(&self, m: &mut PackManifest) -> Result<()> {
        let mut fields = Vec::new();
        let d = &self.draft.desktop;
        let b = &self.draft.screen;
        for (&target, label) in &self.controls {
            ensure!(super::super::label(label, 60), "option label");
            let numeric = |max: i32, v: f32| -> Result<Control> {
                ensure!(
                    v.fract() == 0. && v <= max as f32,
                    "choose an integer between 0 and {max}"
                );
                Ok(Control::Number {
                    min: 0,
                    max,
                    step: 1,
                    default: v as i32,
                })
            };
            let (id, control) = match target {
                Target::Accent => (
                    "accent",
                    Control::Color {
                        default: m.seed.as_ref().context("accent")?.accent.clone(),
                    },
                ),
                Target::Home if self.draft.scope.screen() => ("home", choice(&PRESETS, &b.layout)),
                Target::GameAccent if self.draft.scope.screen() => {
                    ensure!(
                        matches!(b.auto_accent, BpAutoAccent::Off | BpAutoAccent::AccentOnly),
                        "automatic accent requires Off or AccentOnly"
                    );
                    (
                        "art",
                        Control::Toggle {
                            default: b.auto_accent == BpAutoAccent::AccentOnly,
                        },
                    )
                }
                Target::Typography if self.draft.scope.desktop() => {
                    ("type_scale", scaled(80, 140, 1, d.typography)?)
                }
                Target::Opacity if self.draft.scope.desktop() => {
                    ("opacity", scaled(30, 100, 1, d.opacity)?)
                }
                Target::Border if self.draft.scope.desktop() => {
                    ("border", scaled(50, 400, 5, d.border)?)
                }
                Target::Sidebar if self.draft.scope.desktop() => (
                    "sidebar",
                    choice(&["compact", "standard", "wide"], &d.sidebar),
                ),
                Target::Lift if self.draft.scope.desktop() => ("lift", numeric(6, d.lift)?),
                Target::Radius if self.draft.scope.desktop() => ("radius", numeric(24, d.radius)?),
                Target::Density if self.draft.scope.desktop() => (
                    "density",
                    choice(
                        &["compact", "comfortable", "spacious"],
                        match d.density {
                            Density::Compact => "compact",
                            Density::Comfortable => "comfortable",
                            Density::Spacious => "spacious",
                        },
                    ),
                ),
                Target::Setting => anyhow::bail!("executable settings cannot be included"),
                _ => continue,
            };
            fields.push(Field {
                id: id.into(),
                target,
                label: Label::Text(label.clone()),
                control,
            });
        }
        if !fields.is_empty() {
            m.options = Some(Box::new(Schema { version: 1, fields }));
            crate::options::validate(m)?;
        }
        Ok(())
    }
}

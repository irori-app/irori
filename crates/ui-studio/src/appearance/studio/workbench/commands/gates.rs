//! Display the same rule and first failing predicate as the player.
use super::*;
use scenes::motion::{Gate, Reason, Signal};
fn name(input: Signal) -> SharedString {
    t(match input {
        Signal::Focus => "addons.scene.block.library.toolbar.focus",
        Signal::Selected => "addons.scene.selected",
        Signal::Loading => "addons.scene.loading",
        Signal::Wide => return "≥ 16∶9".into(),
        Signal::Provider => "settings.addons.extensions",
        Signal::Installed => "bigpicture.mods.tab.installed",
        Signal::Media => "bigpicture.activity.tab.media",
        Signal::Achievements => "bigpicture.activity.tab.achievements",
    })
}

fn why(reason: Option<Reason>) -> SharedString {
    match reason {
        None => t("addons.scene.matches"),
        Some(Reason::Disabled) => t("bigpicture.editor.animated_art_off"),
        Some(Reason::Condition) => t("addons.scene.base_gate"),
        Some(Reason::Any) => format!("× {}", t("addons.scene.no_match")).into(),
        Some(Reason::Missing(s)) => format!("{} · {}", t("addons.mix.missing"), name(s)).into(),
        Some(Reason::Required(s)) => {
            format!("× {} · {}", t("addons.scene.required_fact"), name(s)).into()
        }
        Some(Reason::Excluded(s)) => {
            format!("× {} · {}", t("addons.scene.excluded_fact"), name(s)).into()
        }
    }
}

impl Inspector<'_> {
    pub(super) fn predicates(&self, rows: &mut Vec<Row>, event: Event, facts: Facts) {
        let id = &self.node.id;
        let active = self.for_target(id, event);
        let mut rule = active
            .cloned()
            .unwrap_or_else(|| Rule::preset(event, id, false));
        let source = active.map_or_else(|| t("addons.scene.none"), |r| r.target.clone().into());
        let status = if let Some(r) = active {
            why(r.blocked(facts))
        } else {
            t("bigpicture.editor.animated_art_off")
        };
        let mut result = OptionButton::new(format!("{source} · {status}"), Action::ReadOnly, false);
        let ancestor = self
            .resolved
            .parent_of(&rule.target)
            .map_or("surface", |n| &n.id);
        if rule.target != "surface"
            && let Some(shadow) = self.for_target(ancestor, event)
        {
            result.origin = Some(format!("{} → {}", shadow.target, rule.target).into());
        } else {
            result.origin = Some(t("addons.scene.gate"));
        }
        rows.push(vec![result]);
        rule.target.clone_from(id);
        let gate = rule.gate.as_deref().cloned().unwrap_or_default();
        for (title, index) in [
            ("addons.scene.all", 0),
            ("addons.scene.any", 1),
            ("addons.scene.not", 2),
        ] {
            let mut heading = OptionButton::new(t(title), Action::ReadOnly, false);
            heading.origin = Some(SharedString::default());
            let mut group = vec![heading];
            for signal in Signal::ALL {
                let mut updated = gate.clone();
                let items = match index {
                    0 => &mut updated.all,
                    1 => &mut updated.any,
                    _ => &mut updated.not,
                };
                let active = items.contains(&signal);
                let Some(value) = signal.read(facts).or_else(|| active.then_some(false)) else {
                    continue;
                };
                if active {
                    items.retain(|s| *s != signal);
                } else {
                    items.push(signal);
                }
                let actual = if signal.read(facts).is_none() {
                    "?"
                } else if value {
                    "✓"
                } else {
                    "×"
                };
                let text = format!("{actual} {}", name(signal));
                let mut b = if updated.check(rule.when).is_err() {
                    OptionButton::unavailable(text, "addons.scene.conflict")
                } else {
                    let next = Rule {
                        gate: (updated != Gate::default()).then(|| Box::new(updated)),
                        ..rule.clone()
                    };
                    self.op(text, Edit::Transition(next))
                };
                b.active = active;
                if b.error.is_none() {
                    b.hint = Some(format!("{} · {}", t(title), name(signal)).into());
                }
                group.push(b);
            }
            rows.push(group);
        }
    }
}

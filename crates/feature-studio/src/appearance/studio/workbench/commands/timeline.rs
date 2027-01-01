//! Commands are calculated on selection or document change, never per frame.
use super::*;
pub(super) use irori_packs::share::studio::card_exchange::midway;
use irori_packs::share::studio::card_exchange::{cascade, rendezvous, transfer};
use scenes::motion::{Curve, Effect, Keyframe, MAX_KEYS};

pub(super) fn segment(k: Keyframe, desktop: bool) -> (SharedString, Option<Curve>) {
    match k.ease {
        None => (t("addons.scene.origin.auto"), Some(Curve::Linear)),
        Some(Curve::Linear) => (t("addons.scene.linear"), Some(Curve::EaseOut)),
        Some(Curve::EaseOut) => (t("addons.scene.ease_out"), Some(Curve::Smooth)),
        Some(Curve::Smooth | Curve::Damped) => (
            t("addons.scene.smooth"),
            desktop.then_some(Curve::Accelerate),
        ),
        Some(Curve::Accelerate) => (t("addons.studio.accelerate"), Some(Curve::Smoother)),
        Some(Curve::Smoother) => (t("addons.studio.smoother"), None),
    }
}

impl Inspector<'_> {
    pub(super) fn timeline(
        &self,
        rows: &mut Vec<Row>,
        event: Event,
        group: &group::Selection,
        clipboard: Option<&Rule>,
    ) {
        let id = &self.node.id;
        let rule_for = |target: &str| {
            let mut rule = self
                .for_target(target, event)
                .cloned()
                .unwrap_or_else(|| Rule::preset(event, target, false));
            rule.target = target.into();
            rule
        };
        let rule = rule_for(id);
        let start = rows.len();
        let mut tools = vec![cmd(
            "addons.scene.copy_track",
            Action::CopyTiming(rule.clone()),
            clipboard == Some(&rule),
        )];
        if let Some(copy) = clipboard {
            let mut paste = self.op(
                t("addons.scene.paste_track"),
                Edit::Transition(transfer(copy, &rule)),
            );
            paste.hint =
                Some(format!("{} · {}", t("addons.scene.paste_track"), copy.target).into());
            tools.push(paste);
        }
        if rule.keyframes.len() < MAX_KEYS {
            let mut next = rule.clone();
            let (index, point) = midway(&next.keyframes);
            next.keyframes.insert(index, point);
            tools.push(self.op(
                format!("+ {} · {}%", t("addons.scene.keyframe"), point.at),
                Edit::Transition(next),
            ));
        }
        rows.push(tools);
        for (i, k) in rule.keyframes.iter().enumerate() {
            self.key(rows, &rule, i, *k);
        }
        let tools = rows.split_off(start);
        rows.push(vec![cmd("addons.lab.scrub", Action::ReadOnly, false)]);
        let mut sync = vec![];
        let mut sequence = vec![];
        let Some(template) = self.surface.template() else {
            return;
        };
        let lanes = rows.len();
        self.root.visit(&mut |node, _| {
            let Some(n) = self.resolved.find(&node.id) else {
                return;
            };
            if !n.receives(template, event) {
                return;
            }
            let mut track = rule_for(&n.id);
            let selected = group.contains(&n.id);
            if selected {
                sync.push(transfer(&rule, &track));
                sequence.push(track.clone());
            }
            if self.for_target(&n.id, event).is_none() {
                track.effect = Effect::None;
            }
            let text = if track.effect == Effect::None || track.intensity == 0 {
                format!("{} · {}", n.id, motion::effect_label(Effect::None))
            } else {
                format!(
                    "{} · {} · {}–{} ms",
                    n.id,
                    motion::effect_label(track.effect),
                    track.delay_ms,
                    track.delay_ms + track.duration_ms
                )
            };
            let mut mark = OptionButton::new(
                if selected { "✓" } else { "+" },
                Action::Mark(n.id.clone()),
                selected,
            );
            mark.hint = Some(format!("{} · {}", t("addons.scene.multi"), n.id).into());
            rows.push(vec![
                OptionButton::new(text, Action::Track(track), n.id == *id),
                mark,
            ]);
        });
        // Lead with the selected clip and actual animations. Stable order
        // keeps the remaining lanes in the document's reading order.
        if let Some(items) = rows.get_mut(lanes..) {
            items.sort_by_key(|line| match line.first().map(|b| &b.action) {
                Some(Action::Track(track)) if track.target == *id => 0,
                Some(Action::Track(track))
                    if track.effect != Effect::None && track.intensity > 0 =>
                {
                    1
                }
                _ => 2,
            });
        }
        if !sync.is_empty() {
            let mut row = vec![cmd(
                "manage.steam_collections.select_none",
                Action::Unmark,
                false,
            )];
            if sync.len() > 1 {
                row.push(self.op(
                    format!("{} · {} ×{}", t("addons.scene.sync"), id, sync.len()),
                    Edit::Synchronize(sync),
                ));
                row.push(self.op(
                    t("addons.lab.finish"),
                    Edit::Synchronize(rendezvous(sequence.clone())),
                ));
                if !sequence.iter().any(|r| r.shared_cover) {
                    for (icon, rev) in [("↘", false), ("↗", true)] {
                        row.push(self.op(
                            format!("{} {}", icon, t("addons.scene.stagger")),
                            Edit::Synchronize(cascade(sequence.clone(), rev)),
                        ));
                    }
                }
            }
            rows.push(row);
        }
        rows.push(
            [0, 25, 50, 75, 100]
                .into_iter()
                .map(|pct| {
                    let ms = u64::from(event.limit_ms()) * pct / 100;
                    OptionButton::new(format!("{ms} ms"), Action::Play(Play::Still(ms)), false)
                })
                .collect(),
        );
        rows.extend(tools);
        self.channels(rows, &rule);
    }

    fn key(&self, rows: &mut Vec<Row>, rule: &Rule, index: usize, k: Keyframe) {
        let ms =
            u64::from(rule.delay_ms) + (u64::from(rule.duration_ms) * u64::from(k.at) + 50) / 100;
        let mut top = vec![OptionButton::new(
            format!("◆ {} · {ms} ms", index + 1),
            Action::Play(Play::Still(ms)),
            false,
        )];
        let (name, ease) = segment(k, self.surface.id.starts_with("desktop."));
        let mut change = rule.clone();
        if let Some(kf) = change.keyframes.get_mut(index) {
            kf.ease = ease;
        }
        top.push(self.op(format!("↝ {name}"), Edit::Transition(change)));
        let mut remove = rule.clone();
        if index < remove.keyframes.len() {
            remove.keyframes.remove(index);
        }
        let mut delete = self.op("×", Edit::Transition(remove));
        delete.hint = Some(format!("{} {} · ×", t("addons.scene.keyframe"), index + 1).into());
        top.push(delete);
        rows.push(top);
        for position in [true, false] {
            let mut row = vec![];
            let value = if position { k.at } else { k.value };

            let name = if position {
                t("addons.scene.duration")
            } else {
                t("addons.scene.progress")
            };
            for delta in [-5i8, 5] {
                let mut edit = rule.clone();
                if let Some(key) = edit.keyframes.get_mut(index) {
                    let updated = value.saturating_add_signed(delta);
                    if position {
                        key.at = updated.clamp(1, 99)
                    } else {
                        key.value = updated.min(100)
                    }
                }
                let text = if delta < 0 {
                    format!("− {name} · {value}%")
                } else {
                    "+".into()
                };
                let mut button = self.op(text, Edit::Transition(edit));
                button.hint = Some(format!("{name} · {value}% {delta:+}%").into());
                row.push(button);
            }
            rows.push(row);
        }
    }
}

#[cfg(test)]
mod tests;

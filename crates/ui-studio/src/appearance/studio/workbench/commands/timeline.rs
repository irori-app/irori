//! Commands are calculated on selection or document change, never per frame.
use super::*;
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

// Retain every target's own effect, gate and channels. Constrain the last
// arrival to the host event even when the first clip fills its budget.
fn cascade(mut tracks: Vec<Rule>, reverse: bool) -> Vec<Rule> {
    if reverse {
        tracks.reverse();
    }
    let last = tracks.len().saturating_sub(1).max(1) as u16;
    for (index, r) in tracks.iter_mut().enumerate() {
        let limit = r.event.limit_ms();
        let step = (limit / 3 / last).max(1);
        r.stagger_ms = 0;
        r.delay_ms = step * index as u16;
        r.duration_ms = r.duration_ms.min(limit - step * last);
    }
    tracks
}

// End the selected clips together without copying their envelopes.
// A shared cover starts immediately. Its duration is the reference clock.
fn rendezvous(mut tracks: Vec<Rule>) -> Vec<Rule> {
    let end = tracks
        .iter()
        .find(|r| r.shared_cover)
        .map(|r| r.duration_ms)
        .or_else(|| tracks.iter().map(|r| r.delay_ms + r.duration_ms).max())
        .unwrap_or(0);
    for track in &mut tracks {
        track.stagger_ms = 0;
        track.duration_ms = track.duration_ms.min(end);
        track.delay_ms = end - track.duration_ms;
    }
    tracks
}

fn transfer(source: &Rule, current: &Rule) -> Rule {
    let mut dest = current.clone();
    dest.keyframes.clone_from(&source.keyframes);
    dest.intensity = source.intensity;
    if current.event != Event::Move {
        dest.channels.clone_from(&source.channels);
    }
    if source.curve != Curve::Damped || current.event == Event::Achievement {
        dest.curve = source.curve;
    }
    if current.event.effects().contains(&source.effect) {
        dest.effect = source.effect;
        dest.stagger_ms = source.stagger_ms;
    }
    // Retain the destination's trigger, condition and target. Fit a longer
    // track into a shorter event without cutting its last keys off.
    let total = u32::from(source.duration_ms) + u32::from(source.delay_ms);
    let limit = u32::from(dest.event.limit_ms());
    let fit = |n: u16| (u32::from(n) * limit / limit.max(total)) as u16;
    dest.delay_ms = fit(source.delay_ms);
    dest.duration_ms = fit(source.duration_ms);
    dest
}

pub(super) fn midway(keys: &[Keyframe]) -> (usize, Keyframe) {
    let ends = keys.iter().copied().chain([Keyframe {
        ease: None,
        at: 100,
        value: 100,
    }]);
    let starts = std::iter::once(Keyframe::default()).chain(keys.iter().copied());
    let (i, (left, right)) = starts
        .zip(ends)
        .enumerate()
        .max_by_key(|(i, (l, r))| (r.at - l.at, std::cmp::Reverse(*i)))
        .unwrap_or_default();
    (
        i,
        Keyframe {
            ease: None,
            at: u8::midpoint(left.at, right.at),
            value: u8::midpoint(left.value, right.value),
        },
    )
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
        change.keyframes[index].ease = ease;
        top.push(self.op(format!("↝ {name}"), Edit::Transition(change)));
        let mut remove = rule.clone();
        remove.keyframes.remove(index);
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
                let key = &mut edit.keyframes[index];
                let updated = value.saturating_add_signed(delta);
                if position {
                    key.at = updated.clamp(1, 99)
                } else {
                    key.value = updated.min(100)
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
mod tests {
    use super::*;

    #[test]
    fn reuse_a_long_track_on_a_different_screen_with_local_trigger_and_condition() {
        let mut from = Rule::preset(Event::Page, "banner", true);
        from.duration_ms = 270;
        from.delay_ms = 30;
        from.keyframes = vec![
            Keyframe {
                ease: None,
                at: 32,
                value: 80,
            },
            Keyframe {
                ease: None,
                at: 60,
                value: 45,
            },
        ];
        let mut to = Rule::preset(Event::Move, "cards", false);
        to.when.installed = Some(false);
        let result = transfer(&from, &to);
        assert_eq!(result.target, "cards");
        assert_eq!(result.event, Event::Move);
        assert_eq!(result.when, to.when);
        assert_eq!(result.keyframes, from.keyframes);
        assert!(result.duration_ms + result.delay_ms <= Event::Move.limit_ms());
        assert!(result.duration_ms > result.delay_ms && result.delay_ms > 0);
        assert_eq!(result.effect, to.effect);
    }

    #[test]
    fn midway_uses_widest_available_gap_in_order() {
        let mut keys = vec![];
        for _ in 0..MAX_KEYS {
            let (i, k) = midway(&keys);
            keys.insert(i, k);
        }
        assert_eq!(
            keys.iter().map(|k| k.at).collect::<Vec<_>>(),
            [12, 25, 37, 50, 62, 75]
        );
    }
}

#[test]
fn finish_together_preserves_tracks_and_the_immediate_cover() {
    let mut cover = Rule::preset(Event::Page, "cover", true);
    cover.shared_cover = true;
    cover.duration_ms = 180;
    let mut title = Rule::preset(Event::Page, "title", false);
    title.duration_ms = 90;
    title.delay_ms = 30;
    let joined = rendezvous(vec![title.clone(), cover.clone()]);
    assert_eq!(joined[1], cover);
    assert_eq!(joined[0].delay_ms, 90);
    assert_eq!(joined[0].effect, title.effect);
    assert_eq!(rendezvous(joined.clone()), joined);
    cover.shared_cover = false;
    cover.delay_ms = 30;
    let both = rendezvous(vec![title, cover]);
    assert!(both.iter().all(|r| r.delay_ms + r.duration_ms == 210));
}

#[test]
fn cascades_preserve_effects_and_fit_the_entire_event() {
    let tracks: Vec<_> = ["title", "cover", "banner"]
        .iter()
        .map(|id| Rule::preset(Event::Page, *id, false))
        .collect();
    for reverse in [false, true] {
        let result = cascade(tracks.clone(), reverse);
        assert_eq!(
            result.first().unwrap().target,
            if reverse { "banner" } else { "title" }
        );
        assert_eq!(result.first().unwrap().delay_ms, 0);
        assert!(result.windows(2).all(|w| w[0].delay_ms < w[1].delay_ms));
        for r in result {
            assert_eq!(r.effect, tracks.first().unwrap().effect);
            assert!(r.duration_ms > 0 && r.delay_ms + r.duration_ms <= r.event.limit_ms());
        }
    }
}

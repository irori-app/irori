//! Bounded property tracks. Each action is one validated, undoable transition edit.
use super::*;
use irori_packs::surfaces::Template;
use scenes::motion::{Channel, MAX_CHANNELS, MAX_KEYS, Property, Shape};

fn title(property: Property) -> SharedString {
    t(match property {
        Property::X => "addons.scene.x",
        Property::Y => "addons.scene.y",
        Property::Scale => "addons.scene.zoom",
        Property::Opacity => "addons.scene.alpha",
        Property::Tint => "addons.scene.tint_track",
    })
}

impl Inspector<'_> {
    pub(super) fn channels(&self, rows: &mut Vec<Row>, rule: &Rule) {
        let kind = self.kind();
        if self.surface.template() != Some(Template::Game)
            || rule.event == Event::Move
            || !(kind.decoration() || kind == Kind::Cover)
        {
            return;
        }
        if kind == Kind::Cover && rule.event == Event::Page {
            let mut toggle = rule.clone();
            toggle.shared_cover = !toggle.shared_cover;
            let mut link = self.op(
                format!("{} ↔ {}", label(Kind::Cards), label(Kind::Cover)),
                Edit::Transition(toggle),
            );
            link.active = rule.shared_cover;
            rows.push(vec![link]);
            if rule.shared_cover {
                return;
            }
        }
        let used: usize = self
            .scene
            .motion
            .iter()
            .flat_map(|m| &m.rules)
            .map(|r| r.channels.len())
            .sum();
        rows.push(vec![OptionButton::new(
            format!("{} · {used}/{MAX_CHANNELS}", t("addons.scene.lanes")),
            Action::ReadOnly,
            false,
        )]);
        for property in Property::ALL {
            let mut edit = rule.clone();
            let index = rule.channels.iter().position(|c| c.property == property);
            let action = if let Some(i) = index {
                edit.channels.remove(i);
                "−"
            } else {
                edit.channels.push(Channel::new(property));
                "+"
            };
            let mut row = vec![self.op(
                format!("{action} {}", title(property)),
                Edit::Transition(edit),
            )];
            if let Some(index) = index
                && let Some(lane) = rule.channels.get(index)
            {
                let change = |label: String, update: &dyn Fn(&mut Channel)| {
                    let mut edit = rule.clone();
                    if let Some(ch) = edit.channels.get_mut(index) {
                        update(ch);
                    }
                    self.op(label, Edit::Transition(edit))
                };
                if lane.keys.len() < MAX_KEYS {
                    row.push(change(format!("+ {}", t("addons.scene.keyframe")), &|c| {
                        let (i, k) = timeline::midway(&c.keys);
                        c.keys.insert(i, k);
                    }));
                }
                rows.push(row);
                let (min, max) = property.limits();
                let unit = if matches!(property, Property::X | Property::Y) {
                    " × 0.01 rem"
                } else {
                    "%"
                };
                let adjust = |name: String, update: &dyn Fn(&mut Channel, i16)| {
                    vec![
                        change(format!("− {name}"), &|c| update(c, -5)),
                        change("+".into(), &|c| update(c, 5)),
                    ]
                };
                rows.push(adjust(
                    format!("{} · {}{unit}", title(property), lane.amount),
                    &|c, d| c.amount = (c.amount + d).clamp(min, max),
                ));
                rows.push(adjust(format!("▷ {}%", lane.start), &|c, d| {
                    c.start = c.start.saturating_add_signed(d as i8).min(c.end - 1)
                }));
                rows.push(adjust(format!("◼ {}%", lane.end), &|c, d| {
                    c.end = c.end.saturating_add_signed(d as i8).clamp(c.start + 1, 100)
                }));
                for options in [
                    [
                        (Shape::Linear, t("addons.scene.linear")),
                        (Shape::EaseOut, t("addons.scene.ease_out")),
                        (Shape::Smooth, t("addons.scene.smooth")),
                    ],
                    [
                        (Shape::Bezier([25, 10, 25, 100]), "Bézier".into()),
                        (Shape::Steps(4), t("addons.scene.steps")),
                        (Shape::Spring, t("addons.scene.damped")),
                    ],
                ] {
                    rows.push(
                        options
                            .into_iter()
                            .map(|(shape, name)| {
                                let mut btn = change(name.to_string(), &|c| c.shape = shape);
                                btn.active = std::mem::discriminant(&lane.shape)
                                    == std::mem::discriminant(&shape);
                                btn
                            })
                            .collect(),
                    );
                }
                if let Shape::Bezier(points) = lane.shape {
                    for (i, coord) in points.iter().enumerate() {
                        rows.push(adjust(
                            format!(
                                "{}{} · {coord}%",
                                if i % 2 == 0 { "X" } else { "Y" },
                                i / 2 + 1
                            ),
                            &|c, d| {
                                if let Shape::Bezier(p) = &mut c.shape
                                    && let Some(slot) = p.get_mut(i)
                                {
                                    *slot = slot.saturating_add_signed(d as i8).min(100);
                                }
                            },
                        ));
                    }
                } else if let Shape::Steps(count) = lane.shape {
                    rows.push(adjust(
                        format!("{} · {count}", t("addons.scene.steps")),
                        &|c, d| {
                            c.shape = Shape::Steps(
                                count.saturating_add_signed(d.signum() as i8).clamp(1, 24),
                            )
                        },
                    ));
                }
                for (i, k) in lane.keys.iter().enumerate() {
                    let mut time = adjust(format!("◆ {} · {}%", i + 1, k.at), &|c, d| {
                        if let Some(kf) = c.keys.get_mut(i) {
                            kf.at = k.at.saturating_add_signed(d as i8).clamp(1, 99);
                        }
                    });
                    let (name, ease) =
                        timeline::segment(*k, self.surface.id.starts_with("desktop."));
                    time.push(change(format!("↝ {name}"), &|c| {
                        if let Some(kf) = c.keys.get_mut(i) {
                            kf.ease = ease;
                        }
                    }));
                    time.push(change("×".into(), &|c| {
                        if i < c.keys.len() {
                            c.keys.remove(i);
                        }
                    }));
                    rows.push(time);
                    rows.push(adjust(
                        format!("{} · {}%", t("addons.scene.progress"), k.value),
                        &|c, d| {
                            if let Some(kf) = c.keys.get_mut(i) {
                                kf.value = k.value.saturating_add_signed(d as i8).min(100);
                            }
                        },
                    ));
                }
            } else {
                rows.push(row);
            }
        }
    }
}

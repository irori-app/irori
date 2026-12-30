use super::*;
use scenes::motion::{Curve, Effect};

fn title(event: Event, template: irori_packs::surfaces::Template) -> SharedString {
    t(match event {
        Event::Page => "addons.scene.page",
        Event::Select => "addons.scene.select",
        Event::Switch => "addons.scene.switch",
        Event::Move if template == irori_packs::surfaces::Template::Game => "addons.scene.shift",
        Event::Move => "addons.scene.block.library.toolbar.focus",
        Event::QuickAccess => "settings.controller_map.overview.quick_access",
        Event::Launch => "addons.scene.launch",
        Event::Menu => "bigpicture.menu.title",
        Event::Achievement => "bigpicture.activity.tab.achievements",
    })
}

impl Inspector<'_> {
    // Match the explicit event in Plan::playback, including an explicit
    // Off. Inheritance follows the expanded tree rather than its labels.
    fn effective_rule(&self, event: Event) -> Option<&Rule> {
        self.for_target(&self.node.id, event)
    }

    pub(super) fn for_target(&self, id: &str, event: Event) -> Option<&Rule> {
        let motion = self.scene.motion.as_ref()?;
        let mut current = id;
        loop {
            if let Some(rule) = motion.rule(current, event) {
                return Some(rule);
            }
            let Some(parent) = self.resolved.parent_of(current) else {
                return motion.rule("surface", event);
            };
            current = &parent.id;
        }
    }

    fn motion_modes(
        &self,
        rows: &mut Vec<Row>,
        event: Event,
        template: irori_packs::surfaces::Template,
        advanced: bool,
    ) -> Rule {
        let id = &self.node.id;
        let active = self.effective_rule(event);
        let local = active.is_some_and(|r| r.target == *id);
        // Advanced steppers start with the effective parameters but only
        // write to this block, never to its parent or a sibling.
        let mut rule = active
            .cloned()
            .unwrap_or_else(|| Rule::preset(event, id, false));
        rule.target.clone_from(id);
        let mut off = self.op(
            t("bigpicture.editor.animated_art_off"),
            Edit::Transition(if local {
                simple(&rule, None)
            } else {
                // Muting a recipient never copies its group's stagger or
                // changes its timing. Reset exposes the untouched group.
                Rule {
                    effect: Effect::None,
                    stagger_ms: 0,
                    ..rule.clone()
                }
            }),
        );
        off.active = active.is_some_and(|r| r.effect == Effect::None || r.intensity == 0);
        let mut modes = vec![off];
        for (key, expressive) in [("addons.scene.subtle", false), ("addons.scene.bold", true)] {
            let preset = simple(&rule, Some(expressive));
            let selected = active.is_some() && rule == preset;
            let mut b = self.op(t(key), Edit::Transition(preset));
            b.active = selected;
            modes.push(b);
        }
        modes.push(if local {
            self.op(t("bigpicture.perf.reset"), Edit::Clear(event))
        } else {
            cmd("bigpicture.perf.reset", Action::ReadOnly, false)
        });
        let name = title(event, template);
        let (status, source) = match active {
            Some(r) => {
                let effect = effect_label(r.effect);
                let text = if r.effect == Effect::None || r.intensity == 0 {
                    effect_label(Effect::None)
                } else {
                    format!("{effect} · {} ms", r.duration_ms)
                };
                let source = if r.target == "surface" {
                    crate::labels::label(self.surface)
                } else if let Some(block) = self.resolved.find(&r.target) {
                    let name = label(block.kind);
                    if advanced {
                        format!("{name} · {}", r.target).into()
                    } else {
                        name
                    }
                } else {
                    r.target.clone().into()
                };
                (text, source)
            }
            None => (
                effect_label(Effect::None),
                t("settings.addons.slots.default_option"),
            ),
        };
        let mut info = OptionButton::new(format!("{name} · {status}"), Action::ReadOnly, false);
        info.origin = Some(source);
        modes.push(info);
        rows.push(modes);
        rule
    }

    fn effects(&self, event: Event, rule: &Rule) -> Row {
        event
            .effects()
            .iter()
            .copied()
            .map(|effect| {
                let mut next = rule.clone();
                next.effect = effect;
                if effect != Effect::Sequence {
                    next.stagger_ms = 0;
                }
                if effect != Effect::None && next.intensity == 0 {
                    next.intensity = 100;
                }
                let mut b = self.op(effect_label(effect), Edit::Transition(next));
                b.active = effect == rule.effect;
                b.art = Some(gallery::Art::Effect(effect));
                b
            })
            .collect()
    }

    pub(super) fn motion(
        &self,
        rows: &mut Vec<Row>,
        advanced: bool,
        pick: Option<Event>,
        tool: MotionTool,
    ) -> Option<Event> {
        let template = self.surface.template()?;
        let motion = self.scene.motion.as_ref();
        let id = &self.node.id;
        let target = self.resolved.find(id).unwrap_or(self.node);
        let supported = |event: &Event| target.receives(template, *event);
        let mut events = template.events().iter().copied().filter(supported);
        let Some(first) = events.next() else {
            // Provide a direct way to the real recipient instead of a
            // timeline whose preview cannot be reproduced in the app.
            let mut links = vec![];
            self.resolved.visit(&mut |n, _| {
                if !template.slot_events(n.kind).is_empty() && self.root.find(&n.id).is_some() {
                    links.push(OptionButton::new(
                        format!("{} → {}", t("addons.scene.motion"), label(n.kind)),
                        Action::Pick(n.id.clone()),
                        false,
                    ));
                }
            });
            if !links.is_empty() {
                rows.push(links);
            }
            return None;
        };
        let event = pick
            .filter(supported)
            .or_else(|| {
                motion?
                    .rules
                    .iter()
                    .find(|r| r.target == *id && supported(&r.event))
                    .map(|r| r.event)
            })
            .unwrap_or_else(|| {
                if self.kind() == Kind::Cover {
                    Event::Select
                } else {
                    first
                }
            });
        rows.push(
            template
                .events()
                .iter()
                .filter(|e| supported(e))
                .map(|e| {
                    OptionButton::new(
                        if advanced {
                            format!("{} ≤ {} ms", title(*e, template), e.limit_ms()).into()
                        } else {
                            title(*e, template)
                        },
                        Action::Event(*e),
                        event == *e,
                    )
                })
                .collect(),
        );
        if advanced && tool == MotionTool::Timeline {
            transport(rows, true, tool);
            return Some(event);
        }
        let rule = self.motion_modes(rows, event, template, advanced);
        if !advanced {
            rows.push(self.effects(event, &rule));
        }
        transport(rows, advanced, tool);
        if !advanced {
            return Some(event);
        }
        let limit = rule.duration_ms + rule.delay_ms;
        rows.push(
            [0, 25, 50, 75, 100]
                .into_iter()
                .map(|v| {
                    let ms = u64::from(limit) * v / 100;
                    OptionButton::new(format!("{ms} ms"), Action::Play(Play::Still(ms)), false)
                })
                .collect(),
        );
        if tool != MotionTool::Style {
            return Some(event);
        }
        let set = |text: String, r: Rule, active: bool| {
            let mut b = self.op(text, Edit::Transition(r));
            b.active = active;
            b
        };
        rows.push(self.effects(event, &rule));
        rows.push(
            [Curve::Linear, Curve::EaseOut, Curve::Smooth, Curve::Damped]
                .into_iter()
                .chain(
                    [Curve::Accelerate, Curve::Smoother]
                        .into_iter()
                        .filter(|_| self.surface.id.starts_with("desktop.")),
                )
                .filter(|c| *c != Curve::Damped || event == Event::Achievement)
                .map(|curve| {
                    set(
                        curve_label(curve),
                        Rule {
                            curve,
                            ..rule.clone()
                        },
                        curve == rule.curve,
                    )
                })
                .collect(),
        );
        macro_rules! adjust {
            ($key:expr,$field:ident,$by:expr,$max:expr,$unit:expr) => {{
                let current = rule.$field;
                rows.push(vec![
                    set(
                        "−".into(),
                        Rule {
                            $field: current.saturating_sub($by),
                            ..rule.clone()
                        },
                        false,
                    ),
                    set(
                        format!("{} · {}{} ↺", t($key), current, $unit),
                        Rule {
                            $field: Rule::preset(event, id, false).$field,
                            ..rule.clone()
                        },
                        true,
                    ),
                    set(
                        "+".into(),
                        Rule {
                            $field: current.saturating_add($by).min($max),
                            ..rule.clone()
                        },
                        false,
                    ),
                ]);
            }};
        }
        adjust!(
            "addons.scene.block.library.look.bg_strength",
            intensity,
            5,
            100,
            "%"
        );
        adjust!(
            "addons.scene.duration",
            duration_ms,
            10,
            event.limit_ms(),
            " ms"
        );
        adjust!("addons.scene.delay", delay_ms, 10, event.limit_ms(), " ms");
        if rule.effect == Effect::Sequence {
            adjust!("addons.scene.stagger", stagger_ms, 2, 80, " ms");
        }
        rows.push(conditions(rule.when, |text, when| {
            self.op(
                text,
                Edit::Transition(Rule {
                    when,
                    ..rule.clone()
                }),
            )
        }));
        Some(event)
    }
}

fn transport(rows: &mut Vec<Row>, advanced: bool, tool: MotionTool) {
    rows.push(vec![
        cmd(
            "addons.scene.replay",
            Action::Play(Play::Running(Instant::now(), false)),
            false,
        ),
        OptionButton::new(
            "¼ ×",
            Action::Play(Play::Running(Instant::now(), true)),
            false,
        ),
        cmd("addons.scene.block.game.hero.pause", Action::Pause, false),
        cmd("bigpicture.action.stop", Action::Play(Play::Stop), false),
    ]);
    if !advanced {
        return;
    }
    if let Some(toolbar) = rows.last_mut() {
        toolbar.push(cmd(
            "game.timeline.view_days",
            Action::Timeline,
            tool == MotionTool::Timeline,
        ));
        toolbar.push(cmd(
            "addons.scene.gate",
            Action::Conditions,
            tool == MotionTool::Conditions,
        ));
    }
}

// A simple choice must never discard an authored timing envelope, gating
// condition or sequence. Replace standard durations only on standard presets.
fn simple(rule: &Rule, mode: Option<bool>) -> Rule {
    let mut next = rule.clone();
    if let Some(bold) = mode {
        let preset = |bold| Rule::preset(rule.event, &rule.target, bold);
        let style = preset(bold);
        if rule == &preset(true) || rule == &preset(false) {
            return style;
        }
        if rule.effect != Effect::Sequence {
            next.effect = style.effect;
        }
        next.intensity = style.intensity;
    } else if rule.effect == Effect::Sequence {
        next.intensity = 0;
    } else {
        next.effect = Effect::None;
    }
    next
}

pub(super) fn effect_label(value: Effect) -> String {
    t(match value {
        Effect::None => "addons.scene.none",
        Effect::Fade => "addons.scene.fade",
        Effect::Rise => "addons.scene.rise",
        Effect::Slide => "addons.scene.slide",
        Effect::Sequence => "addons.scene.sequence",
        Effect::Shift => "addons.scene.shift",
        Effect::Tint => "addons.scene.tint",
        Effect::Lift => "addons.scene.lift",
        Effect::Scale => "addons.scene.scale",
        Effect::Dissolve => "addons.scene.dissolve",
        Effect::Spring => "addons.scene.spring",
        Effect::Cinema => "addons.scene.cinema",
    })
    .to_string()
}

fn curve_label(value: Curve) -> String {
    t(match value {
        Curve::Linear => "addons.scene.linear",
        Curve::Accelerate => "addons.studio.accelerate",
        Curve::Smoother => "addons.studio.smoother",
        Curve::EaseOut => "addons.scene.ease_out",
        Curve::Smooth => "addons.scene.smooth",
        Curve::Damped => "addons.scene.damped",
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_packs::surfaces::{Policy, Template};

    #[test]
    fn off_overrides_group_motion_and_restore_is_local_to_the_selected_event() {
        let mut scene = Preset::Showcase.scene(Template::Game);
        let scope = Surface {
            id: "desktop.game",
            policy: Policy::Editable(Template::Game),
        };
        let command = |scene: &Scene, col: usize| {
            let root = &scene.composition.as_ref().unwrap().root;
            let node = root.find("cover").unwrap();
            let inspector = Inspector {
                surface: scope,
                scene,
                node,
                root,
                resolved: root,
                shared: false,
                variant: None,
                style: node.style,
                displayed: node.style,
            };
            let mut rows = vec![];
            assert_eq!(
                inspector.motion(&mut rows, true, Some(Event::Page), MotionTool::Style),
                Some(Event::Page)
            );
            let Action::Change(edit) = rows[1][col].action.clone() else {
                panic!()
            };
            scene.edited(scope.id, "cover", edit).unwrap().0
        };
        let original = scene.clone();
        scene = command(&scene, 0);
        let motion = scene.motion.as_ref().unwrap();
        assert_eq!(
            motion.rule("cover", Event::Page).map(|r| r.effect),
            Some(Effect::None)
        );
        assert!(motion.rule("surface", Event::Page).is_some());
        scene = command(&scene, 3);
        assert_eq!(scene, original);
    }
}

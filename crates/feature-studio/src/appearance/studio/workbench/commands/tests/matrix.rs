//! Exercise actual inspector actions. The TSV is emitted only under libtest,
//! never on the UI thread of a release build. A projected change is evidence
//! about the scene resolver, not a measurement of native pixels.
use super::*;
use scenes::motion::Safety;
use std::collections::BTreeMap;

fn sample(surface: Surface) -> Scene {
    let template = surface.template().unwrap();
    let mut scene = Preset::Blank.scene(template);
    let root = &mut scene.composition.as_mut().unwrap().root;
    root.children = template
        .blocks()
        .iter()
        .map(|&kind| Node::new(kind.id(), kind))
        .collect();
    scene.motion = None;
    scene
}

fn controls(scene: &Scene, surface: Surface, id: &str, event: Option<Event>) -> Vec<Edit> {
    let root = &scene.composition.as_ref().unwrap().root;
    let node = root.find(id).unwrap();
    let i = Inspector {
        scene,
        surface,
        node,
        root,
        resolved: root,
        shared: false,
        variant: None,
        style: node.style,
        displayed: node.style,
    };
    let mut rows = vec![];
    if let Some(event) = event {
        assert_eq!(
            i.motion(&mut rows, false, Some(event), MotionTool::Style),
            Some(event)
        );
    } else {
        i.properties(&Default::default(), &mut rows, true, facts(true));
    }
    rows.into_iter()
        .flatten()
        .filter_map(|b| match b.action {
            Action::Change(edit) if b.error.is_none() => Some(edit),
            _ => None,
        })
        .collect()
}

fn facts(media: bool) -> Facts {
    Facts {
        usable_rem: 80.,
        media,
        installed: true,
        provider: true,
        achievements: true,
        ..Default::default()
    }
}

fn profile() -> SceneChoice {
    SceneChoice {
        layout: true,
        motion: true,
        ..Default::default()
    }
}

fn layout(
    scene: &Scene,
    surface: Surface,
    media: bool,
) -> (Vec<(Kind, geometry::Rect)>, Option<scenes::Spacing>) {
    let prepared = scene.prepare(surface.id).unwrap();
    let mut f = facts(media);
    if surface.template() == Some(Template::Dashboard) {
        f.usable_rem = f32::from(scenes::Dashboard::MIN_SPLIT);
    }
    let plan = prepared.layout(&profile(), f).unwrap();
    (
        plan.nodes.iter().map(|p| (p.kind, p.rect)).collect(),
        plan.spacing,
    )
}

fn transitions(surface: Surface, scene: &Scene, node: &Node) {
    for &event in surface.template().unwrap().slot_events(node.kind) {
        let key = &node.id;
        let preset = Rule::preset(event, key, true);
        let install = Edit::Transition(preset.clone());
        assert!(
            controls(scene, surface, key, Some(event)).contains(&install),
            "{}.{key}.{event:?}",
            surface.id
        );
        let changed = scene.edited(surface.id, key, install).unwrap().0;
        let prepared = changed.prepare(surface.id).unwrap();
        for media in [true, false] {
            let f = facts(media);
            let play = prepared.playback(&profile(), Some(node.kind), event, f, Safety::default());
            let plan = prepared.layout(&profile(), f).unwrap();
            let preview = plan
                .get(key)
                .and_then(|n| plan.playback(n, &prepared, f, Some(event), 100, Safety::default()));
            assert_eq!(
                play, preview,
                "{}.{key}.{event:?} media={media}",
                surface.id
            );
            if media {
                assert!(play.is_some(), "{}.{key}.{event:?}", surface.id);
            }
        }
        let mut invalid = preset.clone();
        invalid.duration_ms = event.limit_ms() + 1;
        assert!(
            scene
                .edited(surface.id, key, Edit::Transition(invalid))
                .is_err()
        );
        let reset = Edit::Clear(event);
        assert!(controls(&changed, surface, key, Some(event)).contains(&reset));
        assert_eq!(&changed.edited(surface.id, key, reset).unwrap().0, scene);
        println!(
            "SCENE\t{}\t{key}\tmotion.{event:?}\tinherit\t{:?}\t{} ms\tplayback\tblock/group/surface\tclear",
            surface.id, preset.effect, preset.duration_ms
        );
    }
}

// Some constraints are intentionally inactive in a full-width column. Put
// them at the threshold before exercising the same inspector action again.
fn constrained(surface: Surface, scene: &Scene, key: &str, field: &str) -> Option<String> {
    let mut trial = scene.clone();
    let root = &mut trial.composition.as_mut()?.root;
    if field == "pin_banner" {
        let host = root.find_mut("root")?;
        let at = host.children.iter().position(|c| c.kind == Kind::Banner)?;
        let mut art = host.children.remove(at);
        art.style.width_percent = Some(60);
        root.children.insert(0, art);
    }
    let style = &mut root.find_mut(key)?.style;
    match field {
        "min_width" => {
            style.width_percent = Some(5);
            style.min_width = Some(4.);
        }
        "stack_below_rem" => style.stack_below_rem = Some(80),
        "align" | "x_percent" => style.width_percent = Some(50),
        "height" => style.height = Some(100.),
        "cell_min" => style.cell_min = Some(39.),
        "offset_x" | "shift_x" | "pivot_x" | "pivot_y" | "pin_banner" | "offset_y" | "shift_y" => {
            style.width_percent = Some(35);
            style.height = Some(2.);
            style.x_percent = Some(50);
            style.y_percent = Some(40);
        }
        _ => return None,
    }
    let base = *style;
    let before = layout(&trial, surface, true);
    for edit in controls(&trial, surface, key, None) {
        let Edit::Appearance { style, .. } = edit else {
            continue;
        };
        let data = serde_json::to_value(style).unwrap();
        let Some(value) = data.get(field) else {
            continue;
        };
        let mut changed_fields = data.clone();
        let original = serde_json::to_value(base).unwrap();
        if let Some(v) = original.get(field) {
            changed_fields[field] = v.clone();
        } else {
            changed_fields.as_object_mut()?.remove(field);
        }
        if changed_fields != original || style == base {
            continue;
        }
        let changed = trial.edited(surface.id, key, edit).unwrap().0;
        if layout(&changed, surface, true) != before {
            let _ = layout(&changed, surface, false);
            return Some(format!(
                "{} -> {value}",
                serde_json::to_value(base).unwrap()
            ));
        }
    }
    None
}

fn reject_invalid(surface: Surface, scene: &Scene, key: &str, field: &str) {
    let value = match field {
        "hidden" => serde_json::json!("true"),
        "align" => serde_json::json!("diagonal"),
        _ => serde_json::json!(999),
    };
    if let Ok(style) = serde_json::from_value::<Style>(serde_json::json!({(field):value})) {
        assert!(
            scene
                .edited(
                    surface.id,
                    key,
                    Edit::Appearance {
                        style,
                        portable: false,
                        shared: false
                    }
                )
                .is_err(),
            "{}.{key}.{field} accepted invalid input",
            surface.id
        );
    }
}

fn styles(surface: Surface, scene: &Scene, node: &Node) {
    let id = surface.id;
    let key = &node.id;
    let defaults = layout(scene, surface, true);
    let mut reported = BTreeMap::new();
    for action in controls(scene, surface, key, None) {
        let Edit::Appearance { style, .. } = &action else {
            continue;
        };
        if style == &Style::default() {
            continue;
        }
        let data = serde_json::to_value(style).unwrap();
        let changed = scene.edited(id, key, action).unwrap().0;
        let projected = layout(&changed, surface, true);
        let _ = layout(&changed, surface, false);
        let reset = controls(&changed, surface, key, None)
            .into_iter()
            .find(|e| matches!(e,Edit::Appearance{style,..} if style==&Style::default()))
            .unwrap_or_else(|| panic!("{id}.{key}: missing reset for {data}"));
        assert_eq!(&changed.edited(id, key, reset).unwrap().0, scene);
        for (name, value) in data.as_object().unwrap() {
            let result = reported.entry(name.clone()).or_insert(None);
            if matches!(
                name.as_str(),
                "tone"
                    | "rounding"
                    | "stroke"
                    | "art"
                    | "widget"
                    | "title_links"
                    | "dock"
                    | "spotlight"
                    | "deck"
                    | "separate"
            ) {
                let prepared = changed.prepare(id).unwrap();
                let plan = prepared.layout(&profile(), facts(true)).unwrap();
                let style = plan.get(key).unwrap().style;
                assert_eq!(&serde_json::to_value(style).unwrap()[name], value);
                let measured = match name.as_str() {
                    "deck" => prepared
                        .board(
                            Viewport::content(80., 1.),
                            42.,
                            facts(true),
                            &Default::default(),
                            scenes::board::Sources::SAMPLE,
                        )
                        .and_then(|p| p.get(key).map(|v| v.style.deck))
                        .is_some_and(|v| v == style.deck),
                    "separate" => style.separate == Some(true),
                    "art" => crate::host::pack_theme::studio_art::decoration(
                        style,
                        gpui_kit::black(),
                        1.,
                    )
                    .is_some(),
                    "widget" => style.widget.unwrap_or_default() != scenes::Widget::Playtime,
                    "title_links" => style
                        .title_links
                        .is_some_and(|links| links.iter().next().is_some()),
                    "dock" => {
                        prepared
                            .native_style(&profile(), node.kind, facts(true))
                            .unwrap()
                            .dock
                            == Some(scenes::Dock::End)
                    }
                    "spotlight" => {
                        style.spotlight.unwrap_or_default().fit(80., 50.) != scenes::Spotlight::Off
                    }
                    _ => style.framed(),
                };
                if measured {
                    *result = Some((value.to_string(), "desktop host"));
                }
                continue;
            }
            if name == "badge" {
                use scenes::Badge::*;
                assert_eq!(projected, defaults, "badges must not move native actions");
                let prepared = changed.prepare(id).unwrap();
                let plan = prepared.layout(&profile(), facts(true)).unwrap();
                let role = plan.get(key).unwrap().style.badge;
                let host = crate::host::pack_theme::scene::badge(
                    role,
                    "Caption".into(),
                    "Solstice",
                    true,
                    Some((6, Some(12))),
                );
                match role.unwrap() {
                    Caption => assert!(host.icon.is_none() && host.text.as_ref() == "Caption"),
                    Star => assert!(host.icon.is_some() && host.text.as_ref() == "Caption"),
                    Title => assert_eq!(host.text.as_ref(), "Solstice"),
                    Installation => assert!(
                        host.icon.is_some()
                            && !host.text.is_empty()
                            && host.text.as_ref() != "Caption"
                    ),
                    Achievements => {
                        assert_eq!(host.fraction, Some(0.5));
                        assert_eq!(host.text.as_ref(), "6 / 12");
                        *result = Some((value.to_string(), "native content"));
                    }
                }
                continue;
            }
            if result.is_some() {
                continue;
            }
            if node.kind == Kind::Groups && name == "align" {
                let mut groups = [0, 1, 2, 3];
                let style = changed
                    .prepare(id)
                    .unwrap()
                    .native_style(&profile(), node.kind, facts(true))
                    .unwrap();
                scenes::Rail::SETTINGS.order_groups(&mut groups, style.align);
                if groups == [0, 2, 1, 3] {
                    *result = Some((value.to_string(), "host order"));
                }
            } else if projected != defaults {
                *result = Some((value.to_string(), "projection"));
            }
        }
    }
    if reported.is_empty() {
        println!("SCENE\t{id}\t{key}\tgeometry\tnative\t-\t-\thost-owned\thost\t-");
    }
    for (name, witness) in reported {
        reject_invalid(surface, scene, key, &name);
        let (value, effect) = witness
            .or_else(|| constrained(surface, scene, key, &name).map(|v| (v, "constraint")))
            .unwrap_or_else(|| panic!("{id}.{key}.{name} has no measured effect"));
        let priority = match (surface.template().unwrap(), name.as_str()) {
            (
                Template::Navigation | Template::Settings | Template::QuickAccess,
                "gap" | "inset",
            ) => "inset/root/default",
            (Template::Library | Template::Home | Template::Game, "gap") if key == "root" => {
                "density/variant/base"
            }
            _ => "profile/variant/base",
        };
        println!(
            "SCENE\t{id}\t{key}\t{name}\tinherit\tinspector\t{value}\t{effect}\t{priority}\treset"
        );
    }
}

#[test]
fn registered_scene_matrix() {
    println!(
        "SCENE\tsurface\tblock\tfield\tdefault\tcontrol\texample\tevidence\tpriority\trestore"
    );
    for &(id, template) in EDITABLE {
        let surface = Surface {
            id,
            policy: Policy::Editable(template),
        };
        let scene = sample(surface);
        let root = &scene.composition.as_ref().unwrap().root;
        root.visit(&mut |node, _| {
            styles(surface, &scene, node);
            transitions(surface, &scene, node);
        });
        if template == Template::Home {
            assert!(
                !controls(&scene, surface, "hero", None)
                    .iter()
                    .any(|e| matches!(e, Edit::After(_) | Edit::Before(_))
                        || matches!(e,Edit::Appearance{style,..} if style.order.is_some()))
            );
            assert!(
                scene
                    .preview_edit(id, "installed", Edit::Before("hero".into()))
                    .is_err()
            );
        }
        if template.allows_reorder() {
            for kind in [Kind::Row, Kind::Grid] {
                let mut group = scene.clone();
                let root = &mut group.composition.as_mut().unwrap().root;
                root.kind = kind;
                root.id = kind.id().into();
                let root = &group.composition.as_ref().unwrap().root;
                styles(surface, &group, root);
            }
        }
        if template == Template::Game {
            let mut stage = scene.clone();
            let root = &mut stage.composition.as_mut().unwrap().root;
            let mut layer = Node::new("layer", Kind::Layer);
            layer.caption = Some("Orion".into());
            *root = Node::group("stack", Kind::Stack, vec![layer, root.clone()]);
            let root = &stage.composition.as_ref().unwrap().root;
            styles(surface, &stage, root);
            assert!(
                !controls(&stage, surface, "layer", None)
                    .iter()
                    .any(|a| matches!(a, Edit::After(_) | Edit::Before(_))
                        || matches!(a,Edit::Appearance{style,..} if style.order.is_some()))
            );
            transitions(surface, &stage, &root.children[0]);
            let across = Edit::Before("root".into());
            assert!(stage.edited(id, "layer", across.clone()).is_err());
            assert!(stage.preview_edit(id, "layer", across).is_err());
            let mut second = Node::new("back", Kind::Layer);
            second.caption = Some("Sky".into());
            second.style.y_percent = Some(80);
            stage
                .composition
                .as_mut()
                .unwrap()
                .root
                .children
                .insert(2, second);
            let root = &stage.composition.as_ref().unwrap().root;
            assert!(controls(&stage, surface, "layer", None).contains(&Edit::After("back".into())));
            styles(surface, &stage, &root.children[0]);
        }
    }
}

#[test]
fn add_all_registered_screens_is_non_destructive_and_one_undo() {
    use irori_packs::share::studio::Session;
    let mut d = Design::template().unwrap();
    d.scenes_mut().clear();
    let list: Vec<_> = EDITABLE
        .iter()
        .map(|&(id, t)| Surface {
            id,
            policy: Policy::Editable(t),
        })
        .collect();
    let game = Preset::Cinema.scene(Template::Game);
    d.scenes_mut().insert("desktop.game".into(), game.clone());
    let mut history = Session::new(d);
    assert!(history.change(|d| complete_screens(d, &list)));
    assert!(missing_screens(history.current(), &list).is_empty());
    let doc = history.current();
    assert_eq!(doc.scenes.get("desktop.game"), Some(&game));
    for s in &list {
        let scene = doc.scenes.get(s.id).unwrap();
        let prepared = scene.prepare(s.id).unwrap();
        assert!(
            prepared.layout(&profile(), facts(true)).is_some(),
            "{}",
            s.id
        );
        let event = *s.template().unwrap().events().first().unwrap();
        let mut rule = Rule::preset(event, "surface", false);
        rule.keyframes = vec![scenes::motion::Keyframe {
            at: 45,
            value: 70,
            ease: Some(scenes::motion::Curve::Smooth),
        }];
        let id = &scene.composition.as_ref().unwrap().root.id;
        let (edited, _) = scene.edited(s.id, id, Edit::Transition(rule)).unwrap();
        assert!(edited.prepare(s.id).unwrap().motion.is_some());
    }
    assert!(history.step(false));
    assert_eq!(history.current().scenes.len(), 1);
    assert!(history.step(true));
    assert_eq!(history.current().scenes.len(), list.len());
}

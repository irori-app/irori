mod desktop_contract;
mod properties;
use super::motion::*;
use super::*;
use crate::{ValidationProfile, share::studio::Design};
use serde_json::json;

fn scene() -> Scene {
    Preset::Cinema.scene(Template::Game)
}

#[test]
fn every_screen_has_a_usable_sample_and_a_recoverable_default() {
    for &(id, template) in crate::surfaces::EDITABLE {
        for preset in [
            Preset::Blank,
            Preset::Cinema,
            Preset::Compact,
            Preset::Showcase,
        ] {
            let scene = preset.scene(template);
            let prepared = scene.prepare(id).unwrap();
            assert!(prepared.root.is_some());
            assert!(Scene::default().prepare(id).unwrap().root.is_none());
            assert_eq!(
                serde_json::from_value::<Scene>(json!(scene)).unwrap(),
                scene
            );
        }
    }
    for id in [
        "native.sheet",
        "native.dialog",
        "overlay.power",
        "drawer.end-session",
        "future.surface",
    ] {
        assert!(scene().prepare(id).is_err());
    }
}

#[test]
fn all_events_obey_delay_sequence_and_hard_stop() {
    use std::sync::Arc;
    for event in Event::ALL {
        let template = match event {
            Event::QuickAccess => Template::QuickAccess,
            Event::Achievement => Template::Achievement,
            Event::Launch => Template::Launch,
            Event::Menu => Template::Menu,
            _ => Template::Game,
        };
        for &effect in event.effects() {
            let mut rule = Rule::preset(event, "surface", true);
            rule.effect = effect;
            rule.delay_ms = 8;
            rule.duration_ms = event.limit_ms() - 8;
            let ids = ["one".to_string(), "two".to_string()].into_iter().collect();
            let mut motion = Motion {
                version: 1,
                rules: vec![rule.clone()],
            };
            motion.check(template, &ids).unwrap();
            motion.rules[0].delay_ms += 1;
            assert!(motion.check(template, &ids).is_err());
            if effect == Effect::Sequence {
                motion.rules[0].delay_ms = 8;
                motion.rules[0].stagger_ms = 1;
                assert!(motion.check(template, &ids).is_err());
            }
            let p = rule.start(Facts::default(), 0, Safety::default());
            if effect == Effect::None {
                assert!(p.is_none());
                continue;
            }
            let p = p.unwrap();
            assert_eq!(p.sample(0), p.sample(8));
            let mid = p.sample(u64::from(event.limit_ms()) / 2);
            assert_ne!(mid, Frame::REST);
            assert!(mid.scale <= 1.05);
            assert_eq!(p.sample(u64::from(event.limit_ms())), Frame::REST);
            let mut track = Track::default();
            let old = Arc::new("old");
            let first = track.replace(100, Some(p), Some(old.clone()));
            assert!(track.frame(101, Safety::default()).is_some());
            let second = track.replace(103, Some(p), None);
            assert!(!track.current(first) && track.current(second));
            assert_eq!(Arc::strong_count(&old), 1);
            assert!(
                track
                    .frame(
                        104,
                        Safety {
                            reduced: true,
                            ..Default::default()
                        }
                    )
                    .is_none()
            );
            assert!(track.frame(105, Safety::default()).is_none());
            assert!(!track.current(second));
            for policy in [
                Safety {
                    hidden: true,
                    ..Default::default()
                },
                Safety {
                    power_saver: true,
                    ..Default::default()
                },
                Safety {
                    high_contrast: true,
                    ..Default::default()
                },
                Safety {
                    opaque: true,
                    ..Default::default()
                },
                Safety {
                    repeating: true,
                    ..Default::default()
                },
            ] {
                assert!(rule.start(Facts::default(), 0, policy).is_none());
            }
        }
    }
}

#[test]
fn keep_valid_layout_when_motion_is_bad_and_reject_required_errors() {
    let mut m = Design::template()
        .unwrap()
        .review()
        .unwrap()
        .manifest()
        .clone();
    m.extra
        .insert("scenes".into(), json!({"desktop.game": scene()}));
    let mut issues = Vec::new();
    let prepared = Compiled::read(&m, &mut issues);
    assert!(issues.is_empty());
    let raw = m.extra.get_mut("scenes").unwrap();
    raw["desktop.game"]["motion"]["rules"][0]["duration_ms"] = json!(241);
    let fallback = Compiled::read(&m, &mut issues);
    assert_eq!(
        prepared.0["desktop.game"].root,
        fallback.0["desktop.game"].root
    );
    assert!(
        fallback.0["desktop.game"]
            .motion
            .as_ref()
            .unwrap()
            .rules
            .is_empty()
    );
    assert_eq!(issues[0].field_path, "scenes.desktop.game.motion");
    m.extra
        .insert("min_irori_version".into(), json!(env!("CARGO_PKG_VERSION")));
    m.extra.insert(
        "requires_features".into(),
        json!(["scenes.desktop.game.composition.v1"]),
    );
    m.validate_for_profile(ValidationProfile::HubStrict)
        .unwrap();
    m.extra
        .insert("min_irori_version".into(), json!("9000.0.0"));
    assert!(
        m.validate_for_profile(ValidationProfile::HubStrict)
            .is_err()
    );
    m.extra
        .insert("min_irori_version".into(), json!(env!("CARGO_PKG_VERSION")));
    m.extra.insert(
        "requires_features".into(),
        json!(["scenes.desktop.game.motion.v1"]),
    );
    assert!(
        m.validate_for_profile(ValidationProfile::HubStrict)
            .is_err()
    );
}

#[test]
fn reject_missing_essential_duplicate_or_deep_nodes_and_scripts() {
    let doc = scene().composition.unwrap();
    for id in ["identity", "actions", "details", "root"] {
        let mut broken = doc.clone();
        broken.root.find_mut(id).unwrap().narrow(Style {
            hidden: Some(true),
            ..Default::default()
        });
        assert!(broken.expand(Template::Game).is_err());
    }
    let mut bad = doc.clone();
    bad.root.children.push(Node::new("title", Kind::Row));
    assert!(bad.expand(Template::Game).is_err());
    let mut bad = doc.clone();
    bad.root.find_mut("actions").unwrap().style.x_percent = Some(10);
    assert!(bad.expand(Template::Game).is_err());
    let mut deep = doc.clone();
    for i in 0..7 {
        deep.root = Node::group(&format!("d{i}"), Kind::Column, vec![deep.root]);
    }
    assert!(deep.expand(Template::Game).is_err());
    let mut raw = json!(doc);
    raw["root"]["style"]["script"] = json!("loop");
    assert!(serde_json::from_value::<Composition>(raw).is_err());
}

#[test]
fn cycles_and_limits_are_checked_after_expanding_linked_components() {
    let mut doc = scene().composition.unwrap();
    let mut link = Node::new("stamp", Kind::Instance);
    link.component = Some("card".into());
    doc.components.insert(
        "card".into(),
        Component {
            name: "Card".into(),
            version: 1,
            license: "MIT".into(),
            credits: "Studio".into(),
            root: link.clone(),
        },
    );
    assert!(doc.expand(Template::Game).is_err());
    doc.components.get_mut("card").unwrap().root = Node::new("stamp", Kind::Layer);
    doc.root
        .find_mut("stage")
        .unwrap()
        .children
        .push(link.clone());
    let (root, _) = doc.expand(Template::Game).unwrap();
    assert_eq!(root.find("stamp").unwrap().kind, Kind::Layer);
    for n in 1..=2 {
        link.id = format!("stamp-{n}");
        doc.root
            .find_mut("stage")
            .unwrap()
            .children
            .push(link.clone());
    }
    assert!(doc.expand(Template::Game).is_err());
    let mut doc = scene().composition.unwrap();
    doc.components.insert(
        "card".into(),
        Component {
            name: "Card".into(),
            version: 1,
            credits: "Studio".into(),
            license: "MIT".into(),
            root: Node::group(
                "card",
                Kind::Column,
                (0..10)
                    .map(|i| Node::new(format!("empty{i}"), Kind::Row))
                    .collect(),
            ),
        },
    );
    for n in 0..6 {
        link.id = format!("i{n}");
        doc.root.children.push(link.clone());
    }
    assert!(doc.expand(Template::Game).is_err());
}

#[test]
fn zoom_scale_and_shell_use_the_content_viewport_for_both_renderers() {
    use super::geometry::*;
    let mut page = crate::regions::example_regions(true).unwrap().0;
    page.stack_below_rem = 75;
    let scene = Preset::Compact
        .scene(Template::Game)
        .prepare("desktop.game")
        .unwrap();
    for (width, rem, zoom, shell, expected) in [
        (1280., 16., 1., 0., true),
        (1280., 18., 1., 0., false),
        (1280., 16., 1., 81., false),
        (1199.9, 16., 1., 0., false),
        (1200., 16., 1., 0., true),
        (1200.1, 16., 1., 0., true),
        (1800., 16., 1.5, 0., true),
        (1800., 16., 2., 0., false),
    ] {
        let viewport = Viewport {
            width_px: width,
            rem_px: rem,
            zoom,
            shell_px: shell,
        };
        assert_eq!(page.tracks(viewport.usable_rem()).0, expected);
        let plan = resolve(
            &scene,
            viewport,
            Facts::default(),
            &Choices::default(),
            |_, _| 3.,
        )
        .unwrap();
        assert_eq!(plan.get("root").unwrap().stacked, !expected);
        assert!(plan.get("actions").unwrap().rect.height >= 2.);
    }
}

#[test]
fn absent_roles_collapse_before_grid_assignment_and_focus_recovers() {
    use super::geometry::*;
    let mut scene = Preset::Showcase.scene(Template::Game);
    let grid = scene
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("spotlight")
        .unwrap();
    let badge = grid.children.remove(0);
    grid.children.insert(
        0,
        Node::group("achievement-group", Kind::Column, vec![badge]),
    );
    let scene = scene.prepare("desktop.game").unwrap();
    let view = Viewport::content(1600., 16.);
    let facts = Facts {
        provider: true,
        media: true,
        achievements: true,
        ..Default::default()
    };
    let run = |facts| resolve(&scene, view, facts, &Choices::default(), |_, _| 3.).unwrap();
    let before = run(facts);
    let after = run(Facts {
        achievements: false,
        provider: false,
        ..facts
    });
    assert!(before.neighbor("achievements", Direction::Right).is_some());
    assert_eq!(after.get("media").unwrap().rect.width, view.usable_rem());
    assert_eq!(after.recover(&before, "extensions"), Some("media"));
    assert!(after.get("achievement-group").is_none());
    assert_eq!(
        after.focus_order().collect::<Vec<_>>(),
        ["actions", "information", "media"]
    );
}

#[test]
fn selected_variant_changes_only_its_fields_and_local_choices_win() {
    use super::geometry::*;
    let mut scene = Preset::Compact.scene(Template::Game);
    let cover = scene
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("cover")
        .unwrap();
    cover.variants.push(Variant {
        name: "large".into(),
        when: Conditions {
            from_rem: Some(120),
            ..Default::default()
        },
        style: Style {
            align: Some(Anchor::End),
            ..Default::default()
        },
    });
    let scene = scene.prepare("desktop.game").unwrap();
    let mut choices = Choices {
        selected: Some("large".into()),
        ..Default::default()
    };
    let run = |choices: &Choices| {
        resolve(
            &scene,
            Viewport::content(1280., 18.),
            Facts::default(),
            choices,
            |_, _| 3.,
        )
        .unwrap()
    };
    let plan = run(&choices);
    let cover = plan.get("cover").unwrap();
    assert_eq!(cover.source, Source::Selected("large"));
    assert_eq!(cover.style.max_width, Some(7.));
    choices.overrides.insert(
        "cover".into(),
        Style {
            max_width: Some(6.),
            ..Default::default()
        },
    );
    let plan = run(&choices);
    assert_eq!(plan.get("cover").unwrap().source, Source::Local);
    assert_eq!(plan.get("cover").unwrap().rect.width, 6.);
    assert_eq!(
        plan.get("rail").unwrap().rect.width,
        plan.get("root").unwrap().rect.width
    );
}

#[test]
fn fourth_layout_is_possible_using_transactional_edits_only() {
    let mut scene = Preset::Blank.scene(Template::Game);
    let game = "desktop.game";
    let mut do_edit = |id: &str, edit| {
        let (next, selected) = scene.edited(game, id, edit).unwrap();
        scene = next;
        selected
    };
    let row = do_edit("title", Edit::Wrap(Kind::Row));
    let stage = do_edit("title", Edit::Wrap(Kind::Stack));
    do_edit(&row, Edit::Insert(Kind::Cover));
    do_edit(&stage, Edit::Insert(Kind::Banner));
    let layer = do_edit(&stage, Edit::Insert(Kind::Layer));
    do_edit(&layer, Edit::Caption("Orion".into()));
    do_edit(
        &layer,
        Edit::Link {
            name: "Orion".into(),
            license: "CC0".into(),
            credits: "Studio".into(),
        },
    );
    let copy = do_edit(&layer, Edit::Duplicate);
    let set = |x, shared| Edit::Appearance {
        portable: false,
        shared,
        style: Style {
            x_percent: Some(x),
            ..Default::default()
        },
    };
    do_edit(&copy, set(85, false));
    do_edit(&layer, set(30, true));
    do_edit(
        "cover",
        Edit::Appearance {
            portable: true,
            shared: false,
            style: Style {
                width_percent: Some(25),
                ..Default::default()
            },
        },
    );
    do_edit(
        "cover",
        Edit::Transition(Rule::preset(Event::Select, "cover", true)),
    );
    let before = scene.prepare(game).unwrap();
    let tree = before.root.as_ref().unwrap();
    assert_eq!(tree.find(&layer).unwrap().style.x_percent, Some(30));
    assert_eq!(tree.find(&copy).unwrap().style.x_percent, Some(85));
    let describe = |name: &str| Edit::Describe {
        name: name.into(),
        license: "CC0".into(),
        credits: "Studio".into(),
    };
    let (renamed, _) = scene.edited(game, &copy, describe("Sky")).unwrap();
    let card = renamed
        .composition
        .as_ref()
        .unwrap()
        .components
        .values()
        .next()
        .unwrap();
    assert_eq!(card.name, "Sky");
    assert_eq!(card.version, 3);
    assert!(
        scene
            .edited(game, &copy, describe("/private/path"))
            .is_err()
    );
    let (detached, _) = scene.edited(game, &copy, Edit::Unlink).unwrap();
    assert_eq!(detached.prepare(game).unwrap(), before);
    assert!(scene.edited(game, "title", Edit::Remove).is_err());
    assert!(scene.edited(game, "actions", Edit::Duplicate).is_err());
    assert!(scene.edited(game, "root", Edit::Into(row.clone())).is_err());
    let (moved, _) = scene.edited(game, "actions", Edit::Into(row)).unwrap();
    assert_ne!(moved, scene);
    let (removed, _) = scene.edited(game, "cover", Edit::Remove).unwrap();
    assert!(removed.motion.is_none());
    assert_eq!(scene.prepare(game).unwrap(), before);
}

#[test]
fn hidden_choices_never_inherit_an_unrelated_packs_override() {
    use irori_settings_schema::settings::{Density, SceneChoice};
    let p = SceneChoice {
        layout: true,
        cover_right: Some(true),
        intensity: Some(15),
        density: Some(Density::Compact),
        ..Default::default()
    };
    let mut game = Preset::Compact.scene(Template::Game);
    game.options = Options::default();
    let facts = Facts {
        usable_rem: 90.,
        ..Default::default()
    };
    let left = game.prepare("desktop.game").unwrap();
    let plan = left.layout(&p, facts).unwrap();
    assert!(plan.get("cover").unwrap().rect.x < plan.get("title").unwrap().rect.x);
    game.options.cover_right = Some(false);
    let right = game.prepare("desktop.game").unwrap();
    let plan = right.layout(&p, facts).unwrap();
    assert!(plan.get("cover").unwrap().rect.x > plan.get("title").unwrap().rect.x);
    assert_eq!(right.options.resolve(&p).density, None);
    assert!(game.options.check(Template::Launch).is_err());
    game.options.intensity = Some(101);
    assert!(game.prepare("desktop.game").is_err());
}

#[test]
fn preview_and_host_apply_the_same_group_motion_and_skip_zero_intensity() {
    use crate::scenes::geometry::{GameFlow, Viewport};
    use irori_settings_schema::settings::SceneChoice;
    let mut scene = Preset::Compact.scene(Template::Game);
    let rule = Rule::preset(Event::Page, "rail", true);
    scene.motion.as_mut().unwrap().rules = vec![rule];
    let prepared = scene.prepare("desktop.game").unwrap();
    let prefs = SceneChoice {
        layout: true,
        motion: true,
        ..Default::default()
    };
    let flow = GameFlow::resolve(
        &prepared,
        Viewport::content(1280., 16.),
        Facts::default(),
        &prefs,
    )
    .unwrap();
    let actions = flow.plan.get("actions").unwrap();
    let host = flow.playback(actions, Default::default()).unwrap();
    let sample = flow
        .plan
        .playback(
            actions,
            &prepared,
            flow.facts,
            Some(Event::Page),
            100,
            Default::default(),
        )
        .unwrap();
    assert_eq!(host.sample(30), sample.sample(30));
    assert!(host.sample(30).for_control().tint > 0.);
    assert_eq!(sample.sample(30).for_control().y_rem, 0.);
    assert!(
        flow.plan
            .playback(actions, &prepared, flow.facts, None, 0, Default::default())
            .is_none()
    );
    assert!(
        flow.playback(flow.plan.get("title").unwrap(), Default::default())
            .is_none()
    );
}

#[test]
fn projected_hosts_follow_studio_inheritance_and_group_visibility() {
    use irori_settings_schema::settings::SceneChoice;
    let prefs = SceneChoice {
        layout: true,
        motion: true,
        ..Default::default()
    };
    for &(id, template) in crate::surfaces::EDITABLE {
        let mut design = Preset::Cinema.scene(template);
        let event = template.events()[0];
        let mut group = Rule::preset(event, "root", true);
        group.duration_ms = 80;
        design.motion = Some(Motion {
            version: 1,
            rules: vec![group],
        });
        let scene = design.prepare(id).unwrap();
        let facts = Facts {
            usable_rem: 90.,
            media: true,
            installed: true,
            provider: true,
            achievements: true,
            ..Default::default()
        };
        let plan = scene.layout(&prefs, facts).unwrap();
        for p in plan.nodes.iter().filter(|p| !p.kind.container()) {
            let expected = plan.playback(p, &scene, facts, Some(event), 100, Safety::default());
            assert!(expected.is_some());
            assert_eq!(
                scene.playback(&prefs, Some(p.kind), event, facts, Safety::default()),
                expected,
                "{id}/{}",
                p.id
            );
        }
    }
}

#[test]
fn a_hidden_native_target_does_not_borrow_another_blocks_animation() {
    use irori_settings_schema::settings::SceneChoice;
    let prefs = SceneChoice {
        layout: true,
        motion: true,
        ..Default::default()
    };
    let mut design = Preset::Cinema.scene(Template::Navigation);
    design
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("shortcuts")
        .unwrap()
        .narrow(Style {
            hidden: Some(true),
            ..Default::default()
        });
    let scene = design.prepare("desktop.navigation").unwrap();
    for width in [74., 75., 76.] {
        let f = Facts {
            usable_rem: width,
            ..Default::default()
        };
        let appear = width >= 75.;
        assert_eq!(
            scene.native_style(&prefs, Kind::Shortcuts, f).is_some(),
            appear
        );
        assert_eq!(
            scene
                .playback(
                    &prefs,
                    Some(Kind::Shortcuts),
                    Event::Page,
                    f,
                    Safety::default()
                )
                .is_some(),
            appear
        );
    }
}

#[test]
fn native_rails_and_lists_use_the_active_breakpoint_and_keep_recovery_reachable() {
    use irori_settings_schema::settings::{Density, SceneChoice};
    let mut prefs = SceneChoice {
        layout: true,
        ..Default::default()
    };
    for (id, template, kind) in [
        ("desktop.navigation", Template::Navigation, Kind::Links),
        ("desktop.settings", Template::Settings, Kind::Groups),
        ("desktop.library", Template::Library, Kind::Cards),
        ("drawer.root", Template::QuickAccess, Kind::Rows),
    ] {
        let mut design = Preset::Cinema.scene(template);
        let root = &mut design.composition.as_mut().unwrap().root;
        root.narrow(Style {
            gap: Some(0.25),
            ..Default::default()
        });
        let item = root.find_mut(kind.id()).unwrap();
        item.style.width_percent = Some(20);
        item.narrow(Style {
            width_percent: Some(5),
            ..Default::default()
        });
        let scene = design.prepare(id).unwrap();
        for (width, expected, gap) in [(74., 11., 0.25), (75., 15., 1.), (110., 20., 1.)] {
            let facts = Facts {
                usable_rem: width,
                ..Default::default()
            };
            let inspect = scene.layout(&prefs, facts).unwrap();
            let style = scene.native_style(&prefs, kind, facts).unwrap();
            assert_eq!(style, inspect.get(kind.id()).unwrap().style);
            assert!((style.rail_width(width, 13.75, 11., 20.) - expected).abs() < 0.01);
            assert_eq!(scene.native_gap(&prefs, facts), Some(gap));
        }
        prefs.layout = false;
        assert!(scene.native_gap(&prefs, Facts::default()).is_none());
        prefs.layout = true;
        if template == Template::Library {
            design.options.density = Some(Density::Compact);
            prefs.density = Some(Density::Spacious);
            assert_eq!(
                design
                    .prepare(id)
                    .unwrap()
                    .native_gap(&prefs, Facts::default()),
                Some(1.25)
            );
        }
    }
}

#[test]
fn every_registered_block_round_trips_a_visible_change_and_returns_to_default() {
    use irori_settings_schema::settings::SceneChoice;
    let facts = Facts {
        usable_rem: 90.,
        media: true,
        installed: true,
        achievements: true,
        provider: true,
        ..Default::default()
    };
    let mut profile = SceneChoice {
        layout: true,
        motion: true,
        ..Default::default()
    };
    for &(id, template) in crate::surfaces::EDITABLE {
        let mut design = Preset::Cinema.scene(template);
        // Include optional roles such as a game logo even when the creative
        // example does not use one. No second inventory of screens or blocks.
        let root = Node::group(
            "root",
            Kind::Column,
            template
                .blocks()
                .iter()
                .copied()
                .map(examples::block)
                .collect(),
        );
        design.composition = Some(Composition::new(root));
        design.motion = None;
        let base = design.prepare(id).unwrap();
        let before = base.layout(&profile, facts).unwrap();
        for &kind in template.blocks() {
            let key = kind.id();
            let old = before.get(key).unwrap();
            // Shortcuts share the side rail. Changing their own legacy inset
            // is not a supported control. Change the owner and measure both.
            let (target, style) = match template.rail() {
                _ if template == Template::Achievement => (
                    "notice",
                    Style {
                        inset: Some(1.5),
                        ..before.get("notice").unwrap().style
                    },
                ),
                Some(rail) if kind == Kind::Shortcuts => (
                    rail.block.id(),
                    rail.edit(before.get(rail.block.id()).unwrap().style, Some(rail.min)),
                ),
                Some(rail) if rail.padding.is_some() => (
                    key,
                    Style {
                        inset: Some(1.5),
                        ..old.style
                    },
                ),
                _ => (
                    key,
                    Style {
                        inset: Some(0.5),
                        ..old.style
                    },
                ),
            };
            let (changed, _) = design
                .edited(
                    id,
                    target,
                    Edit::Appearance {
                        style,
                        portable: false,
                        shared: false,
                    },
                )
                .unwrap();
            let prepared = changed.prepare(id).unwrap();
            let actual = prepared.layout(&profile, facts).unwrap();
            let new = actual.get(key).unwrap();
            if template == Template::QuickAccess {
                assert_eq!(new.rect, old.rect, "{id}/{key} radius moved hit target");
                assert_eq!(actual.spacing.unwrap().gap, 0.5);
                assert_ne!(actual.spacing, before.spacing, "{id}/{key} radius");
            } else if template == Template::Achievement {
                assert_eq!(
                    new.rect.x,
                    old.rect.x + 0.5,
                    "{id}/{key} notification padding"
                );
                if kind == Kind::Notice {
                    assert_eq!(new.rect.width, old.rect.width - 1.);
                }
            } else if target == key {
                assert!(
                    new.rect.height > old.rect.height,
                    "{id}/{key} inset had no effect"
                );
            } else {
                assert!(
                    new.rect.width < old.rect.width,
                    "{id}/{key} width had no effect"
                );
                assert_eq!(new.rect.width, actual.get(target).unwrap().rect.width);
            }
            assert_eq!(
                prepared.native_style(&profile, kind, facts),
                Some(new.style)
            );
            assert_eq!(actual.get(target).unwrap().style, style);
            profile.layout = false;
            assert!(prepared.layout(&profile, facts).is_none());
            assert!(prepared.native_style(&profile, kind, facts).is_none());
            profile.layout = true;
            let (restored, _) = changed
                .edited(
                    id,
                    target,
                    Edit::Appearance {
                        style: before.get(target).unwrap().style,
                        portable: false,
                        shared: false,
                    },
                )
                .unwrap();
            assert_eq!(restored, design, "{id}/{key} reset changed the design");
        }
    }
}

#[test]
fn library_details_use_each_games_facts_and_restore_native_metadata() {
    use irori_settings_schema::settings::SceneChoice;
    for id in ["desktop.library", "screen.library"] {
        let mut s = Preset::Compact.scene(Template::Library);
        let root = &mut s.composition.as_mut().unwrap().root;
        root.find_mut("information").unwrap().when.media = Some(true);
        root.find_mut("badges").unwrap().when.installed = Some(true);
        let p = s.prepare(id).unwrap();
        let mut choice = SceneChoice {
            layout: true,
            ..Default::default()
        };
        for (installed, media) in [(true, false), (false, true), (false, false), (true, true)] {
            let facts = Facts {
                installed,
                media,
                usable_rem: 80.,
                ..Default::default()
            };
            let details = p.library_details(&choice, facts);
            let preview = p.layout(&choice, facts).unwrap();
            assert_eq!(details.information, media);
            assert_eq!(details.information, preview.get("information").is_some());
            assert_eq!(details.badges, installed);
            assert_eq!(details.badges, preview.get("badges").is_some());
        }
        choice.layout = false;
        assert_eq!(
            p.library_details(&choice, Facts::default()),
            LibraryDetails::default()
        );
    }
}

#[test]
fn flattened_overlay_inherits_motion_from_the_closest_authored_group() {
    let prefs = irori_settings_schema::settings::SceneChoice {
        layout: true,
        motion: true,
        ..Default::default()
    };
    for (id, template, kind) in [
        ("drawer.root", Template::QuickAccess, Kind::Rows),
        ("window.achievement", Template::Achievement, Kind::Notice),
    ] {
        let mut design = Preset::Cinema.scene(template);
        let root = &mut design.composition.as_mut().unwrap().root;
        let children = std::mem::take(&mut root.children);
        root.children
            .push(Node::group("inner", Kind::Column, children));
        let event = template.events()[0];
        let mut rule = Rule::preset(event, "inner", false);
        rule.duration_ms = 90;
        design.motion.as_mut().unwrap().rules.push(rule);
        let scene = design.prepare(id).unwrap();
        let f = Facts {
            usable_rem: 80.,
            ..Default::default()
        };
        let plan = scene.layout(&prefs, f).unwrap();
        assert!(plan.get("inner").is_none());
        let item = plan.get(kind.id()).unwrap();
        let studio = plan.playback(item, &scene, f, Some(event), 100, Safety::default());
        assert_eq!(studio.unwrap().total_ms(), 90, "{id}");
        assert_eq!(
            studio,
            scene.playback(&prefs, Some(kind), event, f, Safety::default())
        );
    }
}

#[test]
fn library_display_requires_an_offer_and_never_changes_the_native_actions() {
    use irori_settings_schema::settings::{CoverCaption, ListRowSize, SceneChoice};
    let mut s = Preset::Compact.scene(Template::Library);
    let mut profile = SceneChoice {
        layout: true,
        details: Some(false),
        caption: Some(CoverCaption::Title),
        row_size: Some(ListRowSize::Large),
        ..Default::default()
    };
    let f = Facts {
        usable_rem: 80.,
        ..Default::default()
    };
    let defaults = s.prepare("desktop.library").unwrap();
    assert!(defaults.library_details(&profile, f).information);
    assert_eq!(defaults.options.resolve(&profile), defaults.options);
    s.options.details = Some(true);
    for id in ["desktop.library", "screen.library"] {
        let p = s.prepare(id).unwrap();
        let plan = p.layout(&profile, f).unwrap();
        assert!(!p.library_details(&profile, f).information);
        assert!(plan.get("information").is_none());
        assert!(plan.get("cards").is_some());
        assert!(plan.get("filters").is_some());
        assert_eq!(plan.display.caption, None);
        profile.details = None;
        assert!(p.layout(&profile, f).unwrap().get("information").is_some());
        profile.details = Some(false);
    }
    s.options.filter_label = Some(true);
    assert!(!s.options.filter_text(85.99));
    assert!(s.options.filter_text(86.));
    let mut manifest = Design::template()
        .unwrap()
        .review()
        .unwrap()
        .manifest()
        .clone();
    manifest
        .extra
        .insert("scenes".into(), json!({"screen.library": s}));
    let mut warnings = Vec::new();
    let compiled = Compiled::read(&manifest, &mut warnings);
    assert_eq!(compiled.0["screen.library"].options, Options::default());
    assert_eq!(warnings.len(), 1);
    assert!(s.prepare("screen.library").is_err());
    s.options.caption = Some(CoverCaption::Full);
    s.options.row_size = Some(ListRowSize::Compact);
    assert!(s.prepare("screen.library").is_err());
    let p = s.prepare("desktop.library").unwrap();
    let applied = p.layout(&profile, f).unwrap().display;
    assert_eq!(applied.caption, Some(CoverCaption::Title));
    assert_eq!(applied.row_size, Some(ListRowSize::Large));
    profile.caption = None;
    profile.row_size = None;
    assert_eq!(p.options.resolve(&profile).caption, s.options.caption);
    assert_eq!(p.options.resolve(&profile).row_size, s.options.row_size);
    for bad in [
        json!({"details":1}),
        json!({"caption":"unknown"}),
        json!({"row_size":"huge"}),
    ] {
        assert!(serde_json::from_value::<Options>(bad).is_err());
    }
    let mut blank = Preset::Blank.scene(Template::Library);
    blank.options.details = Some(false);
    assert!(blank.prepare("desktop.library").is_err());
}

mod dashboard;

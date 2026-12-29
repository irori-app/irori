//! A stored value by itself is not evidence that a control works. Check
//! measured rectangles, reading order and visibility before and after reset.
use super::*;
use geometry::{GameFlow, Plan, Rect, Viewport};
use irori_core::settings::SceneChoice;

const GAME: &str = "desktop.game";

fn project() -> Scene {
    use Kind::*;
    let mut cover = Node::new("cover", Cover);
    cover.style.width_percent = Some(25);
    let row = Node::group("row", Row, vec![cover, Node::new("banner", Banner)]);
    let mut layer = Node::new("layer", Layer);
    layer.style.width_percent = Some(30);
    layer.style.height = Some(2.);
    let mut stack = Node::group("stage", Stack, vec![layer, Node::new("title", Title)]);
    stack.style.aspect = Some(2.);
    let grid = Node::group(
        "grid",
        Grid,
        vec![
            Node::new("actions", Actions),
            Node::new("information", Information),
            Node::new("media", Media),
        ],
    );
    Scene {
        composition: Some(Composition::new(Node::group(
            "root",
            Column,
            vec![row, stack, grid],
        ))),
        ..Default::default()
    }
}

fn measure(scene: &Scene, width: f32) -> Vec<(String, Rect)> {
    let prepared = scene.prepare(GAME).unwrap();
    let view = Viewport::content(width * 16., 16.);
    let facts = Facts {
        usable_rem: width,
        media: true,
        ..Default::default()
    };
    let profile = SceneChoice {
        layout: true,
        ..Default::default()
    };
    let preview = prepared.layout(&profile, facts).unwrap();
    let host = GameFlow::resolve(&prepared, view, facts, &profile).unwrap();
    let positions = |plan: &Plan<'_>| {
        plan.nodes
            .iter()
            .map(|p| (p.id.to_owned(), p.rect))
            .collect::<Vec<_>>()
    };
    let measured = positions(&preview);
    assert_eq!(measured, positions(&host.plan));
    assert!(GameFlow::resolve(&prepared, view, facts, &SceneChoice::default()).is_none());
    measured
}

#[test]
fn aspect_reserves_vertical_space_before_positioning_a_layer() {
    for inset in [0., 1.25] {
        for width in [48., 90., 128.] {
            for y in [0, 25, 50, 100] {
                let mut scene = project();
                let root = &mut scene.composition.as_mut().unwrap().root;
                root.find_mut("stage").unwrap().style.inset = Some(inset);
                root.find_mut("layer").unwrap().style.y_percent = Some(y);
                let measured = measure(&scene, width);
                let rect = |id| measured.iter().find(|(k, _)| k == id).unwrap().1;
                let stage = rect("stage");
                let layer = rect("layer");
                let spare = stage.height - 2. * inset - layer.height;
                let expected = stage.y + inset + spare * f32::from(y) / 100.;
                assert!(
                    (layer.y - expected).abs() < 0.001,
                    "width {width}, inset {inset}, {y}%: expected {expected}, got {}",
                    layer.y
                );
                assert_eq!(rect("title").y, stage.y + inset);
            }
        }
    }
}

/// Adding a Style field requires a non-default probe. Every probe changes
/// a single field via the editor and must affect a measured host result.
#[test]
fn every_style_field_changes_layout_and_restores_the_original() {
    // Content is measured separately. Changing a label must not move a target.
    let probes = Style {
        badge: None,
        hidden: Some(true),
        order: Some(-1),
        align: Some(Anchor::End),
        gap: Some(2.),
        inset: Some(1.),
        width_percent: Some(20),
        min_width: Some(30.),
        max_width: Some(12.),
        height: Some(12.),
        aspect: Some(3.),
        columns: Some(3),
        stack_below_rem: Some(100),
        x_percent: Some(75),
        y_percent: Some(75),
        pivot_x: Some(25),
        pivot_y: Some(25),
        offset_x: Some(0.5),
        offset_y: Some(0.5),
        shift_x: Some(10),
        shift_y: Some(10),
        span: Some(2),
        grid_row: Some(2),
        grid_column: Some(2),
        row_span: Some(2),
        cell_min: Some(55.),
        pin_banner: Some(true),
    };
    let fields = serde_json::to_value(probes).unwrap();
    for (field, value) in fields.as_object().unwrap() {
        let mut base = project();
        let root = &mut base.composition.as_mut().unwrap().root;
        if field.starts_with("pivot_") || field == "pin_banner" {
            let layer = root.find_mut("layer").unwrap();
            layer.style.x_percent = Some(50);
            layer.style.y_percent = Some(50);
        }
        if field == "pin_banner" {
            let mut art = root.find_mut("row").unwrap().children.pop().unwrap();
            art.style.width_percent = Some(60);
            root.find_mut("stage").unwrap().children.push(art);
        }
        let before = measure(&base, 80.);
        let target = match field.as_str() {
            "pivot_x" | "pivot_y" | "offset_x" | "offset_y" | "shift_x" | "shift_y"
            | "pin_banner" => "layer",
            "grid_row" | "grid_column" | "row_span" | "span" => "actions",
            "cell_min" => "grid",
            "hidden" | "order" => "media",
            "align" | "x_percent" | "y_percent" => "layer",
            "gap" | "inset" => "root",
            "width_percent" | "min_width" | "max_width" | "height" | "aspect" => "cover",
            "columns" => "grid",
            "stack_below_rem" => "row",
            other => panic!("missing layout probe for {other}"),
        };
        let original = base
            .composition
            .as_ref()
            .unwrap()
            .root
            .find(target)
            .unwrap()
            .style;
        let mut style = serde_json::to_value(original).unwrap();
        style[field] = value.clone();
        let change = |scene: &Scene, style| {
            scene
                .edited(
                    GAME,
                    target,
                    Edit::Appearance {
                        style,
                        portable: false,
                        shared: false,
                    },
                )
                .unwrap()
                .0
        };
        let edited = change(&base, serde_json::from_value(style).unwrap());
        let restored: Scene =
            serde_json::from_value(serde_json::to_value(&edited).unwrap()).unwrap();
        let after = measure(&restored, 80.);
        assert_ne!(
            before, after,
            "{GAME}/{target}: {field} had no visible effect"
        );
        let reset = change(&restored, original);
        assert_eq!(reset, base, "{GAME}/{target}: reset {field}");
        assert_eq!(measure(&reset, 80.), before);
    }
}

#[test]
fn a_single_child_wrapper_cannot_swallow_the_cover_side() {
    for kind in [Kind::Row, Kind::Grid] {
        let (mut scene, _) = Preset::Compact
            .scene(Template::Game)
            .edited(GAME, "cover", Edit::Wrap(kind))
            .unwrap();
        scene.options.cover_right = Some(false);
        let left = measure(&scene, 90.);
        scene.options.cover_right = Some(true);
        let right = measure(&scene, 90.);
        let x = |nodes: &[(String, Rect)], id: &str| {
            nodes.iter().find(|(key, _)| key == id).unwrap().1.x
        };
        assert!(x(&left, "cover") < x(&left, "title"));
        assert!(
            x(&right, "cover") > x(&right, "title"),
            "{kind:?} blocked the right-side override"
        );
        assert_eq!(x(&right, "cover"), x(&right, "actions"));
    }
}

#[test]
fn cover_side_needs_a_sibling_and_a_horizontal_container() {
    let blank = Preset::Blank.scene(Template::Game);
    let (mut flat, _) = blank
        .edited(GAME, "root", Edit::Insert(Kind::Cover))
        .unwrap();
    flat.options.cover_right = Some(true);
    for scene in [blank, flat] {
        let prepared = scene.prepare(GAME).unwrap();
        assert!(prepared.root.as_ref().unwrap().cover_branch().is_none());
        assert!(
            prepared
                .choices(&SceneChoice::default())
                .unwrap()
                .overrides
                .is_empty()
        );
    }
}

fn linked_cover() -> Scene {
    let link = Edit::Link {
        name: "Cover".into(),
        license: "CC0".into(),
        credits: "Studio".into(),
    };
    Preset::Compact
        .scene(Template::Game)
        .edited(GAME, "cover", link)
        .unwrap()
        .0
}

fn narrow_cover(scene: &Scene, style: Style, shared: bool) -> Scene {
    scene
        .edited(
            GAME,
            "cover",
            Edit::Appearance {
                style,
                portable: true,
                shared,
            },
        )
        .unwrap()
        .0
}

#[test]
fn a_local_portable_edit_keeps_the_rest_of_the_shared_variant_live() {
    let source = linked_cover();
    let width = |s: &Scene, w| {
        measure(s, w)
            .into_iter()
            .find(|(id, _)| id == "cover")
            .unwrap()
            .1
            .width
    };
    let local = Style {
        align: Some(Anchor::End),
        ..Default::default()
    };
    let edit = narrow_cover(&source, local, false);
    assert_eq!(width(&source, 60.), 7.);
    assert_eq!(
        width(&edit, 60.),
        7.,
        "local alignment erased the shared portable width"
    );
    assert_eq!(width(&edit, 90.), width(&source, 90.));
    let shared = Style {
        max_width: Some(6.),
        ..Default::default()
    };
    let changed = narrow_cover(&edit, shared, true);
    assert_eq!(width(&changed, 60.), 6.);
    let local_width = narrow_cover(
        &changed,
        Style {
            max_width: Some(5.),
            ..local
        },
        false,
    );
    assert_eq!(width(&local_width, 60.), 5.);
    assert_eq!(narrow_cover(&local_width, local, false), changed);
    assert_eq!(narrow_cover(&edit, Style::default(), false), source);
    let stored = changed
        .composition
        .as_ref()
        .unwrap()
        .root
        .find("cover")
        .unwrap();
    assert_eq!(stored.appearance(true), local);
    let unlinked = changed.edited(GAME, "cover", Edit::Unlink).unwrap().0;
    for w in [60., 90.] {
        assert_eq!(measure(&unlinked, w), measure(&changed, w));
    }
}

#[test]
fn linked_rules_reject_duplicate_names_and_keep_distinct_conditions() {
    let base = linked_cover();
    let same = base.composition.as_ref().unwrap().components["card"]
        .root
        .appearance(true);
    assert_eq!(
        narrow_cover(&base, same, true),
        base,
        "a reset without a change bumped the component version"
    );
    let mut edit = narrow_cover(
        &base,
        Style {
            align: Some(Anchor::End),
            ..Default::default()
        },
        false,
    );
    let id = "cover";
    let node = edit
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut(id)
        .unwrap();
    node.variants[0].when.below_rem = Some(50);
    let resolved = edit.prepare(GAME).unwrap().root.unwrap();
    let rule = &resolved.find(id).unwrap().variants[0];
    assert_eq!(rule.when.below_rem, Some(50));
    assert_eq!(rule.style.max_width, None);
    let node = edit
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut(id)
        .unwrap();
    node.variants.push(node.variants[0].clone());
    assert!(edit.prepare(GAME).is_err());
}

#[test]
fn a_legacy_instance_can_still_replace_an_incompatible_shared_size() {
    let base = linked_cover();
    let edit = narrow_cover(
        &base,
        Style {
            min_width: Some(8.),
            ..Default::default()
        },
        false,
    );
    let expanded = edit.prepare(GAME).unwrap().root.unwrap();
    let style = expanded.find("cover").unwrap().appearance(true);
    assert_eq!(style.min_width, Some(8.));
    assert_eq!(style.max_width, None);
}

#[test]
fn a_sparse_instance_edit_inherits_the_actual_component_breakpoint() {
    let mut scene = linked_cover();
    let def = scene
        .composition
        .as_mut()
        .unwrap()
        .components
        .get_mut("card")
        .unwrap();
    def.root.variants[0].when.below_rem = Some(56);
    def.root.variants[0].when.media = Some(true);
    let expected = def.root.variants[0].when;
    let local = narrow_cover(
        &scene,
        Style {
            align: Some(Anchor::End),
            ..Default::default()
        },
        false,
    );
    let prepared = local.prepare(GAME).unwrap();
    let cover = prepared.root.as_ref().unwrap().find("cover").unwrap();
    assert_eq!(cover.variants[0].when, expected);
    assert_eq!(cover.variants[0].style.max_width, Some(7.));
    assert_eq!(cover.variants[0].style.align, Some(Anchor::End));
}

#[test]
fn named_and_wide_edits_are_sparse_and_leave_other_rules_alone() {
    let mut scene = linked_cover();
    let def = scene
        .composition
        .as_mut()
        .unwrap()
        .components
        .get_mut("card")
        .unwrap();
    def.root.variants.push(Variant {
        name: "art".into(),
        when: Conditions {
            media: Some(true),
            ..Default::default()
        },
        style: Style {
            max_width: Some(11.),
            ..Default::default()
        },
    });
    let original = scene.clone();
    let edit = |s: &Scene, name: &str, style: Style, shared: bool| {
        s.edited(
            GAME,
            "cover",
            Edit::Variant {
                name: name.into(),
                style,
                shared,
            },
        )
        .map(|r| r.0)
    };
    let style = Style {
        align: Some(Anchor::End),
        ..Default::default()
    };
    let local = edit(&scene, "art", style, false).unwrap();
    let prepared = local.prepare(GAME).unwrap();
    let cover = prepared.root.as_ref().unwrap().find("cover").unwrap();
    assert_eq!(cover.variants[1].when.media, Some(true));
    assert_eq!(cover.variants[1].style.align, Some(Anchor::End));
    assert_eq!(cover.variants[1].style.max_width, Some(11.));
    assert_eq!(cover.variants[0].style.max_width, Some(7.));
    assert_eq!(
        edit(&local, "art", Style::default(), false).unwrap(),
        original
    );
    assert!(edit(&local, "missing", style, false).is_err());
    let wide = edit(&local, "wide", style, true).unwrap();
    let c = &wide.composition.as_ref().unwrap().components["card"];
    assert_eq!(c.version, 2);
    assert_eq!(c.root.variants.last().unwrap().when.from_rem, Some(75));
    assert_eq!(edit(&wide, "wide", style, true).unwrap(), wide);
}

#[test]
fn clearing_a_custom_variant_keeps_its_condition_for_reediting() {
    for name in ["portable", "wide", "portrait"] {
        let mut scene = linked_cover();
        let def = &mut scene
            .composition
            .as_mut()
            .unwrap()
            .components
            .get_mut("card")
            .unwrap()
            .root;
        let rule = &mut def.variants[0];
        rule.name = name.into();
        rule.when.below_rem = Some(53);
        rule.when.installed = Some(true);
        let expected = rule.clone();
        let change = |s: &Scene, style| {
            s.edited(
                GAME,
                "cover",
                Edit::Variant {
                    name: name.into(),
                    style,
                    shared: true,
                },
            )
            .unwrap()
            .0
        };
        let reset = change(&scene, Style::default());
        let root = &reset.composition.as_ref().unwrap().components["card"].root;
        assert_eq!(root.variants[0].when, expected.when);
        assert_eq!(root.variants[0].style, Style::default());
        let restored = change(&reset, expected.style);
        assert_eq!(
            restored.composition.as_ref().unwrap().components["card"]
                .root
                .variants[0],
            expected
        );
    }
}

#[test]
fn a_linked_badge_is_read_only_content_with_shared_defaults_and_local_overrides() {
    let base = project();
    let (linked, _) = base
        .edited(
            GAME,
            "layer",
            Edit::Link {
                name: "Progress".into(),
                license: "MIT".into(),
                credits: "Irori".into(),
            },
        )
        .unwrap();
    let (twice, second) = linked.edited(GAME, "layer", Edit::Duplicate).unwrap();
    let (three, third) = twice.edited(GAME, &second, Edit::Duplicate).unwrap();
    let change = |s: &Scene, id: &str, badge: Badge, shared: bool| {
        let tree = s.composition.as_ref().unwrap();
        let node = tree.root.find(id).unwrap();
        let style = if shared {
            tree.components[node.component.as_ref().unwrap()].root.style
        } else {
            node.style
        };
        s.edited(
            GAME,
            id,
            Edit::Appearance {
                portable: false,
                shared,
                style: Style {
                    badge: Some(badge),
                    ..style
                },
            },
        )
    };
    let (local, _) = change(&three, &second, Badge::Title, false).unwrap();
    let (all, _) = change(&local, "layer", Badge::Achievements, true).unwrap();
    let (detached, _) = all.edited(GAME, &third, Edit::Unlink).unwrap();
    let (last, _) = change(&detached, "layer", Badge::Installation, true).unwrap();
    let data = serde_json::to_vec(&last).unwrap();
    let saved: Scene = serde_json::from_slice(&data).unwrap();
    let prepared = saved.prepare(GAME).unwrap();
    let role = |key: &str| {
        prepared
            .root
            .as_ref()
            .unwrap()
            .find(key)
            .unwrap()
            .style
            .badge
    };
    assert_eq!(role("layer"), Some(Badge::Installation));
    assert_eq!(role(&second), Some(Badge::Title));
    assert_eq!(role(&third), Some(Badge::Achievements));
    assert!(change(&base, "actions", Badge::Star, false).is_err());
    for width in [60., 80., 160.] {
        assert_eq!(measure(&three, width), measure(&saved, width));
    }
    let mut bad = serde_json::to_value(&saved).unwrap();
    bad["composition"]["root"]["style"]["badge"] = serde_json::json!("user_account");
    assert!(serde_json::from_value::<Scene>(bad).is_err());
}

#[test]
fn pilot_projects_keep_native_actions_with_or_without_art() {
    for raw in [
        include_str!("../../../examples/scene_projects/layout/galeria.json"),
        include_str!("../../../examples/scene_projects/layout/orbita.json"),
        include_str!("../../../examples/scene_projects/layout/bolso.json"),
    ] {
        let doc: Scene = serde_json::from_str(raw).unwrap();
        let prepared = doc.prepare(GAME).unwrap();
        let choice = SceneChoice {
            layout: true,
            motion: true,
            ..Default::default()
        };
        for with_media in [false, true] {
            let facts = Facts {
                media: with_media,
                ..Default::default()
            };
            for width in [960., 1280., 1920., 2520., 2560.] {
                for rem in [16., 24., 32.] {
                    let view = Viewport::content(width, rem);
                    let flow = GameFlow::resolve(&prepared, view, facts, &choice).unwrap();
                    let plan = &flow.plan;
                    let action = plan.get("actions").unwrap();
                    assert!(plan.focus_order().any(|id| id == "actions"));
                    assert!(action.rect.width > 2.);
                    for node in &plan.nodes {
                        let r = node.rect;
                        assert!(
                            r.x >= -0.001 && r.x + r.width <= view.usable_rem() + 0.001,
                            "{} at {width}/{rem}",
                            node.id
                        );
                        assert!(r.y >= -0.001 && r.y + r.height <= plan.height + 0.001);
                    }
                }
            }
        }
    }
}

#[test]
fn reject_tracks_on_controls_and_over_budget_documents() {
    let mut doc: Scene = serde_json::from_str(include_str!(
        "../../../examples/scene_projects/layout/galeria.json"
    ))
    .unwrap();
    doc.motion.as_mut().unwrap().rules[0].target = "actions".into();
    assert!(doc.prepare(GAME).is_err());
    let mut rule = Rule::preset(Event::Page, "cover", true);
    rule.channels = Property::ALL.into_iter().map(Channel::new).collect();
    let mut motion = Motion {
        version: 1,
        rules: vec![],
    };
    for i in 0..5 {
        rule.target = format!("piece{i}");
        motion.rules.push(rule.clone());
    }
    let ids = motion.rules.iter().map(|r| r.target.clone()).collect();
    assert!(motion.check(Template::Game, &ids).is_err());
    motion.rules.last_mut().unwrap().channels.pop();
    motion.check(Template::Game, &ids).unwrap();
    for r in &mut motion.rules {
        r.channels.clear();
    }
    while motion.rules.len() < 64 {
        let mut next = Rule::preset(Event::Page, format!("leaf{}", motion.rules.len()), true);
        next.keyframes = (1..=6)
            .map(|at| Keyframe {
                ease: None,
                at,
                value: at,
            })
            .collect();
        motion.rules.push(next);
    }
    for r in &mut motion.rules {
        r.keyframes = (1..=6)
            .map(|at| Keyframe {
                ease: None,
                at,
                value: at,
            })
            .collect();
    }
    let ids = motion.rules.iter().map(|r| r.target.clone()).collect();
    motion.check(Template::Game, &ids).unwrap();
    let mut lane = Channel::new(Property::X);
    lane.keys.push(Keyframe {
        ease: None,
        at: 50,
        value: 25,
    });
    motion.rules[0].channels.push(lane);
    assert!(motion.check(Template::Game, &ids).is_err());
}

#[test]
fn named_cells_collapse_without_covering_controls_and_survive_wrapping() {
    let mut doc = project();
    let grid = doc
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("grid")
        .unwrap();
    grid.style.columns = Some(3);
    grid.style.cell_min = Some(18.);
    for id in ["actions", "media"] {
        let s = &mut grid.find_mut(id).unwrap().style;
        s.grid_column = Some(2);
        s.grid_row = Some(1);
        s.span = Some(2);
        s.row_span = Some(2);
    }
    let prepared = doc.prepare(GAME).unwrap();
    for width in [24., 40., 60., 100.] {
        measure(&doc, width);
        let plan = prepared
            .layout(
                &SceneChoice {
                    layout: true,
                    ..Default::default()
                },
                Facts {
                    usable_rem: width,
                    media: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let a = plan.get("actions").unwrap();
        let b = plan.get("media").unwrap();
        let cell = a.cell.unwrap();
        assert_eq!(cell.rows, 2);
        assert_eq!(cell.column, if width >= 60. { 2 } else { 1 });
        assert!(b.cell.unwrap().row >= cell.row + cell.rows);
        assert!(b.rect.y >= a.rect.y + a.rect.height);
        assert!(a.rect.x + a.rect.width <= width + 0.001);
    }
    let (wrapped, id) = doc
        .edited(GAME, "actions", Edit::Wrap(Kind::Stack))
        .unwrap();
    let root = wrapped.prepare(GAME).unwrap().root.unwrap();
    assert_eq!(root.find(&id).unwrap().style.grid_row, Some(1));
    assert!(!root.find("actions").unwrap().style.has_cell());
}

#[test]
fn positioning_a_foreground_moves_its_whole_hit_area_in_bounds() {
    let mut doc = project();
    let stage = doc
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("stage")
        .unwrap();
    let title = stage.children.pop().unwrap();
    let mut group = Node::group("front", Kind::Column, vec![title]);
    group.style.width_percent = Some(40);
    group.style.x_percent = Some(90);
    group.style.y_percent = Some(100);
    group.style.offset_x = Some(4.);
    stage.children.push(group);
    for width in [45., 70., 140.] {
        let result = measure(&doc, width);
        let rect = |id| result.iter().find(|(k, _)| k == id).unwrap().1;
        let (area, group, leaf) = (rect("stage"), rect("front"), rect("title"));
        assert!(group.x > area.x && group.y > area.y);
        assert!((group.y + group.height - area.y - area.height).abs() < 0.001);
        assert!(group.x + group.width <= area.x + area.width + 0.001);
        assert_eq!(leaf.x, group.x);
        assert_eq!(leaf.y, group.y);
    }
}

#[test]
fn reusing_a_slot_keeps_its_own_role_and_rejects_cross_screen_or_duplicate_content() {
    let (doc, _) = project()
        .edited(
            GAME,
            "title",
            Edit::Link {
                name: "Native".into(),
                license: "Local".into(),
                credits: "Author".into(),
            },
        )
        .unwrap();
    let key = doc
        .composition
        .as_ref()
        .unwrap()
        .root
        .find("title")
        .unwrap()
        .component
        .clone()
        .unwrap();
    let (reused, _) = doc.edited(GAME, "information", Edit::Reuse(key)).unwrap();
    let restored: Scene = serde_json::from_slice(&serde_json::to_vec(&reused).unwrap()).unwrap();
    let root = restored.prepare(GAME).unwrap().root.unwrap();
    assert_eq!(root.find("information").unwrap().kind, Kind::Information);
    assert_eq!(root.find("title").unwrap().kind, Kind::Title);
    for (slot, role) in [
        ("missing", Kind::Media),
        ("title", Kind::Title),
        ("title", Kind::Hero),
        ("title", Kind::Column),
    ] {
        assert!(
            restored
                .edited(
                    GAME,
                    "information",
                    Edit::Fill {
                        slot: slot.into(),
                        role: Some(role)
                    }
                )
                .is_err()
        );
    }
    let (split, _) = restored.edited(GAME, "information", Edit::Unlink).unwrap();
    assert_eq!(measure(&restored, 80.), measure(&split, 80.));
}

use super::*;
use crate::host::settings::SceneChoice;
use irori_packs::surfaces::{EDITABLE, Policy, Template};

#[test]
fn advanced_rails_offer_only_host_owned_dimensions() {
    for &(id, template) in EDITABLE {
        let Some(rail) = template.rail() else {
            continue;
        };
        let scene = Preset::Compact.scene(template);
        let root = &scene.composition.as_ref().unwrap().root;
        for node in std::iter::once(root).chain(&root.children) {
            let i = Inspector {
                scene: &scene,
                surface: Surface {
                    id,
                    policy: Policy::Editable(template),
                },
                node,
                root,
                resolved: root,
                shared: false,
                variant: None,
                style: node.style,
                displayed: node.style,
            };
            let mut rows = vec![];
            i.properties(
                &Default::default(),
                &mut rows,
                true,
                Facts {
                    usable_rem: 80.,
                    ..Default::default()
                },
            );
            let mut has_inset = false;
            for b in rows.iter().flatten() {
                if let Action::Change(Edit::Appearance { style, .. }) = &b.action {
                    assert!(style.height.is_none() && style.aspect.is_none(), "{id}");
                    assert!(style.align.is_none() || node.kind == Kind::Groups);
                    has_inset |= style.inset.is_some();
                }
            }
            assert_eq!(has_inset, node.kind == rail.block, "{id} {}", node.id);
        }
    }
}

#[test]
fn rail_buttons_change_the_native_measurement_and_restore_the_exact_document() {
    for &(id, template) in EDITABLE {
        let Some(rail) = template.rail() else {
            continue;
        };
        let surface = Surface {
            id,
            policy: Policy::Editable(template),
        };
        let original = Preset::Compact.scene(template);
        let key = rail.block.id();
        let apply = |scene: &Scene, expected: Option<f32>| {
            let root = &scene.composition.as_ref().unwrap().root;
            let node = root.find(key).unwrap();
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
            i.properties(
                &Default::default(),
                &mut rows,
                false,
                Facts {
                    usable_rem: 80.,
                    ..Default::default()
                },
            );
            let width = rows
                .iter()
                .find(|r| {
                    r.iter()
                        .any(|b| b.origin.is_some() && b.label.contains(" rem"))
                })
                .unwrap_or_else(|| panic!("{id}: no width control"));
            let command = width
                .iter()
                .find(|b| {
                    matches!(
                        &b.action,
                        Action::Change(Edit::Appearance { style, .. })
                            if style.max_width == expected && b.error.is_none()
                    )
                })
                .unwrap_or_else(|| panic!("{id}: missing adjustment or reset"));
            let Action::Change(edit) = command.action.clone() else {
                panic!()
            };
            scene.edited(id, key, edit).unwrap().0
        };
        let profile = SceneChoice {
            layout: true,
            ..Default::default()
        };
        let facts = Facts {
            usable_rem: 80.,
            ..Default::default()
        };
        for delta in [-0.5, 0.5] {
            let next = rail.default + delta;
            let changed = apply(&original, Some(next));
            let prepared = changed.prepare(id).unwrap();
            let host = prepared.native_style(&profile, rail.block, facts).unwrap();
            assert_eq!(
                rail.width(host, facts.usable_rem),
                next,
                "{id}: inert width control"
            );
            let plan = prepared.layout(&profile, facts).unwrap();
            assert_eq!(
                plan.get(key).unwrap().rect.width,
                next,
                "{id}: stale preview"
            );
            assert_eq!(apply(&changed, None), original, "{id}: non-reversible edit");
        }
    }
}

fn game_controls(scene: &Scene, id: &str, advanced: bool, shared: bool) -> Vec<Edit> {
    let surface = Surface {
        id: "desktop.game",
        policy: Policy::Editable(Template::Game),
    };
    let root = &scene.composition.as_ref().unwrap().root;
    let node = root.find(id).unwrap();
    let doc = scene.prepare(surface.id).unwrap();
    let resolved = doc.root.as_ref().unwrap();
    let displayed = resolved.find(id).unwrap().style;
    let i = Inspector {
        scene,
        surface,
        node,
        root,
        resolved,
        shared,
        variant: None,
        style: if shared { displayed } else { node.style },
        displayed,
    };
    let mut rows = vec![];
    i.properties(
        &Default::default(),
        &mut rows,
        advanced,
        Facts {
            usable_rem: 90.,
            ..Default::default()
        },
    );
    i.exposed(&mut rows, advanced);
    rows.into_iter()
        .flatten()
        .filter_map(|button| match button.action {
            Action::Change(edit) => Some(edit),
            _ => None,
        })
        .collect()
}

#[test]
fn inspect_the_expanded_block_without_losing_the_instance_target() {
    let scene = Preset::Showcase.scene(Template::Game);
    let link = Edit::Link {
        name: "Gallery".into(),
        license: "CC0".into(),
        credits: "Irori".into(),
    };
    let (linked, _) = scene.edited("desktop.game", "spotlight", link).unwrap();
    for (project, shared) in [(&scene, false), (&linked, false), (&linked, true)] {
        let commands = game_controls(project, "spotlight", true, shared);
        assert!(!commands.iter().any(|e|matches!(e,Edit::Appearance{style,..} if style.x_percent.is_some() || style.y_percent.is_some())));
        let columns = commands.iter().find(|e|matches!(e,Edit::Appearance{style,shared:target,..} if *target == shared && style.columns==Some(3))).expect("grid controls");
        let (edited, _) = project
            .edited("desktop.game", "spotlight", columns.clone())
            .unwrap();
        let prepared = edited.prepare("desktop.game").unwrap();
        assert_eq!(
            prepared
                .root
                .unwrap()
                .find("spotlight")
                .unwrap()
                .style
                .columns,
            Some(3)
        );
    }
}

#[test]
fn stack_spacing_and_unavailable_offsets_are_not_offered() {
    let scene = Preset::Cinema.scene(Template::Game);
    let stack = game_controls(&scene, "stage", true, false);
    assert!(
        !stack
            .iter()
            .any(|e| matches!(e, Edit::Appearance{style,..} if style.gap.is_some()))
    );
    let banner = game_controls(&scene, "banner", true, false);
    // A one-axis step starts at 5%. The top row of the anchor grid
    // legitimately selects Y=0 and an explicit X in the same edit.
    let positions = position_edits(&banner);
    assert_eq!(
        positions
            .iter()
            .filter_map(|&(x, y)| if x.is_none() { y } else { None })
            .collect::<Vec<_>>(),
        [5]
    );
    assert_eq!(
        positions
            .iter()
            .filter_map(|&(x, y)| if y == Some(0) { x } else { None })
            .collect::<Vec<_>>(),
        [0, 50, 100]
    );
    let (flat, id) = Preset::Blank
        .scene(Template::Game)
        .edited("desktop.game", "root", Edit::Insert(Kind::Banner))
        .unwrap();
    let flat_banner = game_controls(&flat, &id, true, false);
    assert!(!flat_banner.iter().any(|e|matches!(e,Edit::Appearance{style,..} if style.y_percent.is_some() || style.x_percent.is_some())));
}

#[test]
fn cover_side_is_only_advertised_on_a_horizontal_split() {
    let (mut flat, id) = Preset::Blank
        .scene(Template::Game)
        .edited("desktop.game", "root", Edit::Insert(Kind::Cover))
        .unwrap();
    let sides = |s: &Scene, id: &str| {
        game_controls(s, id, false, false)
            .iter()
            .filter_map(|e| match e {
                Edit::Options(o) => o.cover_right,
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(sides(&flat, &id).is_empty());
    flat.options.cover_right = Some(false);
    let commands = game_controls(&flat, &id, false, false);
    assert!(
        commands
            .iter()
            .any(|e| matches!(e,Edit::Options(o) if o.cover_right.is_none()))
    );
    assert!(
        !commands
            .iter()
            .any(|e| matches!(e,Edit::Options(o) if o.cover_right==Some(true)))
    );
    let compact = Preset::Compact.scene(Template::Game);
    assert!(sides(&compact, "cover").contains(&true));
}

#[test]
fn local_visibility_reset_keeps_sizes_and_density_masks_only_the_root_gap() {
    let mut scene = Preset::Compact.scene(Template::Game);
    let root = &mut scene.composition.as_mut().unwrap().root;
    let cover = root.find_mut("cover").unwrap();
    cover.style.hidden = Some(true);
    let keep = Style {
        hidden: None,
        ..cover.style
    };
    let commands = game_controls(&scene, "cover", false, false);
    let restore = commands
        .into_iter()
        .find(|e| matches!(e, Edit::Appearance{style,..} if *style == keep))
        .expect("visibility-only reset");
    let (reverted, _) = scene.edited("desktop.game", "cover", restore).unwrap();
    assert_eq!(reverted, Preset::Compact.scene(Template::Game));
    let can_adjust = |s: &Scene, id| {
        game_controls(s,id,false,false).iter().any(|e| matches!(e,Edit::Appearance{style,..} if style.gap == Some(0.25) || style.gap==Some(1.)))
    };
    assert!(can_adjust(&scene, "root"));
    scene.options.density = Some(crate::host::settings::Density::Spacious);
    assert!(!can_adjust(&scene, "root"));
    assert!(can_adjust(&scene, "rail"));
}

fn position_edits(edits: &[Edit]) -> Vec<(Option<u8>, Option<u8>)> {
    edits
        .iter()
        .filter_map(|edit| match edit {
            Edit::Appearance { style, .. }
                if style.x_percent.is_some() || style.y_percent.is_some() =>
            {
                Some((style.x_percent, style.y_percent))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn decoration_steps_start_at_the_effective_alignment_on_each_axis() {
    use scenes::Anchor;
    let mut scene = Preset::Cinema.scene(Template::Game);
    for (anchor, expected) in [(Anchor::Center, vec![45, 55]), (Anchor::End, vec![95])] {
        let root = &mut scene.composition.as_mut().unwrap().root;
        let banner = root.find_mut("banner").unwrap();
        banner.style.align = Some(anchor);
        banner.style.x_percent = None;
        banner.style.y_percent = None;
        let edits = game_controls(&scene, "banner", true, false);
        let positions = position_edits(&edits);
        // Check every combined move separately from the +/- steppers.
        let grid = positions
            .iter()
            .filter_map(|&(x, y)| x.zip(y))
            .collect::<Vec<_>>();
        let targets = [0, 50, 100]
            .into_iter()
            .flat_map(|y| [0, 50, 100].map(|x| (x, y)))
            .collect::<Vec<_>>();
        assert_eq!(grid, targets);
        for vertical in [false, true] {
            let values: Vec<_> = positions
                .iter()
                .filter_map(|&(x, y)| match (vertical, x, y) {
                    (true, None, y) => y,
                    (false, x, None) => x,
                    _ => None,
                })
                .collect();
            assert_eq!(values, expected);
        }
    }
}

#[test]
fn rail_spacing_respects_native_limits_even_for_legacy_requests() {
    for &(id, template) in EDITABLE {
        let Some(rail) = template.fixed_spacing() else {
            continue;
        };
        let (gap_limit, inset_min, inset_limit) = match id {
            "desktop.navigation" => (0.65, 0., 0.65),
            "desktop.settings" => (0.75, 0., 0.75),
            "overlay.menu" => (1., 0.5, 1.5),
            "drawer.root" => (0.9, 0., 0.9),
            "window.achievement" => (1.5, 0.5, 1.5),
            _ => continue,
        };
        for owner in [false, true] {
            let max = if owner { inset_limit } else { gap_limit };
            let min = if owner {
                inset_min
            } else if template == Template::Achievement {
                0.25
            } else {
                0.
            };
            for request in [max, 4., min, 0.] {
                let mut scene = Preset::Compact.scene(template);
                scene.options.density = None;
                let root = &mut scene.composition.as_mut().unwrap().root;
                root.style.gap = (!owner).then_some(request);
                let key = rail.block.id();
                root.find_mut(key).unwrap().style.inset = owner.then_some(request);
                let root = &scene.composition.as_ref().unwrap().root;
                let node = if owner { root.find(key).unwrap() } else { root };
                let i = Inspector {
                    scene: &scene,
                    surface: Surface {
                        id,
                        policy: Policy::Editable(template),
                    },
                    node,
                    root,
                    resolved: root,
                    shared: false,
                    variant: None,
                    style: node.style,
                    displayed: node.style,
                };
                let mut rows = vec![];
                i.properties(
                    &Default::default(),
                    &mut rows,
                    true,
                    Facts {
                        usable_rem: 80.,
                        ..Default::default()
                    },
                );
                assert!(
                    !rows.iter().flatten().any(|b| matches!(
                        b.action,
                        Action::Change(Edit::Before(_) | Edit::After(_))
                    ))
                );
                let value = |b: &OptionButton| match &b.action {
                    Action::Change(Edit::Appearance { style, .. }) if b.error.is_none() => {
                        if owner { style.inset } else { style.gap }
                    }
                    _ => None,
                };
                let row = rows
                    .iter()
                    .find(|r| {
                        r.len() == 3
                            && [0, 2]
                                .iter()
                                .any(|&j| value(&r[j]).is_some_and(|v| v != request))
                    })
                    .unwrap();
                let current = request.clamp(min, max);
                assert_eq!(
                    value(&row[2]).is_some(),
                    current < max,
                    "{id} owner={owner} request={request} plus"
                );
                assert_eq!(
                    value(&row[0]).is_some(),
                    current > min,
                    "{id} owner={owner} request={request} minus"
                );
                if let Some(n) = value(&row[0]) {
                    assert!(n >= min && n < current, "{id} {n}");
                }
                if let Some(n) = value(&row[2]) {
                    assert!(n <= max && n > current, "{id} {n}");
                }
                assert!(matches!(row[1].action, Action::Change(_)));
                assert!(value(&row[1]).is_none());
            }
        }
    }
}

#[test]
fn rail_spacing_uses_the_winning_layer_and_restores_only_its_own_field() {
    for &(id, template) in EDITABLE {
        let Some(rail) = template.rail() else {
            continue;
        };
        let mut scene = Preset::Compact.scene(template);
        let root = &mut scene.composition.as_mut().unwrap().root;
        root.style.gap = Some(0.5);
        let kind = rail.block.id();
        let block = root.find_mut(kind).unwrap();
        block.style.max_width = Some(rail.max);
        block.narrow(Style {
            inset: Some(4.),
            ..Default::default()
        });
        let root = &scene.composition.as_ref().unwrap().root;
        let controls = |owner, variant, usable_rem| {
            let node = if owner {
                root.find(kind).unwrap()
            } else {
                root
            };
            let style = node.variant_style(variant);
            let i = Inspector {
                scene: &scene,
                surface: Surface {
                    id,
                    policy: Policy::Editable(template),
                },
                node,
                root,
                resolved: root,
                shared: false,
                variant,
                style,
                displayed: node.style.overlay(style),
            };
            i.fixed_spacing(
                rail.into(),
                Facts {
                    usable_rem,
                    ..Default::default()
                },
                owner,
            )
        };
        let masked = controls(false, None, 60.);
        assert_eq!(masked[0].read_only(), rail.padding.is_none(), "{id}");
        assert_eq!(masked[2].read_only(), rail.padding.is_none(), "{id}");
        if rail.padding.is_none() {
            assert_eq!(masked[1].origin, Some(t("addons.scene.inset")));
            assert!(masked[1].label.contains(&format!("{} rem", rail.gap.max)));
        }
        let wide = controls(false, None, 90.);
        assert!(!wide[0].read_only() && !wide[2].read_only());
        let inherited = controls(true, None, 90.);
        let mut next = rail.padding.map_or(0.5, |v| v.default);
        assert!(inherited[1].label.contains(&format!("{next} rem")));
        assert!(inherited[1].read_only());
        next += rail.padding.unwrap_or(rail.gap).step;
        let Action::Change(Edit::Appearance { style, .. }) = &inherited[2].action else {
            panic!()
        };
        assert_eq!(style.inset, Some(next));
        assert_eq!(style.max_width, Some(rail.max));
        let automatic = controls(true, None, 60.);
        assert!(automatic[0].read_only() && automatic[2].read_only());
        assert_eq!(automatic[1].origin, Some(variants::label("portable")));
        let portable = controls(true, Some("portable"), 60.);
        assert!(!portable[0].read_only() && portable[2].read_only());
        assert!(portable[1].hint().contains("4 →"));
        let Action::Change(edit) = portable[1].action.clone() else {
            panic!()
        };
        let (reset, _) = scene.edited(id, kind, edit).unwrap();
        let after = reset.composition.as_ref().unwrap().root.find(kind).unwrap();
        assert_eq!(after.style, root.find(kind).unwrap().style);
        assert_eq!(after.variant_style(Some("portable")).inset, None);
        assert_eq!(
            root.find(kind)
                .unwrap()
                .variant_style(Some("portable"))
                .inset,
            Some(4.)
        );
    }
}

#[test]
fn motion_picker_tracks_native_recipients_and_keeps_legacy_rules() {
    use Event::*;
    use Kind::*;
    for &(id, template) in EDITABLE {
        let scene = Preset::Showcase.scene(template);
        let root = &scene.composition.as_ref().unwrap().root;
        let mut exercised = vec![];
        root.visit(&mut |node, _| {
            if node.kind.container() {
                return;
            }
            let events: &[Event] = match (template, node.kind) {
                (Template::Game, Cover) => &[Page, Move, Select],
                (Template::Game, Banner) => &[Page, Move, Switch],
                (Template::Game, _) => &[Page, Move],
                (Template::Home, Hero) => &[Page, Switch],
                (Template::Home, _) if node.kind != Layer => &[Move, Select],
                (Template::Library, Cards) => &[Page, Move, Select, Switch],
                (Template::Navigation, Links) | (Template::Settings, Groups) => {
                    &[Page, Move, Select]
                }
                (Template::Menu, Links | Shortcuts) => &[Menu, Select],
                (Template::QuickAccess, Rows) => &[QuickAccess],
                (Template::Achievement, Notice | Artwork) => &[Achievement],
                (Template::Launch, Title | Artwork) => &[Launch],
                (Template::Dashboard, Information | Rows) => &[Page],
                _ => &[],
            };
            exercised.extend_from_slice(events);
            let mut draft = scene.clone();
            // The reader still accepts older event assignments.
            let saved = template
                .events()
                .iter()
                .copied()
                .find(|e| !events.contains(e));
            if let Some(old) = saved {
                draft = draft
                    .edited(
                        id,
                        &node.id,
                        Edit::Transition(Rule::preset(old, &node.id, false)),
                    )
                    .unwrap()
                    .0;
                draft.prepare(id).unwrap();
            }
            let before = draft.clone();
            let i = Inspector {
                scene: &draft,
                surface: Surface {
                    id,
                    policy: Policy::Editable(template),
                },
                node,
                root,
                resolved: root,
                shared: false,
                variant: None,
                style: node.style,
                displayed: node.style,
            };
            for advanced in [false, true] {
                let mut rows = vec![];
                let selected = i.motion(&mut rows, advanced, saved, MotionTool::Style);
                let offered = rows
                    .iter()
                    .flatten()
                    .filter_map(|b| match b.action {
                        Action::Event(e) => Some(e),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                assert_eq!(offered, events, "{id}.{}", node.id);
                if events.is_empty() {
                    assert!(selected.is_none());
                    assert!(
                        rows.iter()
                            .flatten()
                            .any(|b| matches!(b.action, Action::Pick(_)))
                    );
                } else {
                    assert!(events.contains(&selected.unwrap()));
                }
            }
            assert_eq!(before, draft);
        });
        assert!(!exercised.is_empty(), "{id}");
    }
}

mod matrix;

#[test]
fn cover_placement_blocks_conflicting_reorders_until_reset() {
    let mut scene = Preset::Compact.scene(Template::Game);
    let moves = |s: &Scene, key: &str| {
        game_controls(s, key, true, false)
            .into_iter()
            .any(|e| matches!(e, Edit::Before(_) | Edit::After(_)))
    };
    for key in ["rail", "details"] {
        assert!(moves(&scene, key));
    }
    for right in [true, false] {
        scene.options.cover_right = Some(right);
        assert!(!moves(&scene, "rail"));
        assert!(!moves(&scene, "details"));
        assert!(moves(&scene, "actions"));
        assert!(
            scene
                .preview_edit("desktop.game", "rail", Edit::After("details".into()))
                .is_err()
        );
        assert!(
            scene
                .preview_edit("desktop.game", "details", Edit::Before("rail".into()))
                .is_err()
        );
    }
    scene.options.cover_right = None;
    assert!(moves(&scene, "rail"));
}

#[test]
fn labels_offer_native_badges_in_both_modes_without_editing_actions() {
    use scenes::Badge::*;
    let mut game = Preset::Blank.scene(Template::Game);
    let (wrapped, stack) = game
        .edited("desktop.game", "title", Edit::Wrap(Kind::Stack))
        .unwrap();
    let (new, layer) = wrapped
        .edited("desktop.game", &stack, Edit::Insert(Kind::Layer))
        .unwrap();
    game = new;
    for advanced in [false, true] {
        let badges = |id: &str| {
            game_controls(&game, id, advanced, false)
                .into_iter()
                .filter_map(|edit| match edit {
                    Edit::Appearance { style, .. } => style.badge,
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            badges(&layer),
            vec![Caption, Star, Title, Installation, Achievements]
        );
        assert!(badges("actions").is_empty());
    }
}

#[test]
fn launch_can_host_a_caption_without_moving_the_status() {
    let surface = Surface {
        id: "screen.launch",
        policy: Policy::Editable(Template::Launch),
    };
    let mut scene = Preset::Cinema.scene(Template::Launch);
    for edit in [Edit::Wrap(Kind::Stack), Edit::Insert(Kind::Layer)] {
        let root = &scene.composition.as_ref().unwrap().root;
        if root.kind == Kind::Stack && matches!(edit, Edit::Wrap(_)) {
            continue;
        }
        let i = Inspector {
            scene: &scene,
            surface,
            node: root,
            root,
            resolved: root,
            shared: false,
            variant: None,
            style: root.style,
            displayed: root.style,
        };
        let mut rows = vec![];
        i.structure(&mut rows);
        assert!(
            rows.iter().flatten().any(|button| {
                button.error.is_none()
                    && matches!(
                        (&button.action, &edit),
                        (Action::Change(Edit::Wrap(Kind::Stack)), Edit::Wrap(_))
                            | (Action::Change(Edit::Insert(Kind::Layer)), Edit::Insert(_))
                    )
            }),
            "{edit:?}"
        );
        scene = scene.edited(surface.id, &root.id, edit).unwrap().0;
    }
    let doc = scene.prepare(surface.id).unwrap();
    let root = doc.root.unwrap();
    assert!(root.children.iter().any(|n| n.kind == Kind::Layer));
    assert!(root.find("title").is_some());
}

#[test]
fn cover_rows_expose_home_depth_without_selecting_the_root() {
    let scene = Preset::Showcase.scene(Template::Home);
    let root = &scene.composition.as_ref().unwrap().root;
    let node = root.find("installed").unwrap();
    let inspector = Inspector {
        scene: &scene,
        surface: Surface {
            id: "screen.home",
            policy: Policy::Editable(Template::Home),
        },
        node,
        root,
        resolved: root,
        shared: false,
        variant: None,
        style: node.style,
        displayed: node.style,
    };
    for advanced in [false, true] {
        let mut rows = vec![];
        inspector.exposed(&mut rows, advanced);
        let depths: Vec<u8> = rows
            .iter()
            .flatten()
            .filter_map(|b| match &b.action {
                Action::Change(Edit::Options(o)) => o.carousel_depth,
                _ => None,
            })
            .collect();
        assert_eq!(depths, vec![0, 35, 65, 100]);
    }
}

mod components;

use super::*;
use crate::{
    scenes::{Edit, Facts, Preset},
    surfaces::EDITABLE,
};
use irori_settings_schema::settings::SceneChoice;

#[test]
fn game_root_width_and_alignment_are_applied_to_the_whole_tree() {
    let mut scene = Preset::Compact.scene(Template::Game);
    let root = &mut scene.composition.as_mut().unwrap().root;
    root.style.width_percent = Some(75);
    root.style.align = Some(crate::scenes::Anchor::Center);
    let doc = scene.prepare("desktop.game").unwrap();
    let profile = SceneChoice {
        layout: true,
        ..Default::default()
    };
    let plan = doc
        .layout(
            &profile,
            Facts {
                usable_rem: 80.,
                ..Default::default()
            },
        )
        .unwrap();
    let rect = plan.nodes[0].rect;
    assert_eq!((rect.x, rect.width), (10., 60.));
    assert!(
        plan.nodes
            .iter()
            .all(|p| p.rect.x >= 10. && p.rect.x + p.rect.width <= 70.01)
    );
}

#[test]
fn changing_rail_width_moves_both_the_sample_and_the_host_and_reset_restores_them() {
    let profile = SceneChoice {
        layout: true,
        ..Default::default()
    };
    for &(id, template) in EDITABLE {
        let Some(rail) = template.rail() else {
            continue;
        };
        let key = rail.block.id();
        let mut scene = Preset::Compact.scene(template);
        let mut previous = None;
        for value in [None, Some(rail.min), Some(rail.max), None] {
            let old = scene
                .composition
                .as_ref()
                .unwrap()
                .root
                .find(key)
                .unwrap()
                .style;
            scene = scene
                .edited(
                    id,
                    key,
                    Edit::Appearance {
                        style: rail.edit(old, value),
                        portable: false,
                        shared: false,
                    },
                )
                .unwrap()
                .0;
            let doc = scene.prepare(id).unwrap();
            let facts = Facts {
                usable_rem: 80.,
                ..Default::default()
            };
            let native = doc.native_style(&profile, rail.block, facts).unwrap();
            let width = rail.width(native, facts.usable_rem);
            let plan = doc.layout(&profile, facts).unwrap();
            assert_eq!(
                plan.get(key).unwrap().rect.width,
                width,
                "{id} preview and host disagree"
            );
            assert_eq!(
                width,
                value.unwrap_or(rail.default),
                "{id} failed to apply width"
            );
            if rail.block == Kind::Links {
                assert_eq!(plan.get("shortcuts").unwrap().rect.width, width, "{id}");
            }
            assert_ne!(previous, Some(width), "{id} inert width control");
            previous = Some(width);
        }
        for (pct, limit) in [(5, rail.min), (100, rail.max)] {
            let style = Style {
                width_percent: Some(pct),
                ..Default::default()
            };
            assert_eq!(rail.width(style, 80.), limit);
            assert_eq!(
                rail.width(rail.edit(style, Some(rail.default)), 80.),
                rail.default
            );
        }
    }
    assert_eq!(Rail::MENU.width(Style::default(), 18.), 16.);
}

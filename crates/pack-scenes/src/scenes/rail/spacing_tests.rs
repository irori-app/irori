use super::*;
use crate::scenes::{Facts, Preset};
use irori_settings_schema::settings::{Density, SceneChoice};

#[test]
fn rail_spacing_steps_are_reversible_including_the_last_partial_step() {
    for range in [
        Rail::NAVIGATION.gap,
        Rail::SETTINGS.gap,
        Rail::MENU.gap,
        Rail::MENU.padding.unwrap(),
    ] {
        let mut value = range.min;
        for _ in 0..32 {
            let next = range.adjust(value, true);
            assert_eq!(range.adjust(next, false), value);
            assert!(next > value && next <= range.max);
            value = next;
            if value == range.max {
                break;
            }
        }
        assert_eq!(value, range.max);
        assert_eq!(range.adjust(4., true), value);
        assert_eq!(range.resolve(Some(f32::NAN)), range.default);
        assert_eq!(range.adjust(range.min, false), range.min);
    }
}

#[test]
fn rail_spacing_projects_defaults_and_legacy_insets_without_rewriting_assets() {
    for (id, template, default, upper) in [
        ("desktop.navigation", Template::Navigation, 0.25, 0.65),
        ("desktop.settings", Template::Settings, 0.125, 0.75),
        ("overlay.menu", Template::Menu, 0.375, 1.),
    ] {
        let rail = template.rail().unwrap();
        let menu = template == Template::Menu;
        let kind = rail.block;
        for request in [None, Some(0.), Some(0.5), Some(4.)] {
            for inset in [None, Some(0.), Some(0.375), Some(1.25), Some(4.)] {
                let mut scene = Preset::Compact.scene(template);
                let root = &mut scene.composition.as_mut().unwrap().root;
                root.style.gap = request;
                root.find_mut(kind.id()).unwrap().style.inset = inset;
                scene.options.density = Some(Density::Compact);
                assert!(scene.prepare(id).is_err(), "{id} has no density control");
                scene.options.density = None;
                let original = scene.clone();
                let doc = scene.prepare(id).unwrap();
                for user in [None, Some(Density::Spacious)] {
                    let profile = SceneChoice {
                        layout: true,
                        density: user,
                        ..Default::default()
                    };
                    let facts = Facts {
                        usable_rem: 80.,
                        ..Default::default()
                    };
                    let plan = doc.layout(&profile, facts).unwrap();
                    let native = doc.native_style(&profile, kind, facts).unwrap();
                    let gap = request.unwrap_or(default);
                    let expected = Spacing {
                        owner: kind,
                        gap: (if menu { gap } else { inset.unwrap_or(gap) }).min(upper),
                        padding: if menu {
                            inset.unwrap_or(1.0625).clamp(0.5, 1.5)
                        } else {
                            0.
                        },
                    };
                    assert_eq!(
                        plan.spacing,
                        Some(expected),
                        "{id} gap={request:?}, inset={inset:?}, local={user:?}"
                    );
                    assert_eq!(
                        rail.spacing(doc.native_gap(&profile, facts), native.inset),
                        expected
                    );
                    let block = plan.get(kind.id()).unwrap();
                    assert_eq!(plan.inset(kind, block.style), expected.padding);
                    assert_eq!(block.style.inset, inset);
                    assert_eq!(native, block.style);
                }
                assert_eq!(scene, original);
            }
        }
    }
}

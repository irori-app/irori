use super::*;
use irori_settings_schema::settings::SceneChoice;

#[test]
fn widget_slots_are_optional_and_metadata_is_independent() {
    let scene = Preset::Blank.scene(Template::Game);
    let (scene, one) = scene
        .edited("desktop.game", "root", Edit::Insert(Kind::Widget))
        .unwrap();
    let (mut scene, two) = scene.edited("desktop.game", &one, Edit::Duplicate).unwrap();
    scene
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut(&two)
        .unwrap()
        .style
        .widget = Some(Widget::Second);
    let s = scene.prepare("desktop.game").unwrap();
    let prefs = SceneChoice {
        layout: true,
        ..Default::default()
    };
    for count in 0..4 {
        let p = s
            .layout(
                &prefs,
                Facts {
                    usable_rem: 80.,
                    provider: count != 0,
                    provider_count: Some(count),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(p.get(&one).is_some());
        assert_eq!(p.get(&two).is_some(), count >= 2);
        assert!(p.get("actions").is_some());
    }
    let raw = serde_json::to_string(&scene).unwrap();
    assert_eq!(serde_json::from_str::<Scene>(&raw).unwrap(), scene);
}

#[test]
fn reject_misplaced_fields_and_overrides() {
    let mut s = Preset::Blank.scene(Template::Library);
    s.composition.as_mut().unwrap().root.children[0]
        .style
        .spotlight = Some(Spotlight::Right);
    s.prepare("desktop.library").unwrap();
    assert!(s.prepare("screen.library").is_err());
    for style in [
        Style {
            stroke: Some(4),
            ..Default::default()
        },
        Style {
            rounding: Some(25),
            ..Default::default()
        },
        Style {
            art: Some(Art::Dawn),
            ..Default::default()
        },
        Style {
            widget: Some(Widget::First),
            ..Default::default()
        },
    ] {
        let mut scene = Preset::Blank.scene(Template::Game);
        scene.composition.as_mut().unwrap().root.narrow(style);
        assert!(scene.prepare("desktop.game").is_err());
    }
    assert!(serde_json::from_str::<Style>(r#"{"art":"../secret"}"#).is_err());
}

#[test]
fn portable_sizes_preserve_grid_space() {
    for position in [Spotlight::Left, Spotlight::Right] {
        assert_eq!(position.fit(80., 50.), position);
        assert_eq!(position.fit(60., 50.), Spotlight::Top);
        assert_eq!(position.fit(100., 30.), Spotlight::Off);
    }
}

#[test]
fn stack_distribution_preserves_order_and_rejects_impossible_spacing() {
    let mut layers = vec![];
    for (id, x, w) in [("a", 85, 20), ("b", 10, 10), ("c", 22, 30)] {
        let mut n = Node::new(id, Kind::Layer);
        n.style = Style {
            width_percent: Some(w),
            x_percent: Some(x),
            art: Some(Art::Lines),
            ..Default::default()
        };
        layers.push(n);
    }
    let mut s = Preset::Blank.scene(Template::Game);
    s.composition
        .as_mut()
        .unwrap()
        .root
        .children
        .push(Node::group("art", Kind::Stack, layers));
    let selected = ["a", "b", "c"].into_iter().map(String::from).collect();
    let facts = Facts {
        usable_rem: 80.,
        ..Default::default()
    };
    let distribute = |scene: &Scene| {
        scene.align_selection(&selected, "desktop.game", false, group::DISTRIBUTE, facts)
    };
    let out = distribute(&s).unwrap();
    let root = &out.composition.as_ref().unwrap().root;
    for (id, x) in [("b", 0), ("c", 43), ("a", 100)] {
        assert_eq!(root.find(id).unwrap().style.x_percent, Some(x));
    }
    s.composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("a")
        .unwrap()
        .style
        .width_percent = Some(99);
    assert!(distribute(&s).is_err());
}

#[test]
fn style_overlay_preserves_explicit_false_zero_and_inherited_fields() {
    use serde_json::json;
    let base = Style {
        hidden: Some(true),
        gap: Some(2.),
        inset: Some(1.),
        ..Default::default()
    };
    let next = serde_json::from_value(json!({"hidden":false,"gap":0})).unwrap();
    assert_eq!(
        serde_json::to_value(base.overlay(next)).unwrap(),
        json!({"hidden": false, "gap":0.0,"inset":1.0})
    );
    assert!(serde_json::from_value::<Style>(json!({"unknown":1})).is_err());
}

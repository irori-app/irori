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

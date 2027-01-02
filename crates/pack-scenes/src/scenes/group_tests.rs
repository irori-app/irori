use super::*;
use crate::surfaces::Template;
#[test]
fn overlapping_labels_never_replace_the_previous_scene() {
    let scene = Preset::Cinema.scene(Template::Game);
    let (scene, first) = scene
        .edited("desktop.game", "stage", Edit::Insert(Kind::Layer))
        .unwrap();
    let (mut scene, second) = scene
        .edited("desktop.game", "stage", Edit::Insert(Kind::Layer))
        .unwrap();
    let mut selected = BTreeSet::new();
    for (id, x) in [(&first, 0), (&second, 100)] {
        selected.insert(id.to_owned());
        let layer = scene
            .composition
            .as_mut()
            .unwrap()
            .root
            .find_mut(id)
            .unwrap();
        layer.caption = Some("Caption".into());
        layer.style.x_percent = Some(x);
        layer.style.y_percent = Some(90);
    }
    let original = scene.clone();
    let problem = scene
        .align_selection(&selected, "desktop.game", false, 50, Facts::default())
        .unwrap_err()
        .to_string();
    assert!(
        problem.contains(&first) && problem.contains(&second),
        "{problem}"
    );
    assert_eq!(scene, original);
}

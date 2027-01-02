use super::*;
use crate::{
    scenes::{Edit, Kind, Node, Preset},
    share::studio::Design,
    surfaces::Template,
};

#[test]
fn public_fields_flag_local_references_without_echoing_them() {
    for raw in [
        "/home/alice/picture.png",
        "copied from C:\\Users\\alex\\x",
        "file:///tmp/s",
        "token=example",
        "Sign in?access_token=t",
        "account_id = 42",
        "Authorization: Bearer example",
        "created by 76561190000000000",
    ] {
        let err = field("changes", raw).unwrap_err();
        assert!(!format!("{err:#}").contains(raw));
    }
    for raw in [
        "Public artwork by Vale",
        "Bearer of Light",
        "https://example.org/users/painter",
        "No accounts or passwords",
        "Version 1.0.2",
        "MIT",
        "CC BY 4.0",
    ] {
        field("credits", raw).unwrap();
    }
}

#[test]
fn targeted_repair_of_shared_caption_is_undoable_and_rechecked_by_the_archive_reader() {
    const SCREEN: &str = "desktop.game";
    const PRIVATE: &str = "76561190000000000";
    let mut scene = Preset::Blank.scene(Template::Game);
    let root = &mut scene.composition.as_mut().unwrap().root;
    let mut layer = Node::new("tag", Kind::Layer);
    layer.caption = Some(PRIVATE.into());
    let title = root.children.remove(0);
    root.children
        .insert(0, Node::group("stack", Kind::Stack, vec![title, layer]));
    let (linked, _) = scene
        .edited(
            SCREEN,
            "tag",
            Edit::Link {
                name: "Status".into(),
                license: "MIT".into(),
                credits: "Pia".into(),
            },
        )
        .unwrap();
    let (both, _) = linked.edited(SCREEN, "tag", Edit::Duplicate).unwrap();
    let mut design = Design::template().unwrap();
    let mut m = design.review().unwrap().manifest().clone();
    design.scenes_mut().insert(SCREEN.into(), both.clone());
    let err = design.review().err().unwrap();
    let issue = err.downcast_ref::<Finding>().unwrap();
    assert_eq!(issue.screen.as_deref(), Some(SCREEN));
    assert_eq!(issue.block.as_deref(), Some("tag"));
    assert_eq!(issue.field, "caption");
    assert!(!format!("{err:#}").contains(PRIVATE));
    m.extra
        .insert("scenes".into(), serde_json::json!({SCREEN:both}));
    let err = PackManifest::parse_bytes(&serde_json::to_vec(&m).unwrap()).unwrap_err();
    assert_eq!(err.downcast_ref::<Finding>().unwrap(), issue);
    let id = issue.anchor(both.composition.as_ref().unwrap());
    let replace = |text: &str| Edit::ReplacePublicText(Box::new(issue.clone()), text.into());
    assert!(both.edited(SCREEN, &id, replace(PRIVATE)).is_err());
    let (clean, _) = both.edited(SCREEN, &id, replace("Ready")).unwrap();
    assert_eq!(
        clean
            .composition
            .as_ref()
            .unwrap()
            .components
            .values()
            .next()
            .unwrap()
            .version,
        2
    );
    assert!(clean.edited(SCREEN, &id, replace("Stale")).is_err());
    let mut session = crate::share::studio::Session::new(design);
    assert!(session.change(|d| {
        d.scenes_mut().insert(SCREEN.into(), clean);
    }));
    let archive = session.current().review().unwrap().build().unwrap();
    archive.test_locally().unwrap();
    assert!(session.step(false));
    assert!(session.current().review().is_err());
}

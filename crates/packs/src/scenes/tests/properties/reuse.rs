use super::*;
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

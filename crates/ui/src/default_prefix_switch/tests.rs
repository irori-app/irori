use super::*;

#[test]
fn format_affected_games_handles_one_two_three_and_more() {
    crate::i18n::register(crate::i18n::CATALOGS);
    assert_eq!(format_affected_games(&[]), "");
    assert_eq!(format_affected_games(&["Hades II".into()]), "Hades II");
    assert_eq!(
        format_affected_games(&["Hades II".into(), "Celeste".into()]),
        "Hades II and Celeste"
    );
    assert_eq!(
        format_affected_games(&["Hades II".into(), "Celeste".into(), "Cuphead".into()]),
        "Hades II, Celeste, and Cuphead"
    );
    assert_eq!(
        format_affected_games(&[
            "Hades II".into(),
            "Celeste".into(),
            "Cuphead".into(),
            "Silksong".into(),
            "Balatro".into(),
        ]),
        "Hades II, Celeste, Cuphead, and 2 more"
    );
}

#[test]
fn switch_kind_classifies_transitions() {
    assert_eq!(SwitchKind::of("", Some("/p/Default")), SwitchKind::ToShared);
    assert_eq!(SwitchKind::of("/p/Default", None), SwitchKind::ToPerGame);
    assert_eq!(
        SwitchKind::of("/p/Default", Some("/p/Shared2")),
        SwitchKind::ChangeShared
    );
}

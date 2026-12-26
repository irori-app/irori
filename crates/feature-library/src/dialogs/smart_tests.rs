use super::*;

#[test]
fn typed_values_read_back_as_they_were_written() {
    let playtime = with_texts(&Kind::Playtime.new_rule(), "2", "10");
    assert_eq!(
        playtime,
        Rule::Playtime {
            min_minutes: Some(120),
            max_minutes: Some(659)
        }
    );
    assert_eq!(texts_of(&playtime), ("2".into(), "10".into()));
    let days = with_texts(&Kind::LastPlayed.new_rule(), "30", "not a number");
    assert_eq!(
        days,
        Rule::LastPlayed {
            min_days: Some(30),
            max_days: None
        }
    );
    let tags = with_texts(&Kind::Tags.new_rule(), " Co-op , ,Puzzle", "");
    assert_eq!(texts_of(&tags), ("Co-op, Puzzle".into(), String::new()));
    // Short scales are held to their top.
    assert_eq!(
        with_texts(&Kind::Rating.new_rule(), "4", "9"),
        Rule::Rating {
            min_stars: Some(4),
            max_stars: Some(5)
        }
    );
    assert_eq!(
        with_texts(&Kind::Score.new_rule(), "", "250"),
        Rule::Score {
            min_score: None,
            max_score: Some(100)
        }
    );
    let years = with_texts(&Kind::ReleaseYear.new_rule(), "1998", "2004");
    assert_eq!(texts_of(&years), ("1998".into(), "2004".into()));
    let devs = with_texts(&Kind::Developer.new_rule(), "Valve, id Software", "");
    assert_eq!(
        devs,
        Rule::Developer {
            names: vec!["Valve".into(), "id Software".into()]
        }
    );
    for kind in [
        Kind::DateAdded,
        Kind::Size,
        Kind::TimesPlayed,
        Kind::AverageSession,
        Kind::FirstPlayed,
        Kind::HltbProgress,
    ] {
        let rule = with_texts(&kind.new_rule(), "3", "7");
        assert_eq!(texts_of(&rule), ("3".into(), "7".into()), "{kind:?}");
    }
    // Kinds picked from lists keep their values.
    let installed = Rule::Installed { installed: false };
    assert_eq!(with_texts(&installed, "x", "y"), installed);
    crate::i18n::register();
    for (ix, kind) in Kind::ALL.into_iter().enumerate() {
        assert_eq!(Kind::of(&kind.new_rule()), kind);
        assert!(!Kind::ALL[..ix].contains(&kind), "{kind:?} twice");
        // Every kind has values to type, a list to pick from or a hint.
        let picked = matches!(
            kind,
            Kind::Store
                | Kind::Installed
                | Kind::Controller
                | Kind::Status
                | Kind::AchievementStatus
                | Kind::Mode
                | Kind::AgeRating
                | Kind::System
                | Kind::ExoCollection
                | Kind::Category
                | Kind::Tags
                | Kind::Genre
                | Kind::Prefix
        );
        let ways = [kind.typed(), kind.hint().is_some(), picked];
        assert_eq!(ways.iter().filter(|w| **w).count(), 1, "{kind:?}");
        assert_eq!(
            kind.unit().is_some(),
            kind.ranged() && kind != Kind::ReleaseYear
        );
    }
    for group in Group::ALL {
        assert!(Kind::ALL.iter().any(|k| k.group() == group));
    }
}

#[test]
fn collection_with_leave_out_routes_to_smart_editor() {
    let with_leave_out = SmartCategory::new(
        "No Early Access",
        Match::Any,
        vec![Rule::Tags {
            tags: vec!["RPG".into()],
        }],
        vec![Rule::Tags {
            tags: vec!["Early Access".into()],
        }],
    );
    assert!(!crate::dialogs::collection::is_simple_tag_collection(
        &with_leave_out
    ));

    let simple = SmartCategory::new(
        "Just RPG",
        Match::Any,
        vec![Rule::Tags {
            tags: vec!["RPG".into()],
        }],
        vec![],
    );
    assert!(crate::dialogs::collection::is_simple_tag_collection(
        &simple
    ));
}

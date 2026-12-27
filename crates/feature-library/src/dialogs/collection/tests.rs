use super::*;

#[test]
fn builds_and_extracts_hybrid_collection_preserving_inclusions_exclusions_and_icon() {
    let mut base = SmartCategory::default();
    base.excluded_games.insert("steam:570".into());
    let mut included = BTreeSet::new();
    included.insert("gog:42".into());
    let built = build_collection_category(
        &base,
        "Souls & Action".into(),
        Some("red".into()),
        Some("flame".into()),
        true,
        &[
            "Souls-like".into(),
            "souls-like".into(),
            " Action ".into(),
            "".into(),
        ],
        &included,
        &base.excluded_games,
    );
    assert!(is_simple_tag_collection(&built));
    assert!(!built.manual_only);
    assert_eq!(built.name, "Souls & Action");
    assert_eq!(built.matching, Match::Any);
    assert!(built.look.pinned);
    assert_eq!(built.look.colour.as_deref(), Some("red"));
    assert_eq!(built.look.icon.as_deref(), Some("flame"));
    assert_eq!(built.included_games, included);
    assert_eq!(built.excluded_games, base.excluded_games);
    assert_eq!(built.rules.len(), 2);
    assert_eq!(
        built.rules[0].rule,
        Some(Rule::Tags {
            tags: vec!["Souls-like".into(), "Action".into()]
        })
    );
    assert_eq!(
        built.rules[1].rule,
        Some(Rule::Genre {
            genres: vec!["Souls-like".into(), "Action".into()]
        })
    );
    assert_eq!(extract_terms(&built), vec!["Souls-like", "Action"]);

    // Manual-only collection (0 tags) marks `manual_only = true` and normalizes default icon.
    let manual = build_collection_category(
        &SmartCategory::default(),
        "Weekend Backlog".into(),
        None,
        Some("sparkles".into()),
        false,
        &[],
        &included,
        &BTreeSet::new(),
    );
    assert!(is_simple_tag_collection(&manual));
    assert!(manual.manual_only);
    assert!(!manual.look.pinned);
    assert!(manual.rules.is_empty());
    assert_eq!(manual.look.icon, None);
    assert_eq!(manual.included_games, included);
}

#[test]
fn non_tag_or_match_all_smart_categories_are_not_simple_tag_collections() {
    let with_installed = SmartCategory::new(
        "Installed RPGs",
        Match::Any,
        vec![
            Rule::Tags {
                tags: vec!["RPG".into()],
            },
            Rule::Installed { installed: true },
        ],
        vec![],
    );
    assert!(!is_simple_tag_collection(&with_installed));

    let match_all_tags = SmartCategory::new(
        "Action AND RPG",
        Match::All,
        vec![
            Rule::Tags {
                tags: vec!["Action".into()],
            },
            Rule::Genre {
                genres: vec!["RPG".into()],
            },
        ],
        vec![],
    );
    assert!(!is_simple_tag_collection(&match_all_tags));
}

#[test]
fn popular_tags_include_souls_like_and_have_65_plus_unique_keys() {
    let mut keys = HashSet::new();
    for &tag in POPULAR_TAGS {
        let key = tag_key(tag);
        assert!(!key.is_empty(), "empty key for {tag}");
        assert!(keys.insert(key), "duplicate tag_key for {tag}");
    }
    assert!(
        keys.len() >= 65,
        "expected at least 65 curated gamer tags, got {}",
        keys.len()
    );
    assert!(
        keys.contains(&tag_key("Souls-like")),
        "POPULAR_TAGS must include Souls-like"
    );
}

#[test]
fn returning_to_collection_preserves_advanced_conditions() {
    use irori_services::Condition;
    let mut base = SmartCategory::default();
    base.matching = Match::All;
    base.rules
        .push(Condition::new(Rule::Installed { installed: true }));
    base.leave_out.push(Condition::new(Rule::Tags {
        tags: vec!["Horror".into()],
    }));
    let updated = build_collection_category(
        &base,
        "Weekend".into(),
        None,
        None,
        true,
        &[],
        &base.included_games,
        &base.excluded_games,
    );
    assert_eq!(updated.rules, base.rules);
    assert_eq!(updated.matching, base.matching);
    assert_eq!(updated.leave_out, base.leave_out);
    assert!(!updated.manual_only);
}

use super::*;
#[test]
fn reversal_skips_newer_user_changes_hidden_games_and_existing_categories() {
    let mut d = UserData::default();
    let patches = |name: &str| {
        ["a", "b", "c"]
            .into_iter()
            .map(|id| Patch {
                key: id.into(),
                before: None,
                after: name.into(),
                created_category: false,
            })
            .collect()
    };
    d.hidden.insert("b".into());
    d.categories
        .entry("First".into())
        .or_default()
        .insert("c".into());
    let edits = apply(&mut d, Field::Category, patches("First"), false);
    assert_eq!(edits.len(), 1);
    apply(&mut d, Field::Category, edits, true);
    assert_eq!(d.categories["First"].len(), 1);
    let edits = apply(&mut d, Field::Category, patches("Fresh"), false);
    assert_eq!(d.categories["Fresh"].len(), 2);
    apply(&mut d, Field::Category, edits, true);
    assert!(!d.categories.contains_key("Fresh"));
    let edits = apply(&mut d, Field::Publisher, patches("Demo"), false);
    d.overrides.get_mut("a").unwrap().publisher = Some("Later".into());
    assert_eq!(apply(&mut d, Field::Publisher, edits, true).len(), 1);
    assert_eq!(d.overrides["a"].publisher.as_deref(), Some("Later"));
    assert!(!d.overrides.contains_key("c"));
}

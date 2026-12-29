use super::*;

fn smart(name: &str) -> SmartCategory {
    serde_json::from_value(serde_json::json!({
        "name": name, "match": "all",
        "rules": [{"rule": "favourite"}], "leaveOut": []
    }))
    .unwrap()
}

#[test]
fn a_file_carries_categories_to_another_computer() {
    let mut here = UserData::default();
    here.categories
        .insert("RPG".into(), ["gog:1".to_string()].into());
    here.categories.insert("Empty".into(), BTreeSet::new());
    here.smart_categories.insert("s-1".into(), smart("Short"));
    here.category_looks.insert(
        "RPG".into(),
        CategoryLook {
            pinned: true,
            ..Default::default()
        },
    );
    // A look left behind by a deleted category stays out of the file.
    here.category_looks
        .insert("Gone".into(), CategoryLook::default());
    here.favourites.insert("gog:1".into());

    let text = serde_json::to_string(&categories_file(&here)).unwrap();
    let file = parse(&text).unwrap();
    assert!(!file.category_looks.contains_key("Gone"));

    let mut there = UserData::default();
    there
        .categories
        .insert("RPG".into(), ["legendary:x".to_string()].into());
    let result = merge(&mut there, &file);
    assert_eq!(
        result,
        CategoriesImport {
            added: 2,
            extended: 1,
            skipped: 0
        }
    );
    assert_eq!(there.categories["RPG"].len(), 2);
    assert!(there.categories["Empty"].is_empty());
    assert_eq!(there.smart_categories["s-1"].name, "Short");
    assert!(there.category_looks["RPG"].pinned);
    // Nothing but categories travels.
    assert!(there.favourites.is_empty());

    // Importing again changes nothing.
    assert_eq!(merge(&mut there, &file), CategoriesImport::default());
}

#[test]
fn names_stay_unique_across_both_kinds() {
    let mut file = CategoriesFile {
        format: FORMAT.into(),
        version: VERSION,
        ..Default::default()
    };
    file.categories.insert("Short".into(), BTreeSet::new());
    file.smart_categories.insert("s-2".into(), smart("rpg"));
    let mut d = UserData::default();
    d.categories.insert("RPG".into(), BTreeSet::new());
    d.smart_categories.insert("s-1".into(), smart("Short"));
    let result = merge(&mut d, &file);
    assert_eq!(result.skipped, 2);
    assert_eq!(result.added, 0);
    assert!(!d.smart_categories.contains_key("s-2"));
}

#[test]
fn reads_the_categories_of_a_backup() {
    let text = serde_json::json!({
        "format": "irori-backup",
        "version": 1,
        "library": {
            "favourites": ["gog:1"],
            "categories": {"RPG": ["gog:1"]}
        }
    })
    .to_string();
    let file = parse(&text).unwrap();
    assert_eq!(file.categories["RPG"].len(), 1);

    let no_library = r#"{"format": "irori-backup", "version": 1}"#;
    assert!(parse(no_library).is_err());
    assert!(parse(r#"{"format": "something-else"}"#).is_err());
    assert!(parse("not json").is_err());
    let newer = r#"{"format": "irori-categories", "version": 99}"#;
    assert!(parse(newer).is_err());
}

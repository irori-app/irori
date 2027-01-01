use super::*;

#[test]
fn legacy_and_paginated_stores_both_work() {
    let row = json!({"title":"Title","app_name":"42"});
    let mut legacy = Catalog::empty();
    assert_eq!(legacy.extend(json!([row])).unwrap(), None);
    assert_eq!(legacy.games.len(), 1);
    assert_eq!(Catalog::empty().extend(Value::Null).unwrap(), None);
    let mut paged = Catalog::empty();
    assert_eq!(
        paged
            .extend(json!({"games":[row],"next_cursor":"page+2"}))
            .unwrap(),
        Some("page+2".into())
    );
    assert_eq!(
        paged
            .extend(json!({"games":[{"title":"Another","app_name":"43"}],"next_cursor":null}))
            .unwrap(),
        None
    );
    assert_eq!(paged.games.len(), 2);
    assert_eq!(paged.games.last().unwrap().app_name, "43");
}

#[test]
fn no_partial_nulls_duplicate_ids_invalid_records_loops_or_unbounded_imports() {
    let row = json!({"title":"Title","app_name":"42"});
    for invalid in [
        Value::Null,
        json!([]),
        json!({"games":[row]}),
        json!({"games":[{}]}),
        json!({"games":[],"next_cursor":"again"}),
        json!({"games":[],"next_cursor":"   "}),
        json!({"games":[],"next_cursor":"a".repeat(MAX_CURSOR_BYTES+1)}),
        json!({"games":[],"next_cursor":"\n"}),
        json!({"games":[],"nextCursor":"typo"}),
    ] {
        let mut batch = Catalog::empty();
        batch
            .extend(json!({"games":[row],"next_cursor":"again"}))
            .unwrap();
        assert!(batch.extend(invalid).is_err());
    }
    let mut batch = Catalog::empty();
    for n in 1..MAX_PAGES {
        batch
            .extend(json!({"games":[],"next_cursor":n.to_string()}))
            .unwrap();
    }
    assert!(
        batch
            .extend(json!({"games":[],"next_cursor":"too-far"}))
            .is_err()
    );
    let mut batch = Catalog::empty();
    batch.remaining = Budget(4);
    assert!(batch.extend(json!({"games":[]})).is_err());
}

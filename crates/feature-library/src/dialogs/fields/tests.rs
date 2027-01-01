use super::*;

#[test]
fn the_search_finds_values_by_any_part() {
    let values = vec![
        FieldValue {
            value: "Role-playing".into(),
            games: 3,
        },
        FieldValue {
            value: "Action".into(),
            games: 2,
        },
    ];
    let names = |q: &str| -> Vec<String> {
        matching(&values, q)
            .iter()
            .map(|v| v.value.clone())
            .collect()
    };
    assert_eq!(names(""), ["Role-playing", "Action"]);
    assert_eq!(names("PLAY"), ["Role-playing"]);
    assert!(names("strategy").is_empty());
}

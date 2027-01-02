use super::*;
#[test]
fn comparison_matches_stable_ids_and_distinguishes_missing_games() {
    let game = serde_json::json!({"key":"a:3","title":"Demo","minutes":15,"total":2,"unlocked":1,"sessions":[["2026-05-21",900]]});
    let mut local = HashMap::from([("b:3".into(), [1, 0, 2, 1])]);
    assert_eq!(compare_counts(&game, None), ["15", "1/2", "1"]);
    assert_eq!(compare_counts(&game, Some(&local))[0], "∅ → 15");
    local.insert("a:3".into(), [10, 0, 2, 0]);
    assert_eq!(
        compare_counts(&game, Some(&local)),
        ["10 → 15", "0/2 → 1/2", "0 → 1"]
    );
}

use super::*;

fn game(developer: Option<&str>, genres: &[&str]) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        developer: developer.map(str::to_string),
        genres: genres.iter().map(|g| g.to_string()).collect(),
        ..Default::default()
    })
}

#[test]
fn shared_values_show_and_differing_ones_wait_for_typing() {
    let games = [
        game(Some("Supergiant"), &["Action", "Roguelike"]),
        game(Some("Supergiant"), &["Action"]),
    ];
    let before = shared(&games);
    assert_eq!(before.developer.as_deref(), Some("Supergiant"));
    assert_eq!(before.publisher.as_deref(), Some(""));
    assert_eq!(before.genres, None);
    assert!(edit_from(&before, "Supergiant", "", "").is_empty());
    let edit = edit_from(&before, "", "", "Roguelike; Action ,");
    assert_eq!(edit.developer, Some(None));
    assert_eq!(edit.publisher, None);
    assert_eq!(
        edit.genres,
        Some(Some(vec!["Roguelike".to_string(), "Action".to_string()]))
    );
}

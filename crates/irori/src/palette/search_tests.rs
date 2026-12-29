use super::*;
use irori_core::Runner;

fn game(app: &str, title: &str) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(Runner::Gog),
        app_name: app.into(),
        title: title.into(),
        ..Default::default()
    })
}

fn titles(found: &[Arc<GameInfo>]) -> Vec<&str> {
    found.iter().map(|g| g.title.as_str()).collect()
}

#[test]
fn ranks_like_the_library_search_and_stops_at_the_cap() {
    let games = vec![
        game("1", "Shadow of the Tomb Raider"),
        game("2", "Hades II"),
        game("3", "Hades"),
        game("4", "The Witcher 3"),
    ];
    let index = SearchIndex::build(&games);
    // The exact title first, then the prefix match.
    assert_eq!(
        titles(&rank_games(&games, &index, "hades", |_| true, 10)),
        ["Hades", "Hades II"]
    );
    // Roman numerals read as digits, as in the library.
    assert_eq!(
        titles(&rank_games(&games, &index, "hades 2", |_| true, 10)),
        ["Hades II"]
    );
    assert_eq!(
        rank_games(&games, &index, "hades", |_| true, 1).len(),
        1,
        "never more rows than the cap"
    );
    assert!(rank_games(&games, &index, "  ", |_| true, 10).is_empty());
}

#[test]
fn leaves_out_what_keep_refuses() {
    let games = vec![game("1", "Hades"), game("2", "Hades II")];
    let index = SearchIndex::build(&games);
    let found = rank_games(&games, &index, "hades", |g| g.app_name != "1", 10);
    assert_eq!(titles(&found), ["Hades II"]);
}

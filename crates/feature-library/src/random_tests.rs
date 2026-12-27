use super::*;
use irori_core::Runner;

fn game(app: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(Runner::Gog),
        app_name: app.into(),
        is_installed: installed,
        ..Default::default()
    })
}

#[test]
fn prefers_installed_games_and_skips_hidden_ones() {
    let games = [game("1", false), game("2", true), game("3", true)];
    let hidden: BTreeSet<String> = ["gog:3".to_string()].into();
    for roll in 0..10 {
        assert_eq!(
            pick(&games, &hidden, &[], roll),
            Some(GameId::new(Runner::Gog, "2"))
        );
    }
    let none_installed = [game("1", false), game("4", false)];
    let picks: BTreeSet<_> = (0..4)
        .filter_map(|r| pick(&none_installed, &BTreeSet::new(), &[], r))
        .collect();
    assert_eq!(picks.len(), 2);
    assert_eq!(pick(&[], &hidden, &[], 3), None);
    let all_hidden: BTreeSet<String> = ["gog:2".to_string(), "gog:3".to_string()].into();
    assert_eq!(
        pick(&games[1..], &all_hidden, &[], 1),
        None,
        "hidden games are never picked"
    );
}

#[test]
fn recent_picks_wait_while_others_remain() {
    let games = [game("1", true), game("2", true), game("3", true)];
    let none = BTreeSet::new();
    let recent = ["gog:1".to_string(), "gog:2".to_string()];
    for roll in 0..10 {
        assert_eq!(
            choose(&games, &none, &recent, roll),
            Some(GameId::new(Runner::Gog, "3")),
            "the one game not picked lately"
        );
    }
    // Every game was picked lately: anything but the last pick.
    let all = [
        "gog:3".to_string(),
        "gog:1".to_string(),
        "gog:2".to_string(),
    ];
    for roll in 0..10 {
        assert_ne!(
            choose(&games, &none, &all, roll),
            Some(GameId::new(Runner::Gog, "2"))
        );
    }
    // One game only: it is picked again rather than nothing.
    assert_eq!(
        choose(&games[..1], &none, &["gog:1".to_string()], 7),
        Some(GameId::new(Runner::Gog, "1"))
    );
}

#[test]
fn shuffle_draws_from_all_shown_games_not_only_installed() {
    let pool = vec![
        game("1", true),
        game("2", false),
        game("3", false),
        game("4", false),
    ];
    let hidden: BTreeSet<String> = ["gog:4".to_string()].into();
    let picks: BTreeSet<GameId> = (0..12)
        .filter_map(|roll| {
            let (eligible, winner) = select_shuffle_winner(pool.clone(), &hidden, &[], roll)?;
            assert_eq!(eligible.len(), 3, "hidden game excluded from reel pool");
            Some(winner.id())
        })
        .collect();
    assert_eq!(
        picks,
        [
            GameId::new(Runner::Gog, "1"),
            GameId::new(Runner::Gog, "2"),
            GameId::new(Runner::Gog, "3"),
        ]
        .into_iter()
        .collect(),
        "shuffle in All must draw across both installed and uninstalled games"
    );
    // Recent winner is skipped on the next roll while other games remain.
    let recent = ["gog:1".to_string()];
    for roll in 0..10 {
        let (_, winner) =
            select_shuffle_winner(pool.clone(), &hidden, &recent, roll).expect("winner");
        assert_ne!(winner.id(), GameId::new(Runner::Gog, "1"));
    }
}

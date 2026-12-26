use super::*;
use crate::filter::tests::game;
use std::collections::HashMap;

#[test]
fn recent_falls_back_to_playtime() {
    use irori_core::PlaytimeRecord;
    let games: HashMap<GameId, Arc<GameInfo>> = [
        game(Runner::Gog, "1", "Witcher", true),
        game(Runner::Legendary, "a", "Alan Wake", false),
        game(Runner::Legendary, "b", "Hades", true),
    ]
    .into_iter()
    .map(|g| (g.id(), g))
    .collect();
    let lookup = |id: &GameId| games.get(id).cloned();
    let played = |when: &str| PlaytimeRecord {
        total_minutes: 10,
        last_played: Some(when.into()),
        ..Default::default()
    };
    let mut user = UserData::default();
    user.playtime
        .insert("gog:1".into(), played("2026-10-01T10:00:00Z"));
    user.playtime
        .insert("legendary:b".into(), played("2026-10-20T10:00:00Z"));
    // Newer uninstalled game must be excluded from Continue playing.
    user.playtime
        .insert("legendary:a".into(), played("2026-10-25T10:00:00Z"));
    let (_, recent) =
        top_games(LibraryTopSection::RecentlyPlayed, 8, false, &user, &lookup).unwrap();
    let titles: Vec<_> = recent.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Hades", "Witcher"]);

    // Removing a game from Continue playing when `recent` is empty (playtime fallback)
    // must actually drop it instead of falling back again.
    user.recent_dismissed.insert("legendary:b".into());
    let (_, recent) =
        top_games(LibraryTopSection::RecentlyPlayed, 8, false, &user, &lookup).unwrap();
    let titles: Vec<_> = recent.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Witcher"]);

    user.recent_dismissed.insert("gog:1".into());
    assert!(top_games(LibraryTopSection::RecentlyPlayed, 8, false, &user, &lookup).is_none());
}

#[test]
fn recent_and_favourites() {
    let games: HashMap<GameId, Arc<GameInfo>> = [
        game(Runner::Gog, "1", "Witcher", true),
        game(Runner::Legendary, "a", "Alan Wake", false),
        game(Runner::Legendary, "b", "Hades", true),
    ]
    .into_iter()
    .map(|g| (g.id(), g))
    .collect();
    let lookup = |id: &GameId| games.get(id).cloned();
    let mut user = UserData {
        recent: vec![
            "legendary:a".into(),
            "gone:x".into(),
            "legendary:b".into(),
            "gog:1".into(),
        ],
        ..Default::default()
    };
    user.hidden.insert("gog:1".into());
    user.favourites.insert("legendary:b".into());
    user.favourites.insert("legendary:a".into());

    let (kind, recent) =
        top_games(LibraryTopSection::RecentlyPlayed, 8, false, &user, &lookup).unwrap();
    assert_eq!(kind, TopKind::ContinuePlaying);
    let titles: Vec<_> = recent.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Hades"]);

    let (_, recent) =
        top_games(LibraryTopSection::RecentlyPlayed, 8, true, &user, &lookup).unwrap();
    let titles: Vec<_> = recent.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Hades", "Witcher"]);

    let (_, recent) = top_games(
        LibraryTopSection::RecentlyPlayedInstalled,
        8,
        true,
        &user,
        &lookup,
    )
    .unwrap();
    let titles: Vec<_> = recent.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Hades", "Witcher"]);

    let (_, recent) =
        top_games(LibraryTopSection::RecentlyPlayed, 1, true, &user, &lookup).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].title, "Hades");

    let only_uninstalled = UserData {
        recent: vec!["legendary:a".into()],
        ..Default::default()
    };
    assert!(
        top_games(
            LibraryTopSection::RecentlyPlayed,
            8,
            false,
            &only_uninstalled,
            &lookup,
        )
        .is_none()
    );

    let (kind, favs) = top_games(LibraryTopSection::Favourites, 8, false, &user, &lookup).unwrap();
    assert_eq!(kind, TopKind::Favourites);
    let titles: Vec<_> = favs.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Alan Wake", "Hades"]);

    assert!(top_games(LibraryTopSection::Disabled, 8, false, &user, &lookup).is_none());
    user.favourites.clear();
    assert!(top_games(LibraryTopSection::Favourites, 8, false, &user, &lookup).is_none());
}

#[test]
fn favourites_put_the_last_played_first() {
    use irori_core::PlaytimeRecord;
    let games: HashMap<GameId, Arc<GameInfo>> = [
        game(Runner::Gog, "1", "Witcher", true),
        game(Runner::Legendary, "a", "Alan Wake", false),
        game(Runner::Legendary, "b", "Hades", true),
        game(Runner::Legendary, "c", "Celeste", true),
        game(Runner::Legendary, "d", "Bastion", true),
    ]
    .into_iter()
    .map(|g| (g.id(), g))
    .collect();
    let lookup = |id: &GameId| games.get(id).cloned();
    let mut user = UserData {
        recent: vec!["legendary:b".into()],
        ..Default::default()
    };
    user.playtime.insert(
        "gog:1".into(),
        PlaytimeRecord {
            total_minutes: 10,
            last_played: Some("2026-10-01T10:00:00Z".into()),
            ..Default::default()
        },
    );
    for key in [
        "gog:1",
        "legendary:a",
        "legendary:b",
        "legendary:c",
        "legendary:d",
    ] {
        user.favourites.insert(key.into());
    }
    let (_, favs) = top_games(LibraryTopSection::Favourites, 8, false, &user, &lookup).unwrap();
    let titles: Vec<_> = favs.iter().map(|g| g.title.as_str()).collect();
    // Hades from the history, Witcher from playtime, then the never
    // played by title.
    assert_eq!(
        titles,
        vec!["Hades", "Witcher", "Alan Wake", "Bastion", "Celeste"]
    );
}

#[test]
fn parses_keys() {
    assert_eq!(parse_key("gog:123"), Some(GameId::new(Runner::Gog, "123")));
    assert_eq!(
        parse_key("sideload:a:b"),
        Some(GameId::new(Runner::Sideload, "a:b"))
    );
    assert_eq!(parse_key("nope"), None);
    assert_eq!(parse_key("steam:1"), Some(GameId::new(Runner::Steam, "1")));
    assert_eq!(parse_key("uplay:1"), None);
}

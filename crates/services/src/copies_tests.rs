use irori_core::game::GameOverrides;

use super::*;

fn game(runner: Runner, app: &str, title: &str) -> Arc<GameInfo> {
    with(runner, app, title, |_| {})
}

fn with(runner: Runner, app: &str, title: &str, f: impl FnOnce(&mut GameInfo)) -> Arc<GameInfo> {
    let mut g = GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: title.into(),
        ..Default::default()
    };
    f(&mut g);
    Arc::new(g.finalize())
}

fn groups(g: &Grouped) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = g
        .groups
        .iter()
        .map(|ids| ids.iter().map(GameId::key).collect())
        .collect();
    out.sort();
    out
}

#[test]
fn copies_of_one_title_on_several_stores_are_one_entry() {
    let games = vec![
        game(Runner::Steam, "1145360", "Hades"),
        game(Runner::Legendary, "Min", "HADES"),
        game(Runner::Gog, "1", "Celeste"),
        game(Runner::Gog, "2", "Hades"),
    ];
    let grouped = group(games, &UserData::default(), true, &[]);
    assert_eq!(grouped.entries.len(), 2);
    assert_eq!(grouped.others.len(), 2);
    assert_eq!(
        groups(&grouped),
        [vec!["legendary:Min", "gog:2", "steam:1145360"]],
        "first store in Irori's order leads when none is installed"
    );
    // Turned off, every copy is its own entry.
    let games = grouped
        .entries
        .iter()
        .chain(&grouped.others)
        .cloned()
        .collect();
    assert_eq!(
        group(games, &UserData::default(), false, &[]).entries.len(),
        4
    );
}

#[test]
fn unsure_matches_stay_apart() {
    let games = vec![
        // Two of one title on one store: editions, or a remake.
        game(Runner::Gog, "1", "Doom"),
        game(Runner::Gog, "2", "Doom"),
        game(Runner::Steam, "3", "Doom"),
        // Years apart.
        with(Runner::Steam, "4", "Prey", |g| {
            g.release_date = Some("2006-07-11".into())
        }),
        with(Runner::Legendary, "5", "Prey", |g| {
            g.release_date = Some("2017-05-05".into())
        }),
        // Added by the user, or a ROM.
        game(Runner::Sideload, "6", "Celeste"),
        game(Runner::Gog, "7", "Celeste"),
        game(Runner::Emulation, "8", "Tetris"),
        game(Runner::Steam, "9", "Tetris"),
        // Close years still match.
        with(Runner::Steam, "10", "Inside", |g| {
            g.release_date = Some("2016-06-29".into())
        }),
        with(Runner::Gog, "11", "Inside", |g| {
            g.release_date = Some("2017-07-07".into())
        }),
    ];
    let grouped = group(games, &UserData::default(), true, &[]);
    assert_eq!(groups(&grouped), [vec!["gog:11", "steam:10"]]);
}

#[test]
fn the_installed_then_the_chosen_copy_leads() {
    let games = || {
        vec![
            game(Runner::Gog, "1", "Hades"),
            with(Runner::Steam, "2", "Hades", |g| g.is_installed = true),
            game(Runner::Legendary, "3", "Hades"),
        ]
    };
    let mut user = UserData::default();
    user.overrides.insert(
        "legendary:3".into(),
        GameOverrides {
            default_copy: true,
            ..Default::default()
        },
    );
    let grouped = group(games(), &user, true, &[]);
    assert_eq!(grouped.entries[0].id().key(), "steam:2");
    assert_eq!(grouped.groups[0][1].key(), "legendary:3");
    // Without an installed copy the chosen one leads.
    let mut uninstalled = games();
    uninstalled[1] = game(Runner::Steam, "2", "Hades");
    assert_eq!(
        group(uninstalled, &user, true, &[]).entries[0].id().key(),
        "legendary:3"
    );
}

#[test]
fn chosen_default_copy_survives_library_json_roundtrip() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("library.json");
    let games = || {
        vec![
            game(Runner::Legendary, "epic-1", "Hades"),
            game(Runner::Steam, "1145360", "Hades"),
        ]
    };
    // Without a user choice, Legendary leads Steam by Runner::ALL order.
    assert_eq!(
        group(games(), &UserData::default(), true, &[]).entries[0]
            .id()
            .key(),
        "legendary:epic-1"
    );
    let mut user = UserData::default();
    user.overrides.insert(
        "steam:1145360".into(),
        GameOverrides {
            default_copy: true,
            ..Default::default()
        },
    );
    irori_core_io::json_store::write(&path, &user).expect("write library.json");
    let mut reloaded: UserData = irori_core_io::json_store::read_or_default(&path);
    reloaded.migrate();
    let grouped = group(games(), &reloaded, true, &[]);
    assert_eq!(grouped.entries[0].id().key(), "steam:1145360");
    assert_eq!(
        groups(&grouped),
        [vec!["steam:1145360", "legendary:epic-1"]]
    );
}

#[test]
fn store_priority_breaks_ties_without_overriding_installed_manual_or_last_played() {
    let games = || {
        vec![
            game(Runner::Legendary, "epic-1", "Hades"),
            game(Runner::Gog, "gog-1", "Hades"),
            game(Runner::Steam, "1145360", "Hades"),
            game(Runner::Itch, "itch-1", "Hades"),
        ]
    };
    let priority = [Runner::Steam, Runner::Itch, Runner::Gog];

    // 1. Full store_priority list orders ties ahead of remaining Runner::ALL stores.
    let grouped = group(games(), &UserData::default(), true, &priority);
    assert_eq!(grouped.entries[0].id().key(), "steam:1145360");
    assert_eq!(
        groups(&grouped),
        [vec![
            "steam:1145360",
            "itch:itch-1",
            "gog:gog-1",
            "legendary:epic-1",
        ]]
    );

    // 1b. When the #1 store is absent, the #2 store in store_priority wins over Runner::ALL.
    let without_steam: Vec<_> = games()
        .into_iter()
        .filter(|g| g.runner() != Runner::Steam)
        .collect();
    let grouped_second = group(without_steam, &UserData::default(), true, &priority);
    assert_eq!(grouped_second.entries[0].id().key(), "itch:itch-1");
    assert_eq!(
        groups(&grouped_second),
        [vec!["itch:itch-1", "gog:gog-1", "legendary:epic-1"]]
    );

    // 2. last_played beats store_priority.
    let mut played = UserData::default();
    played.playtime.insert(
        "gog:gog-1".into(),
        irori_core::game::PlaytimeRecord {
            total_minutes: 30,
            last_played: Some("2026-01-01T10:00:00Z".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        group(games(), &played, true, &priority).entries[0]
            .id()
            .key(),
        "gog:gog-1"
    );

    // 3. Per-game manual default_copy beats both last_played and store_priority.
    let mut chosen = played.clone();
    chosen.overrides.insert(
        "legendary:epic-1".into(),
        GameOverrides {
            default_copy: true,
            ..Default::default()
        },
    );
    assert_eq!(
        group(games(), &chosen, true, &priority).entries[0]
            .id()
            .key(),
        "legendary:epic-1"
    );

    // 4. Installed copy beats manual default_copy, last_played, and store_priority.
    let mut with_installed = games();
    with_installed[1] = with(Runner::Gog, "gog-1", "Hades", |g| g.is_installed = true);
    assert_eq!(
        group(with_installed, &chosen, true, &priority).entries[0]
            .id()
            .key(),
        "gog:gog-1"
    );
}

#[test]
fn games_of_one_steam_app_are_possible_copies() {
    let deluxe = game(Runner::Gog, "2", "Hades: Deluxe Edition");
    let other = game(Runner::Legendary, "3", "Hades");
    let candidates = || {
        vec![
            Candidate {
                game: deluxe.clone(),
                steam_app: Some(1145360),
                kept_apart: false,
            },
            Candidate {
                game: other.clone(),
                steam_app: Some(1145360),
                kept_apart: false,
            },
            Candidate {
                game: game(Runner::Gog, "4", "Celeste"),
                steam_app: Some(504230),
                kept_apart: false,
            },
            Candidate {
                game: game(Runner::Itch, "5", "Hades fan game"),
                steam_app: Some(1145360),
                kept_apart: true,
            },
        ]
    };
    let group = [GameId::new(Runner::Steam, "1145360")];
    // gog:2 and legendary:3 are one entry: offered once.
    let entry = |id: &GameId| match id.app_name.as_ref() {
        "3" => GameId::new(Runner::Gog, "2"),
        _ => id.clone(),
    };
    let found = possible(&group, &[1145360], candidates(), entry);
    let keys: Vec<String> = found.iter().map(|g| g.id().key()).collect();
    assert_eq!(keys, ["gog:2"]);
    // Already in the entry, or without a Steam app: nothing.
    let group = [group[0].clone(), deluxe.id(), other.id()];
    assert!(possible(&group, &[1145360], candidates(), |id| id.clone()).is_empty());
    assert!(possible(&group, &[], candidates(), |id| id.clone()).is_empty());
}

#[test]
fn the_users_combinations_and_separations_win() {
    let games = vec![
        game(Runner::Steam, "1", "The Witcher 3: Wild Hunt"),
        game(Runner::Gog, "2", "The Witcher 3: Wild Hunt - GOTY"),
        game(Runner::Legendary, "3", "Hades"),
        game(Runner::Gog, "4", "Hades"),
        game(Runner::Sideload, "5", "My Hades"),
    ];
    let mut user = UserData::default();
    let set = |user: &mut UserData, key: &str, to: &str| {
        user.overrides.insert(
            key.into(),
            GameOverrides {
                copy_of: Some(to.into()),
                ..Default::default()
            },
        );
    };
    set(&mut user, "gog:2", "steam:1");
    set(&mut user, "sideload:5", "gog:4");
    let grouped = group(games.clone(), &user, true, &[]);
    assert_eq!(
        groups(&grouped),
        [
            vec!["gog:2", "steam:1"],
            vec!["legendary:3", "gog:4", "sideload:5"],
        ]
    );
    // Separated, a copy stands alone and the rest stay together.
    set(&mut user, "legendary:3", "");
    let grouped = group(games, &user, true, &[]);
    assert_eq!(
        groups(&grouped),
        [vec!["gog:2", "steam:1"], vec!["gog:4", "sideload:5"]]
    );
}

use super::*;
use irori_extras::lutris_import::SkipReason;

fn game(id: i64, slug: &str) -> PlannedGame {
    PlannedGame {
        lutris_id: id,
        name: slug.into(),
        slug: slug.into(),
        runner: "wine".into(),
        kind: ImportKind::Skipped {
            reason: SkipReason::NotInstalled,
        },
        favourite: false,
        hidden: false,
        categories: Vec::new(),
        playtime_minutes: 0,
        last_played: None,
        cover: None,
        commands: Default::default(),
    }
}

fn plan(games: Vec<PlannedGame>) -> LutrisPlan {
    LutrisPlan {
        games,
        warnings: Vec::new(),
    }
}

fn installed(id: i64, slug: &str, exe: &str) -> PlannedGame {
    PlannedGame {
        kind: ImportKind::Windows {
            exe: exe.into(),
            args: None,
            working_dir: None,
            prefix: None,
            wine_version: None,
            arch: None,
            env: Default::default(),
            dll_overrides: Vec::new(),
        },
        ..game(id, slug)
    }
}

#[test]
fn only_games_not_seen_before_are_imported() {
    let mut seen = BTreeSet::from(["1:hades".to_string(), "0:bottle/x.exe".to_string()]);
    let none = |_: &PlannedGame| false;
    let left = select(
        &mut seen,
        plan(vec![
            installed(1, "hades", "/g/hades.exe"),
            installed(2, "celeste", "/g/celeste.exe"),
            installed(0, "bottle/x.exe", "/b/x.exe"),
        ]),
        true,
        &none,
    );
    assert_eq!(left.games.len(), 1);
    assert_eq!(left.games[0].slug, "celeste");
    assert!(seen.contains("2:celeste"));
}

/// A game imported before syncs were recorded, whose settings the user
/// changed in Irori since: the first sync leaves it alone, and so does
/// every later one, while a game new to Irori is imported.
#[test]
fn games_already_in_irori_keep_their_changes_through_the_first_sync() {
    let in_library = |g: &PlannedGame| matches!(&g.kind, ImportKind::Windows { exe, .. } if exe == std::path::Path::new("/g/hades.exe"));
    let lutris = || {
        plan(vec![
            installed(1, "hades", "/g/hades.exe"),
            installed(2, "celeste", "/g/celeste.exe"),
        ])
    };
    let mut seen = BTreeSet::new();
    let first = select(&mut seen, lutris(), true, &in_library);
    let imported: Vec<_> = first.games.iter().map(|g| g.slug.as_str()).collect();
    assert_eq!(
        imported,
        ["celeste"],
        "the imported game isn't applied again"
    );
    assert!(seen.contains("1:hades"), "and is noted as seen");
    let again = select(&mut seen, lutris(), true, &|_| false);
    assert!(again.games.is_empty());
    // A whole import still lists every game, and notes them.
    let mut fresh = BTreeSet::new();
    assert_eq!(
        select(&mut fresh, lutris(), false, &in_library).games.len(),
        2
    );
    assert_eq!(fresh.len(), 2);
}

#[test]
fn skipped_games_are_tried_again() {
    let mut seen = BTreeSet::new();
    let left = select(&mut seen, plan(vec![game(3, "later")]), true, &|_| true);
    assert_eq!(
        left.games.len(),
        1,
        "skipped games are never counted as imported"
    );
    assert!(seen.is_empty());
}

#[test]
fn a_switch_turned_on_reads_at_once() {
    let off = LauncherImports::default();
    let lutris = LauncherImports {
        lutris: true,
        ..off
    };
    let heroic = LauncherImports {
        heroic: true,
        ..off
    };
    assert!(turned_on(off, lutris));
    assert!(turned_on(off, heroic));
    assert!(!turned_on(lutris, lutris));
    assert!(!turned_on(heroic, heroic));
    assert!(!turned_on(lutris, off));
    assert!(!off.any() && lutris.any() && heroic.any());
}

#[tokio::test]
async fn disabled_launcher_sync_parks_without_timer_until_enabled() {
    let (tx, mut rx) = tokio::sync::broadcast::channel(8);
    let state = std::sync::Arc::new(parking_lot::Mutex::new((
        LauncherImports::default(),
        LauncherPaths::default(),
    )));
    let state_reader = state.clone();

    let task = tokio::spawn(async move {
        let mut on = LauncherImports::default();
        let mut paths = LauncherPaths::default();
        let woke = wait_for_next_sync(
            &mut rx,
            || state_reader.lock().clone(),
            &mut on,
            &mut paths,
            Duration::from_millis(15),
        )
        .await;
        (woke, on)
    });

    // Wait well past the 15 ms `wait` duration; task must stay parked
    // because no timer is armed while every launcher switch is off.
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        !task.is_finished(),
        "disabled launcher_sync must not wake on an idle timer"
    );

    // Enabling a launcher wakes the parked task immediately via SettingsChanged.
    state.lock().0.lutris = true;
    let _ = tx.send(Event::SettingsChanged);
    let (woke, on) = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("woke promptly")
        .unwrap();
    assert!(woke);
    assert!(on.lutris);
}

#[tokio::test]
async fn closed_event_bus_exits_parked_launcher_sync_cleanly() {
    let (tx, mut rx) = tokio::sync::broadcast::channel(4);
    drop(tx);
    let mut on = LauncherImports::default();
    let mut paths = LauncherPaths::default();
    let keep_going = wait_for_next_sync(
        &mut rx,
        || (LauncherImports::default(), LauncherPaths::default()),
        &mut on,
        &mut paths,
        Duration::from_millis(15),
    )
    .await;
    assert!(!keep_going);
}

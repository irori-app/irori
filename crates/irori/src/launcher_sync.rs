//! Keeping other launchers' libraries in sync (`iroriLauncherImports`):
//! Lutris, Bottles and Faugus Launcher are read again at start, every
//! quarter of an hour and as soon as a switch is turned on, and only the
//! games no import or sync has seen before are imported
//! ([`crate::lutris`] applies them). A game the user took out of Irori
//! stays out, and settings changed in Irori are never overwritten. A game
//! the launcher uninstalled shows as not installed by itself, its playtime
//! kept: an added game is installed while its program is there. The
//! launchers' files are only read.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use irori_core::settings::LauncherPaths;
use irori_core::{AppSettings, Event, LauncherImports, Notice, NoticeLevel, Paths, json_store};
use irori_extras::lutris_import::{ImportKind, LutrisPlan, PlannedGame};
use irori_services::Backend;
use serde::{Deserialize, Serialize};

/// How often the launchers are read again.
const INTERVAL: Duration = Duration::from_secs(15 * 60);
/// The first read waits for the app to settle after its start.
const FIRST_READ: Duration = Duration::from_secs(30);

/// The games each launcher listed when it was last read, by launcher.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Seen {
    games: BTreeMap<String, BTreeSet<String>>,
}

/// Serializes reading and writing the file.
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn seen_path() -> std::path::PathBuf {
    Paths::get().state_dir().join("launcher-imports.json")
}

/// How a launcher's game is known between reads: its row id (Lutris) and
/// its slug (Lutris's slug, a bottle's program, Faugus's game id).
fn game_key(game: &PlannedGame) -> String {
    format!("{}:{}", game.lutris_id, game.slug)
}

/// Note the games of `plan` in `seen`, and return the plan: whole, or with
/// `only_new` only the games neither seen before nor already in Irori's
/// library (`in_library`). A game already there (imported before syncs
/// were recorded, or added by hand) is noted as seen and never imported
/// again, so what the user changed about it in Irori stays. Games skipped
/// (not installed in the launcher yet, a file missing) aren't noted, so a
/// later read imports them once they can be.
fn select(
    seen: &mut BTreeSet<String>,
    mut plan: LutrisPlan,
    only_new: bool,
    in_library: &dyn Fn(&PlannedGame) -> bool,
) -> LutrisPlan {
    let before = seen.clone();
    let countable = |g: &PlannedGame| !matches!(g.kind, ImportKind::Skipped { .. });
    seen.extend(plan.games.iter().filter(|g| countable(g)).map(game_key));
    if only_new {
        plan.games
            .retain(|g| !(before.contains(&game_key(g)) || countable(g) && in_library(g)));
    }
    plan
}

/// [`select`] against the record of `launcher` in
/// `state/launcher-imports.json`, which it updates.
pub async fn take_unseen(
    launcher: &str,
    plan: LutrisPlan,
    only_new: bool,
    in_library: &(dyn Fn(&PlannedGame) -> bool + Sync),
) -> LutrisPlan {
    let _guard = LOCK.lock().await;
    let path = seen_path();
    let mut state: Seen = irori_core::task::spawn_blocking({
        let path = path.clone();
        move || json_store::read_or_default(&path)
    })
    .await
    .unwrap_or_default();
    let seen = state.games.entry(launcher.to_string()).or_default();
    let before = seen.clone();
    let plan = select(seen, plan, only_new, in_library);
    if *seen != before {
        let result =
            irori_core::task::spawn_blocking(move || json_store::write(&path, &state)).await;
        if let Ok(Err(e)) = result {
            tracing::warn!("recording {launcher}'s games: {e:#}");
        }
    }
    plan
}

/// Wait until the next launcher sync should run, returning `false` when the
/// event bus has closed. When `!on.any()`, parks directly on `events.recv()`
/// without arming any timer.
async fn wait_for_next_sync(
    events: &mut tokio::sync::broadcast::Receiver<Event>,
    mut read_state: impl FnMut() -> (LauncherImports, LauncherPaths),
    on: &mut LauncherImports,
    paths: &mut LauncherPaths,
    wait: Duration,
) -> bool {
    if !on.any() {
        loop {
            match events.recv().await {
                Ok(Event::SettingsChanged)
                | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let (now, next_paths) = read_state();
                    *on = now;
                    *paths = next_paths;
                    if on.any() {
                        return true;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return false,
                Ok(_) => {}
            }
        }
    }

    let deadline = tokio::time::Instant::now() + wait;
    // Wake early when a switch is turned on, all switches turn off, or a custom
    // path changes.
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => return true,
            event = events.recv() => match event {
                Ok(Event::SettingsChanged)
                | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let (now, next_paths) = read_state();
                    let switched_on = turned_on(*on, now);
                    let path_changed = now.any() && next_paths != *paths;
                    *on = now;
                    *paths = next_paths;
                    if !on.any() || switched_on || path_changed {
                        return true;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return false,
                Ok(_) => {}
            },
        }
    }
}

/// Read every launcher that is switched on, now and then.
pub fn start(backend: Backend) {
    let b = backend.clone();
    backend.spawn(async move {
        let mut events = b.subscribe();
        let mut on = b.settings.app().launcher_imports;
        let mut paths = b.settings.app().launcher_paths.clone();
        let mut wait = FIRST_READ;
        loop {
            let keep_going = wait_for_next_sync(
                &mut events,
                || {
                    let app = b.settings.app();
                    (app.launcher_imports, app.launcher_paths.clone())
                },
                &mut on,
                &mut paths,
                wait,
            )
            .await;
            if !keep_going {
                return;
            }
            let app = b.settings.app();
            on = app.launcher_imports;
            paths = app.launcher_paths.clone();
            if on.any() {
                sync(&b, &app).await;
                wait = INTERVAL;
            } else {
                wait = FIRST_READ;
            }
        }
    });
}

/// Whether a launcher was switched on between `was` and `now`.
fn turned_on(was: LauncherImports, now: LauncherImports) -> bool {
    (now.heroic && !was.heroic)
        || (now.lutris && !was.lutris)
        || (now.bottles && !was.bottles)
        || (now.faugus && !was.faugus)
}

const HEROIC: &str = "Heroic";
const HEROIC_EPIC: &str = "Heroic/Epic Games";
const HEROIC_GOG: &str = "Heroic/GOG";
const HEROIC_AMAZON: &str = "Heroic/Amazon Games";
const HEROIC_ZOOM: &str = "Heroic/ZOOM Platform";

async fn sync_heroic(backend: &Backend) -> anyhow::Result<usize> {
    let custom = backend.settings.app().launcher_paths.heroic_path();
    let Some(dir) = irori_core::task::spawn_blocking(move || {
        irori_core::paths::heroic_config_dir_with(custom.as_deref())
    })
    .await?
    else {
        return Ok(0);
    };
    let _guard = LOCK.lock().await;
    let path = seen_path();
    let mut state: Seen = irori_core::task::spawn_blocking({
        let path = path.clone();
        move || json_store::read_or_default(&path)
    })
    .await?;
    let before = state.games.clone();

    let (sideloaded, sideload_seen) = irori_core::task::spawn_blocking({
        let dir = dir.clone();
        let mut seen = state.games.remove(HEROIC).unwrap_or_default();
        move || {
            let added = match irori_sideload::import_unseen_from_heroic(&dir, &mut seen) {
                Ok(n) => n,
                Err(e) => {
                    tracing::warn!("reading {HEROIC} sideloaded apps: {e:#}");
                    0
                }
            };
            (added, seen)
        }
    })
    .await?;
    state.games.insert(HEROIC.to_string(), sideload_seen);

    // Games installed with Heroic after the first import (its store installs
    // are otherwise only read by the one-time import). Each sync runs through
    // the live store's own lock so it cannot race with active Irori installs.
    let mut store_added = 0usize;
    if let Some(epic) = crate::stores::EPIC.get() {
        let seen = state.games.entry(HEROIC_EPIC.to_string()).or_default();
        match epic.main().sync_heroic_installs(&dir, seen).await {
            Ok(n) => store_added += n,
            Err(e) => tracing::warn!("reading {HEROIC_EPIC} installs: {e:#}"),
        }
    }
    if let Some(gog) = crate::stores::GOG.get() {
        let seen = state.games.entry(HEROIC_GOG.to_string()).or_default();
        match gog.main().sync_heroic_installs(&dir, seen).await {
            Ok(n) => store_added += n,
            Err(e) => tracing::warn!("reading {HEROIC_GOG} installs: {e:#}"),
        }
    }
    if let Some(amazon) = crate::stores::AMAZON.get() {
        let seen = state.games.entry(HEROIC_AMAZON.to_string()).or_default();
        match amazon.main().sync_heroic_installs(&dir, seen).await {
            Ok(n) => store_added += n,
            Err(e) => tracing::warn!("reading {HEROIC_AMAZON} installs: {e:#}"),
        }
    }
    if let Some(zoom) = crate::stores::ZOOM.get() {
        let seen = state.games.entry(HEROIC_ZOOM.to_string()).or_default();
        match zoom.main().sync_heroic_installs(&dir, seen).await {
            Ok(n) => store_added += n,
            Err(e) => tracing::warn!("reading {HEROIC_ZOOM} installs: {e:#}"),
        }
    }

    if state.games != before {
        let result =
            irori_core::task::spawn_blocking(move || json_store::write(&path, &state)).await;
        if let Ok(Err(e)) = result {
            tracing::warn!("recording {HEROIC}'s games: {e:#}");
        }
    }
    if sideloaded > 0
        && let Some(sideload) = crate::stores::SIDELOAD.get()
    {
        use irori_core::Store as _;
        let _ = sideload.refresh(false).await;
        backend
            .bus
            .emit(Event::LibraryChanged(irori_core::Runner::Sideload));
    }
    Ok(sideloaded + store_added)
}

async fn sync(backend: &Backend, app: &AppSettings) {
    use crate::stores::{EMULATION, SIDELOAD};
    let on = app.launcher_imports;
    if on.heroic {
        match sync_heroic(backend).await {
            Ok(added) if added > 0 => {
                let count = added.to_string();
                backend.bus.notice(
                    Notice::new(NoticeLevel::Info, format!("New games from {HEROIC}"))
                        .message(format!("Added to the library: {count}"))
                        .keys(
                            "shell.notice.launcher_sync_added",
                            Some("shell.notice.launcher_sync_added_message"),
                            &[("launcher", HEROIC), ("count", &count)],
                        ),
                );
            }
            Ok(_) => {}
            Err(e) => tracing::debug!("reading {HEROIC} again: {e:#}"),
        }
    }
    let runs = [
        (on.lutris, crate::lutris::LUTRIS),
        (on.bottles, crate::lutris::BOTTLES),
        (on.faugus, crate::lutris::FAUGUS),
    ];
    for (enabled, launcher) in runs {
        if !enabled {
            continue;
        }
        let sideload = SIDELOAD.get().cloned();
        let result = match launcher {
            crate::lutris::LUTRIS => {
                crate::lutris::import_lutris(backend, sideload, EMULATION.get().cloned(), true)
                    .await
            }
            crate::lutris::BOTTLES => {
                crate::lutris::import_bottles_with(backend, sideload, true).await
            }
            _ => crate::lutris::import_faugus_with(backend, sideload, true).await,
        };
        match result {
            Ok(summary) if summary.imported > 0 => {
                let count = summary.imported.to_string();
                backend.bus.notice(
                    Notice::new(NoticeLevel::Info, format!("New games from {launcher}"))
                        .message(format!("Added to the library: {count}"))
                        .keys(
                            "shell.notice.launcher_sync_added",
                            Some("shell.notice.launcher_sync_added_message"),
                            &[("launcher", launcher), ("count", &count)],
                        ),
                );
            }
            Ok(_) => {}
            // The launcher may be gone; the next read tries again.
            Err(e) => tracing::debug!("reading {launcher} again: {e:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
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
}

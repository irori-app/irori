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

use irori_core::{Event, Notice, NoticeLevel, Paths};
use irori_core_io::json_store;
use irori_extras::lutris_import::{ImportKind, LutrisPlan, PlannedGame};
use irori_services::Backend;
use irori_settings_schema::{AppSettings, LauncherImports, settings::LauncherPaths};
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

async fn load_seen(path: &std::path::Path) -> Seen {
    let path = path.to_path_buf();
    irori_core::task::spawn_blocking(move || json_store::read_or_default(&path))
        .await
        .unwrap_or_default()
}

async fn save_seen(path: std::path::PathBuf, state: Seen, launcher: &str) {
    if let Ok(Err(e)) =
        irori_core::task::spawn_blocking(move || json_store::write(&path, &state)).await
    {
        tracing::warn!("recording {launcher}'s games: {e:#}");
    }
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
    let mut state = load_seen(&path).await;
    let seen = state.games.entry(launcher.to_string()).or_default();
    let before = seen.clone();
    let plan = select(seen, plan, only_new, in_library);
    if *seen != before {
        save_seen(path, state, launcher).await;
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
#[cfg(feature = "store-epic")]
const HEROIC_EPIC: &str = "Heroic/Epic Games";
#[cfg(feature = "store-gog")]
const HEROIC_GOG: &str = "Heroic/GOG";
#[cfg(feature = "store-amazon")]
const HEROIC_AMAZON: &str = "Heroic/Amazon Games";
#[cfg(feature = "store-zoom")]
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
    let mut state = load_seen(&path).await;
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

    // Sync Heroic store installs through each store's own lock so active installs don't race.
    #[cfg(any(
        feature = "store-epic",
        feature = "store-gog",
        feature = "store-amazon",
        feature = "store-zoom"
    ))]
    let mut store_added = 0usize;
    #[cfg(not(any(
        feature = "store-epic",
        feature = "store-gog",
        feature = "store-amazon",
        feature = "store-zoom"
    )))]
    let store_added = 0usize;
    #[cfg(any(
        feature = "store-epic",
        feature = "store-gog",
        feature = "store-amazon",
        feature = "store-zoom"
    ))]
    let mut tally = |label: &str, res: anyhow::Result<usize>| match res {
        Ok(n) => store_added += n,
        Err(e) => tracing::warn!("reading {label} installs: {e:#}"),
    };
    #[cfg(feature = "store-epic")]
    if let Some(s) = crate::stores::EPIC.get() {
        let seen = state.games.entry(HEROIC_EPIC.to_string()).or_default();
        tally(HEROIC_EPIC, s.main().sync_heroic_installs(&dir, seen).await);
    }
    #[cfg(feature = "store-gog")]
    if let Some(s) = crate::stores::GOG.get() {
        let seen = state.games.entry(HEROIC_GOG.to_string()).or_default();
        tally(HEROIC_GOG, s.main().sync_heroic_installs(&dir, seen).await);
    }
    #[cfg(feature = "store-amazon")]
    if let Some(s) = crate::stores::AMAZON.get() {
        let seen = state.games.entry(HEROIC_AMAZON.to_string()).or_default();
        tally(
            HEROIC_AMAZON,
            s.main().sync_heroic_installs(&dir, seen).await,
        );
    }
    #[cfg(feature = "store-zoom")]
    if let Some(s) = crate::stores::ZOOM.get() {
        let seen = state.games.entry(HEROIC_ZOOM.to_string()).or_default();
        tally(HEROIC_ZOOM, s.main().sync_heroic_installs(&dir, seen).await);
    }

    if state.games != before {
        save_seen(path, state, HEROIC).await;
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

fn notify_added(backend: &Backend, launcher: &str, added: usize) {
    if added == 0 {
        return;
    }
    let count = added.to_string();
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

async fn sync(backend: &Backend, app: &AppSettings) {
    #[cfg(feature = "store-emulation")]
    use crate::stores::EMULATION;
    use crate::stores::SIDELOAD;
    let on = app.launcher_imports;
    if on.heroic {
        match sync_heroic(backend).await {
            Ok(added) => notify_added(backend, HEROIC, added),
            Err(e) => tracing::debug!("reading {HEROIC} again: {e:#}"),
        }
    }
    for (enabled, launcher) in [
        (on.lutris, crate::lutris::LUTRIS),
        (on.bottles, crate::lutris::BOTTLES),
        (on.faugus, crate::lutris::FAUGUS),
    ] {
        if !enabled {
            continue;
        }
        let sideload = SIDELOAD.get().cloned();
        let result = match launcher {
            crate::lutris::LUTRIS => {
                #[cfg(feature = "store-emulation")]
                let emu = EMULATION.get().cloned();
                #[cfg(not(feature = "store-emulation"))]
                let emu = None;
                crate::lutris::import_lutris(backend, sideload, emu, true).await
            }
            crate::lutris::BOTTLES => {
                crate::lutris::import_bottles_with(backend, sideload, true).await
            }
            _ => crate::lutris::import_faugus_with(backend, sideload, true).await,
        };
        match result {
            Ok(summary) => notify_added(backend, launcher, summary.imported),
            // The launcher may be gone; the next read tries again.
            Err(e) => tracing::debug!("reading {launcher} again: {e:#}"),
        }
    }
}

#[cfg(test)]
#[path = "launcher_sync_tests.rs"]
mod tests;

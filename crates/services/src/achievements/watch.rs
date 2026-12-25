//! Live session achievement watching, local file-watch setup, and post-session
//! unlock announcements.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use irori_core::util::parse_rfc3339;
use irori_core::{Achievement, AchievementSignal, Event, GameId, Runner};

use super::{GameAchievements, LIVE_PER_GAME, new_unlocks, unlock_notice};
use crate::Backend;

/// How often achievements are read while playing: game files (local),
/// Xbox Live (fast live-toast cadence with failure backoff, matching Nexus
/// Launcher), and other store APIs (one request per game, kept polite).
pub(super) const LIVE_FILES: Duration = Duration::from_secs(60);
pub(super) const LIVE_STORE: Duration = Duration::from_secs(3 * 60);
pub(super) const LIVE_XBOX_OK: Duration = Duration::from_secs(22);
pub(super) const LIVE_XBOX_RETRY: Duration = Duration::from_secs(50);
/// How long after a store's signal it is asked, so its writes settle.
const SETTLE: Duration = Duration::from_secs(2);

/// Maximum ancestor levels climbed when a watched file or directory has not
/// been created on disk yet (keeps watches scoped inside the port's root).
const MAX_WATCH_ANCESTOR_DEPTH: usize = 3;

/// Where a game's achievements were read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Files,
    Store,
}

/// Outcome of one live achievement check so the poll loop can back off on
/// transient store errors without stopping the watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckOutcome {
    NoAchievements,
    Ok(Source),
    Failed(Source),
}

/// How [`Backend::check_unlocks`] tells of new unlocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Announce {
    /// Not at all: the answer is what later ones are compared with.
    Quietly,
    /// To the UI, which shows them over the running game.
    OverGame,
    /// As a notice (after the session).
    Notice,
}

impl Backend {
    /// Whether `id` can supply achievements from local files without network
    /// access (ReXGlue recompilations, local emulator trophies, or Steam-API
    /// emulator files).
    pub(crate) async fn has_local_achievements(&self, id: &GameId) -> bool {
        if id.runner == Runner::Recomp {
            return true;
        }
        if self.settings.app().file_achievements && crate::file_achievements::applies_to(id.runner)
        {
            return true;
        }
        match self.store(id.runner) {
            Some(store) => matches!(
                store.achievement_signal(&id.app_name).await,
                AchievementSignal::Files(_)
            ),
            None => false,
        }
    }

    /// After a session: ask again (unlocks happen while playing) and, when
    /// the setting is on, announce what the session unlocked.
    pub(crate) async fn after_session_achievements(&self, id: &GameId, title: &str) {
        // The game is gone: nothing is shown over it any more.
        self.achievement_store.live.lock().remove(&id.key());
        self.check_unlocks(id, title, Announce::Notice, false).await;
    }

    /// Spawn the per-session live achievement watcher when notices are on or
    /// the game tracks achievements in local files.
    pub(crate) async fn spawn_live_achievements(
        &self,
        id: &GameId,
        title: &str,
        notices_enabled: bool,
    ) -> Option<tokio_util::sync::CancellationToken> {
        if !notices_enabled && !self.has_local_achievements(id).await {
            return None;
        }
        let stop = tokio_util::sync::CancellationToken::new();
        let (b, id, title, until) = (self.clone(), id.clone(), title.to_owned(), stop.clone());
        self.spawn(async move { b.watch_achievements_while_playing(id, title, until).await });
        Some(stop)
    }

    /// While a game runs: follow store signals or local file changes so unlocks
    /// appear without restarting Irori, and announce them over the game when
    /// `iroriAchievementNotices` is on.
    pub(crate) async fn watch_achievements_while_playing(
        &self,
        id: GameId,
        title: String,
        stop: tokio_util::sync::CancellationToken,
    ) {
        self.watch_achievements_with_settle(id, title, stop, SETTLE)
            .await;
    }

    pub(super) async fn watch_achievements_with_settle(
        &self,
        id: GameId,
        title: String,
        stop: tokio_util::sync::CancellationToken,
        settle: Duration,
    ) {
        let store_signal = match self.store(id.runner) {
            Some(store) => store.achievement_signal(&id.app_name).await,
            None => AchievementSignal::None,
        };
        let is_file_signal = matches!(store_signal, AchievementSignal::Files(_));
        let local_only = is_file_signal
            || id.runner == Runner::Recomp
            || (self.settings.app().file_achievements
                && crate::file_achievements::applies_to(id.runner));

        // Once at the start, so the first unlock is told from older ones.
        let mut last_failed = false;
        let mut had_initial_baseline = false;
        let source = loop {
            if local_only || self.is_online() {
                match self
                    .check_unlocks(&id, &title, Announce::Quietly, false)
                    .await
                {
                    CheckOutcome::NoAchievements => {
                        if is_file_signal {
                            had_initial_baseline = true;
                            break Source::Store;
                        }
                        return;
                    }
                    CheckOutcome::Ok(source) => {
                        had_initial_baseline = true;
                        break source;
                    }
                    CheckOutcome::Failed(source) => {
                        last_failed = true;
                        break source;
                    }
                }
            }
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(live_poll_interval(id.runner, Source::Store, false)) => {}
            }
        };
        let signal = match source {
            Source::Files => AchievementSignal::None,
            Source::Store => store_signal,
        };
        let (tx, mut signals) = tokio::sync::mpsc::channel::<()>(8);
        let mut poll_enabled = true;
        let _watcher = match &signal {
            AchievementSignal::None => None,
            AchievementSignal::Events => {
                self.forward_signals(id.clone(), tx.clone(), stop.clone());
                poll_enabled = false;
                None
            }
            AchievementSignal::Files(files) => {
                let watcher = watch_files(files, tx.clone());
                if watcher.is_some() {
                    poll_enabled = false;
                }
                watcher
            }
        };
        drop(tx);
        tracing::debug!(
            "following {id}'s achievements: {}",
            match (&signal, poll_enabled) {
                (_, true) => "asking now and then",
                (AchievementSignal::Events, false) => "the store's reports",
                _ => "the store's files",
            }
        );
        loop {
            let wait = live_poll_interval(id.runner, source, last_failed);
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(wait), if poll_enabled => {}
                Some(()) = signals.recv() => {
                    // A store writes its file or reports several times in a
                    // row: ask once they settle.
                    tokio::time::sleep(settle).await;
                    while signals.try_recv().is_ok() {}
                }
            }
            let notices_on = self.settings.app().achievement_notices;
            if !is_file_signal && !notices_on {
                continue;
            }
            if !local_only && !self.is_online() {
                continue;
            }
            match self
                .check_unlocks(&id, &title, Announce::OverGame, had_initial_baseline)
                .await
            {
                CheckOutcome::NoAchievements if !is_file_signal => {
                    // The answers stopped having achievements: stop asking.
                    return;
                }
                CheckOutcome::NoAchievements => {}
                CheckOutcome::Ok(_) => {
                    last_failed = false;
                    had_initial_baseline = true;
                }
                CheckOutcome::Failed(_) => last_failed = true,
            }
        }
    }

    /// Pass the store's [`Event::AchievementSignal`]s for `id` to `tx`
    /// until `stop`.
    fn forward_signals(
        &self,
        id: GameId,
        tx: tokio::sync::mpsc::Sender<()>,
        stop: tokio_util::sync::CancellationToken,
    ) {
        let mut events = self.bus.subscribe();
        self.spawn(async move {
            loop {
                let event = tokio::select! {
                    _ = stop.cancelled() => return,
                    event = events.recv() => event,
                };
                match event {
                    Ok(Event::AchievementSignal(game)) if game == id => {
                        trigger_signal(&tx);
                    }
                    Ok(_) => {}
                    // The missed events may have held one: ask anyway.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        trigger_signal(&tx);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }

    /// Ask for `id`'s achievements past every cache, record them and announce
    /// unlocks new since the last answer as `announce` says.
    async fn check_unlocks(
        &self,
        id: &GameId,
        title: &str,
        announce: Announce,
        assume_empty_baseline: bool,
    ) -> CheckOutcome {
        let known = self
            .achievement_store
            .current()
            .await
            .games
            .get(&id.key())
            .cloned();
        let language = self.settings.app().ui_language.clone();
        // Game files are read afresh every time; a store is asked past its cache.
        let (answer, source) = match self.file_achievements(id, &language).await {
            Some(answer) => (answer, Source::Files),
            None => {
                let Some(store) = self.store(id.runner) else {
                    return CheckOutcome::NoAchievements;
                };
                store.forget_achievements(&id.app_name).await;
                (
                    store.achievements(&id.app_name, &language).await,
                    Source::Store,
                )
            }
        };
        let list = match answer {
            Ok(list) => list,
            Err(e) => {
                tracing::debug!("achievements of {id}: {e:#}");
                // A failed request isn't "no achievements": keep watching with backoff.
                return CheckOutcome::Failed(source);
            }
        };
        if list.is_empty() {
            return CheckOutcome::NoAchievements;
        }
        let before = self.achievement_store.record(id.key(), &list).await;
        if announce == Announce::Quietly {
            return CheckOutcome::Ok(source);
        }
        let notices_on = self.settings.app().achievement_notices;
        if announce == Announce::Notice && !notices_on {
            return CheckOutcome::Ok(source);
        }
        // Without an earlier answer every unlock would look new, unless the
        // session explicitly started with an empty baseline.
        let before = match known.or(before) {
            Some(prev) => prev,
            None if assume_empty_baseline => GameAchievements::default(),
            None => return CheckOutcome::Ok(source),
        };
        let fresh = new_unlocks(&before, &list);
        if fresh.is_empty() {
            return CheckOutcome::Ok(source);
        }
        if announce == Announce::OverGame {
            if notices_on {
                let mut waiting = self.achievement_store.live.lock();
                let queue = waiting.entry(id.key()).or_default();
                queue.extend(oldest_first(&fresh).into_iter().cloned());
                let over = queue.len().saturating_sub(LIVE_PER_GAME);
                queue.drain(..over);
            }
            self.bus.emit(Event::AchievementsUnlocked(id.clone()));
        } else if let Some(notice) = unlock_notice(id, title, &fresh) {
            self.bus.notice(notice);
        }
        CheckOutcome::Ok(source)
    }
}

/// `fresh` in the order they were unlocked (undated ones last).
pub(super) fn oldest_first<'a>(fresh: &[&'a Achievement]) -> Vec<&'a Achievement> {
    let mut out = fresh.to_vec();
    irori_core::util::sort_by_key(&mut out, |a| {
        a.unlock_time().and_then(parse_rfc3339).unwrap_or(i64::MAX)
    });
    out
}

/// Watch files or directories in `files` and send to `tx` when any target is
/// created or written. Supports watching directories that do not exist yet via
/// their nearest existing ancestor (bounded by [`MAX_WATCH_ANCESTOR_DEPTH`]).
fn watch_files(
    files: &[PathBuf],
    tx: tokio::sync::mpsc::Sender<()>,
) -> Option<irori_core::fs_watch::WatchGuard> {
    use irori_core::fs_watch::{self, RecursiveMode};

    let mut exact_names: HashSet<OsString> = HashSet::new();
    let mut watched_dir_names: HashSet<String> = HashSet::new();
    let mut watch_specs: BTreeMap<PathBuf, RecursiveMode> = BTreeMap::new();

    for path in files {
        let is_dir_target = path.is_dir() || path.extension().is_none();
        if is_dir_target {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                watched_dir_names.insert(name.to_ascii_lowercase());
            }
            if path.is_dir() {
                insert_watch(&mut watch_specs, path.clone(), RecursiveMode::NonRecursive);
            } else if let Some(ancestor) = find_existing_ancestor(path, MAX_WATCH_ANCESTOR_DEPTH) {
                insert_watch(&mut watch_specs, ancestor, RecursiveMode::Recursive);
            }
        } else {
            if let Some(name) = path.file_name() {
                exact_names.insert(name.to_os_string());
            }
            if let Some(parent) = path.parent()
                && parent.is_dir()
            {
                insert_watch(
                    &mut watch_specs,
                    parent.to_path_buf(),
                    RecursiveMode::NonRecursive,
                );
            } else if let Some(ancestor) = find_existing_ancestor(path, MAX_WATCH_ANCESTOR_DEPTH) {
                insert_watch(&mut watch_specs, ancestor, RecursiveMode::Recursive);
            }
        }
    }

    if watch_specs.is_empty() {
        return None;
    }

    let mut watcher = fs_watch::subscribe(move |event| {
        if event.kind.is_access() {
            return;
        }
        let matched = event.paths.iter().any(|p| {
            p.file_name().is_some_and(|n| exact_names.contains(n))
                || (!watched_dir_names.is_empty()
                    && matches_watched_dir_event(p, &watched_dir_names))
        });
        if matched {
            trigger_signal(&tx);
        }
    })
    .ok()?;

    let mut watched = false;
    for (dir, mode) in watch_specs {
        match watcher.watch(&dir, mode) {
            Ok(()) => watched = true,
            Err(e) => tracing::debug!("watching {}: {e}", dir.display()),
        }
    }
    watched.then_some(watcher)
}

fn trigger_signal(tx: &tokio::sync::mpsc::Sender<()>) {
    if let Err(err) = tx.try_send(()) {
        tracing::trace!("achievement watch signal dropped: {err}");
    }
}

fn insert_watch(
    specs: &mut BTreeMap<PathBuf, irori_core::fs_watch::RecursiveMode>,
    dir: PathBuf,
    mode: irori_core::fs_watch::RecursiveMode,
) {
    use irori_core::fs_watch::RecursiveMode;
    specs
        .entry(dir)
        .and_modify(|existing| {
            if mode == RecursiveMode::Recursive {
                *existing = RecursiveMode::Recursive;
            }
        })
        .or_insert(mode);
}

fn find_existing_ancestor(path: &Path, max_depth: usize) -> Option<PathBuf> {
    let mut cur = path.parent();
    for _ in 0..max_depth {
        let dir = cur?;
        dir.parent()?;
        if dir.is_dir() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

fn matches_watched_dir_event(path: &Path, dir_names: &HashSet<String>) -> bool {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && dir_names.contains(&name.to_ascii_lowercase())
    {
        return true;
    }
    if let Some(parent_name) = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        && dir_names.contains(&parent_name.to_ascii_lowercase())
    {
        return true;
    }
    false
}

pub(super) fn live_poll_interval(runner: Runner, source: Source, last_failed: bool) -> Duration {
    if source == Source::Files {
        return LIVE_FILES;
    }
    match runner {
        Runner::Xbox => {
            if last_failed {
                LIVE_XBOX_RETRY
            } else {
                LIVE_XBOX_OK
            }
        }
        _ => LIVE_STORE,
    }
}

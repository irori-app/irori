//! Live session achievement watching, non-recursive local file-watch setup
//! with intermediate-directory re-arming, and post-session unlock refresh.

use std::time::Duration;

use irori_core::task::TaskHandle;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::file_achievements::{Answer, discover::GameFiles};
use irori_core::{Achievement, AchievementSignal, Event, GameId, Runner, util::parse_rfc3339};
use irori_file_achievements::watch::{Read, Session};

use super::{GameAchievements, LIVE_PER_GAME, new_unlocks, unlock_notice};
use crate::Backend;

/// How often achievements are read while playing: game files (local fallback),
/// Xbox Live, standalone Aurelia (without the Steam client), Epic Games (with
/// exponential backoff on errors), and other store APIs.
pub(super) const LIVE_FILES: Duration = Duration::from_secs(60);
pub(super) const LIVE_STORE: Duration = Duration::from_secs(60);
pub(super) const LIVE_EPIC_OK: Duration = Duration::from_secs(30);
pub(super) const LIVE_EPIC_MAX: Duration = Duration::from_secs(300);
pub(super) const LIVE_STEAM_AURELIA_OK: Duration = Duration::from_secs(25);
pub(super) const LIVE_STEAM_AURELIA_RETRY: Duration = Duration::from_secs(60);
pub(super) const LIVE_XBOX_OK: Duration = Duration::from_secs(22);
pub(super) const LIVE_XBOX_RETRY: Duration = Duration::from_secs(50);
/// How long after a store's signal it is asked, so its writes settle.
const SETTLE: Duration = Duration::from_secs(2);

const RETRY: Duration = Duration::from_millis(350);

/// Cancellation and joining belong together. Dropping an in-flight launch
/// also cancels its task even if normal teardown could not run.
pub(crate) struct LiveAchievements {
    stop: CancellationToken,
    task: TaskHandle<()>,
}

impl LiveAchievements {
    pub(crate) async fn stop(mut self) {
        self.stop.cancel();
        if let Err(e) = (&mut self.task).await {
            tracing::warn!("stopping achievement watch: {e}");
        }
    }
}

impl Drop for LiveAchievements {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// Where a game's achievements were read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Files,
    Store,
}

/// How the watcher tells of new unlocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Announce {
    /// Not at all: the answer is what later ones are compared with.
    Quietly,
    /// To the UI, which shows them over the running game unless suppressed by a
    /// native store/emulator overlay.
    OverGame { native_overlay: bool },
    /// As a notice (after the session) plus a UI refresh event.
    Notice { compare: bool },
}

impl Backend {
    /// Whether `id` can supply achievements from local files without network
    /// access (ReXGlue recompilations, local emulator trophies, or Steam-API
    /// emulator files).
    pub(crate) async fn has_local_achievements(&self, id: &GameId) -> bool {
        if self.settings.app().file_achievements
            && crate::file_achievements::applies_to(id.runner.clone())
        {
            return true;
        }
        self.has_store_files(id).await
    }

    async fn has_store_files(&self, id: &GameId) -> bool {
        if id.runner == Runner::Recomp {
            return true;
        }
        match self.store(&id.runner) {
            Some(store) => matches!(
                store.achievement_signal(&id.app_name).await,
                AchievementSignal::Files(_)
            ),
            None => false,
        }
    }

    /// After a session: ask again (unlocks happen while playing), emit a UI
    /// refresh event when new unlocks arrive, and announce them when notices
    /// are enabled.
    pub(crate) async fn after_session_achievements(&self, id: &GameId, title: &str) {
        if self.is_running(id) {
            return;
        }
        self.achievement_store.live.lock().remove(&id.key());
        let language = self.settings.app().ui_language.clone();
        let (answer, local) = match self.file_achievements(id, &language).await {
            Some(answer) => (answer, true),
            None => {
                let local = self.has_store_files(id).await;
                if !local && !self.is_online() {
                    return;
                }
                (self.store_answer(id, &language).await, local)
            }
        };
        if self.is_running(id) {
            return;
        }
        match answer {
            Ok(answer) => {
                let previous = self.achievement_store.current().await;
                let empty = local
                    && previous
                        .games
                        .get(&id.key())
                        .is_none_or(|game| game.identity.is_none() && answer.identity.is_some());
                // An identity change during save sync establishes a baseline,
                // even if a different session had previously used that profile.
                let compare = empty
                    || previous
                        .games
                        .get(&id.key())
                        .is_some_and(|game| game.identity == answer.identity);
                self.publish_unlocks(
                    id,
                    title,
                    &language,
                    &answer,
                    Announce::Notice { compare },
                    empty,
                )
                .await;
            }
            Err(e) => tracing::debug!("final achievements of {id}: {e:#}"),
        }
    }

    async fn store_answer(&self, id: &GameId, language: &str) -> anyhow::Result<Answer> {
        let Some(store) = self.store(&id.runner) else {
            return Ok(Vec::new().into());
        };
        store.forget_achievements(&id.app_name).await;
        store
            .achievements(&id.app_name, language)
            .await
            .map(Into::into)
    }

    /// Spawn the per-session live achievement watcher when notices are on or
    /// the game tracks achievements in local files.
    pub(crate) async fn spawn_live_achievements(
        &self,
        id: &GameId,
        title: &str,
        notices_enabled: bool,
    ) -> Option<LiveAchievements> {
        if !notices_enabled && !self.has_local_achievements(id).await {
            return None;
        }
        let stop = tokio_util::sync::CancellationToken::new();
        let (b, id, title, until) = (self.clone(), id.clone(), title.to_owned(), stop.clone());
        let task =
            self.spawn(async move { b.watch_achievements_while_playing(id, title, until).await });
        Some(LiveAchievements { stop, task })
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
        let mut events = self.subscribe();
        while !stop.is_cancelled() {
            let mut live = Live {
                backend: self,
                id: &id,
                title: &title,
                language: self.settings.app().ui_language.clone(),
                request: self.file_game(&id),
                signal: AchievementSignal::None,
                store_baseline: false,
                store_fail_streak: 0,
                local_baseline: false,
                local_identity: None,
            };
            let local = tokio::select! {
                _ = stop.cancelled() => return,
                local = self.open_file_session(&id, &live.language) => local,
            };
            let restart = live.run(local, &mut events, &stop, settle).await;
            self.achievement_store.clear_session(&id);
            if !restart {
                return;
            }
            if self.file_game(&id).is_none() {
                self.bus.emit(Event::AchievementProgressChanged(id.clone()));
            }
        }
    }

    /// Publish the shared answer before notifying any view. The index
    /// supplies the comparison under its write lock, so two queued writes
    /// of the same unlock cannot both announce it.
    async fn publish_unlocks(
        &self,
        id: &GameId,
        title: &str,
        language: &str,
        answer: &Answer,
        announce: Announce,
        assume_empty: bool,
    ) {
        let list = &answer.list;
        let before = if list.is_empty() && answer.identity.is_none() {
            None
        } else {
            self.achievement_store.record_answer(id.key(), answer).await
        };
        let changed = if matches!(announce, Announce::Notice { .. }) {
            self.achievement_store.publish_final(id, language, answer)
        } else {
            self.achievement_store.publish_session(id, language, answer)
        };
        let before = before.or_else(|| assume_empty.then(GameAchievements::default));
        let fresh = match before {
            Some(previous)
                if matches!(
                    announce,
                    Announce::OverGame { .. } | Announce::Notice { compare: true }
                ) =>
            {
                new_unlocks(&previous, list)
            }
            _ => Vec::new(),
        };
        if fresh.is_empty() {
            if changed {
                self.bus.emit(Event::AchievementProgressChanged(id.clone()));
            }
            return;
        }
        let app = self.settings.app();
        let notices_on = app.achievement_notices;
        if let Announce::OverGame { native_overlay } = announce {
            if notices_on && (app.achievement_toast.over_native_overlays || !native_overlay) {
                let mut waiting = self.achievement_store.live.lock();
                let queue = waiting.entry(id.key()).or_default();
                queue.extend(oldest_first(&fresh).into_iter().cloned());
                let over = queue.len().saturating_sub(LIVE_PER_GAME);
                queue.drain(..over);
            }
            self.bus.emit(Event::AchievementsUnlocked(id.clone()));
        } else {
            self.bus.emit(Event::AchievementsUnlocked(id.clone()));
            if notices_on && let Some(notice) = unlock_notice(id, title, &fresh) {
                self.bus.notice(notice);
            }
        }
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

pub(super) fn live_poll_interval(runner: Runner, source: Source, fail_streak: u32) -> Duration {
    if source == Source::Files {
        return LIVE_FILES;
    }
    match runner {
        Runner::Xbox => {
            if fail_streak > 0 {
                LIVE_XBOX_RETRY
            } else {
                LIVE_XBOX_OK
            }
        }
        Runner::Steam => {
            if fail_streak > 0 {
                LIVE_STEAM_AURELIA_RETRY
            } else {
                LIVE_STEAM_AURELIA_OK
            }
        }
        Runner::Legendary => {
            let mult = 1u64 << fail_streak.min(4);
            Duration::from_secs(
                LIVE_EPIC_OK
                    .as_secs()
                    .saturating_mul(mult)
                    .min(LIVE_EPIC_MAX.as_secs()),
            )
        }
        _ => LIVE_STORE,
    }
}

/// Whether the game's store client or emulator already renders its own native
/// unlock toast on screen, so Irori skips showing a duplicate popup by default.
pub(super) fn has_native_unlock_overlay(
    runner: &Runner,
    signal: &AchievementSignal,
    suppress_ra_osd: bool,
    is_windows: bool,
) -> bool {
    match runner {
        // Official Steam client writes `UserGameStats_*.bin` and drives Steam Overlay;
        // standalone Aurelia sessions use `AchievementSignal::None`.
        Runner::Steam => matches!(signal, AchievementSignal::Files(_)),
        // Windows Xbox Game Bar shows native Xbox achievement popups.
        Runner::Xbox | Runner::Launchers => is_windows,
        Runner::Emulation => match signal {
            // RPCS3 and shadPS4 draw native PS3/PS4 trophy popups; Xenia `.gpd` does not.
            AchievementSignal::Files(paths) => paths.iter().any(|p| {
                let lower = p.to_string_lossy().to_ascii_lowercase();
                !lower.ends_with(".gpd")
                    && (lower.contains("tropusr")
                        || lower.contains("trophy")
                        || lower.contains("rpcs3")
                        || lower.contains("shadps4"))
            }),
            // Online RetroAchievements: emulators draw their own OSD unless suppressed.
            AchievementSignal::None => !suppress_ra_osd,
            AchievementSignal::Events => false,
        },
        _ => false,
    }
}

struct Live<'a> {
    backend: &'a Backend,
    id: &'a GameId,
    title: &'a str,
    language: String,
    request: Option<GameFiles>,
    signal: AchievementSignal,
    store_baseline: bool,
    store_fail_streak: u32,
    local_baseline: bool,
    local_identity: Option<String>,
}

impl Live<'_> {
    fn store_local(&self) -> bool {
        matches!(self.signal, AchievementSignal::Files(_)) || self.id.runner == Runner::Recomp
    }

    async fn read_store(&mut self, stop: &CancellationToken) {
        if !self.store_local() && !self.backend.is_online() {
            return;
        }
        let answer = tokio::select! {
            _ = stop.cancelled() => return,
            answer = self.backend.store_answer(self.id, &self.language) => answer,
        };
        if answer.is_err() {
            self.store_fail_streak = self.store_fail_streak.saturating_add(1);
        } else {
            self.store_fail_streak = 0;
        }
        match answer {
            Ok(answer) => {
                let announce = if self.store_baseline {
                    let native_overlay = has_native_unlock_overlay(
                        &self.id.runner,
                        &self.signal,
                        self.backend.settings.app().suppress_emulator_ra_osd,
                        cfg!(windows),
                    );
                    Announce::OverGame { native_overlay }
                } else {
                    Announce::Quietly
                };
                self.backend
                    .publish_unlocks(
                        self.id,
                        self.title,
                        &self.language,
                        &answer,
                        announce,
                        self.store_baseline,
                    )
                    .await;
                self.store_baseline = self.store_local() || !answer.list.is_empty();
            }
            Err(e) => tracing::debug!("achievements of {}: {e:#}", self.id),
        }
    }

    async fn publish_local(&mut self, answer: Answer, waiting_for_save: bool) {
        let same = self.local_identity.is_none() || self.local_identity == answer.identity;
        let announce = if self.local_baseline && same {
            Announce::OverGame {
                native_overlay: false,
            }
        } else {
            Announce::Quietly
        };
        self.backend
            .publish_unlocks(
                self.id,
                self.title,
                &self.language,
                &answer,
                announce,
                self.local_baseline && same,
            )
            .await;
        // A manual AppID or definitions can exist before any profile. The
        // first confirmed save establishes the profile, not a profile switch.
        self.local_identity = if waiting_for_save {
            None
        } else {
            answer.identity
        };
        self.local_baseline = true;
    }

    /// Update the live answer or resume following the store after a genuine
    /// source change. A failed file retains its last parse. Valid updates
    /// from other files of the same identity may still reach views.
    async fn refresh_local(
        &mut self,
        session: &mut Session,
        previous_app: Option<u32>,
        stop: &CancellationToken,
    ) -> bool {
        let Some(files) = &mut session.local else {
            return false;
        };
        if Some(files.app_id()) != previous_app {
            self.local_baseline = files.awaiting_first_save();
            self.local_identity = None;
        }
        tokio::select! {
            _ = stop.cancelled() => return false,
            _ = self.backend.refresh_schema(files, &self.language) => {}
        }
        match files.answer() {
            Some(answer) if !files.transient_error() || answer.identity == self.local_identity => {
                session.claimed = true;
                self.publish_local(answer, files.awaiting_first_save())
                    .await;
            }
            None if session.claimed && !files.transient_error() && !files.truncated() => {
                session.claimed = false;
                self.store_baseline = false;
                self.local_identity = None;
                self.local_baseline = files.awaiting_first_save();
                self.backend.achievement_store.clear_session(self.id);
                self.backend
                    .bus
                    .emit(Event::AchievementProgressChanged(self.id.clone()));
                return true;
            }
            _ => {}
        }
        false
    }

    /// Restart only when the game's roots or its source selection changed.
    /// The event receiver is acquired before opening the session so no
    /// preference or store signal can fall into the registration gap.
    async fn run(
        &mut self,
        local: Option<crate::file_achievements::FileSession>,
        events: &mut tokio::sync::broadcast::Receiver<Event>,
        stop: &CancellationToken,
        settle: Duration,
    ) -> bool {
        let b = self.backend;
        if let Some(store) = b.store(&self.id.runner) {
            self.signal = store.achievement_signal(&self.id.app_name).await;
        }
        if local.is_none() && !self.store_local() && !b.settings.app().achievement_notices {
            return false;
        }
        let mut interest = b.achievement_store.interest_changes();
        let mut claimed = false;
        if let Some(files) = &local {
            if !files.transient_error() {
                if let Some(answer) = files.answer() {
                    claimed = true;
                    self.publish_local(answer, files.awaiting_first_save())
                        .await;
                } else {
                    // Confirmed absence counts as an empty baseline. An
                    // inaccessible file does not: its history stays silent.
                    self.local_baseline = files.retry_paths().is_empty() && !files.truncated();
                }
            } else {
                claimed = files.answer().is_some();
            }
        }
        let signal = self.signal.clone();
        let Ok(mut session) = b
            .spawn_blocking(move || Session::open(local, signal, claimed))
            .await
        else {
            return false;
        };
        let mut next = Some(Read::Confirm);
        let mut ask_store = true;
        let mut store_signal = false;
        let mut deadline = None;
        let mut retry_at = None;
        let mut fallback_at = None;
        let mut store_at = None;
        loop {
            if let Some(read) = next.take() {
                let previous_app = session.local.as_ref().map(|files| files.app_id());
                let result = b
                    .spawn_blocking(move || {
                        let result = session.read(read);
                        (session, result)
                    })
                    .await;
                let (updated, (local_changed, store_changed)) = match result {
                    Ok(value) => value,
                    Err(e) => {
                        tracing::warn!("refreshing achievements of {}: {e}", self.id);
                        return false;
                    }
                };
                session = updated;
                if stop.is_cancelled() {
                    return false;
                }
                if self.request != b.file_game(self.id) {
                    return true;
                }
                b.achievement_store
                    .set_uncovered(self.id, session.partial());
                if local_changed {
                    let claimed = session.claimed;
                    ask_store |= self.refresh_local(&mut session, previous_app, stop).await;
                    if session.claimed != claimed
                        && matches!(self.signal, AchievementSignal::Files(_))
                    {
                        next = Some(Read::Rebind);
                        continue;
                    }
                }
                ask_store |= store_changed;
            }
            let notices = b.settings.app().achievement_notices;
            let demand = notices || b.achievement_store.has_interest(self.id);
            if ask_store && !session.claimed && (notices || self.store_local()) {
                self.read_store(stop).await;
                store_at = None;
            }
            ask_store = false;
            // Keep absolute deadlines. A steady stream of writes to covered
            // files must never postpone recovery of an uncovered target.
            schedule(&mut retry_at, session.has_retry(), RETRY);
            schedule(&mut fallback_at, session.partial() && demand, LIVE_FILES);
            schedule(
                &mut store_at,
                !session.claimed
                    && notices
                    && b.is_online()
                    && self.signal == AchievementSignal::None
                    && (self.store_baseline || self.store_fail_streak > 0),
                live_poll_interval(
                    self.id.runner.clone(),
                    Source::Store,
                    self.store_fail_streak,
                ),
            );
            tokio::select! {
                biased;
                _ = stop.cancelled() => return false,
                _ = until(deadline) => {
                    deadline = None;
                    ask_store = std::mem::take(&mut store_signal);
                    next = Some(session.take_changes());
                }
                _ = until(fallback_at) => {
                    fallback_at = None;
                    next = Some(Read::Uncovered);
                }
                _ = until(retry_at) => {
                    retry_at = None;
                    next = Some(Read::Retry);
                }
                _ = until(store_at) => ask_store = true,
                _ = session.changed(), if deadline.is_none() => {
                    deadline = Some(Instant::now() + settle);
                }
                result = interest.changed() => {
                    if result.is_err() { return false; }
                    if !demand && session.partial() && b.achievement_store.has_interest(self.id) {
                        next = Some(Read::Uncovered);
                    }
                }
                event = events.recv() => {
                    let lagged = matches!(event, Err(RecvError::Lagged(_)));
                    match event {
                        Err(RecvError::Closed) => return false,
                        Ok(Event::AchievementSignal(id)) if id == *self.id && !session.claimed => {
                            store_signal = true;
                            deadline.get_or_insert(Instant::now() + settle);
                            continue;
                        }
                        Ok(Event::SettingsChanged | Event::PrefixesChanged | Event::LibraryUpdated(_))
                        | Err(RecvError::Lagged(_)) => {}
                        Ok(Event::GameSettingsChanged(id) | Event::GameChanged(id)) if id == *self.id => {}
                        Ok(Event::Connectivity(true)) => {
                            ask_store = !self.store_baseline;
                            continue;
                        }
                        _ => continue,
                    }
                    if b.file_game(self.id) != self.request {
                        return true;
                    }
                    let app = b.settings.app();
                    if app.ui_language != self.language {
                        self.language.clone_from(&app.ui_language);
                        next = Some(Read::Language(self.language.clone()));
                        ask_store = true;
                    }
                    if lagged {
                        ask_store = true;
                        next = Some(Read::Changes(irori_file_achievements::watch::Batch { rescan: true, ..Default::default() }));
                    } else if !notices && app.achievement_notices {
                        ask_store = true;
                        if session.partial() {
                            next = Some(Read::Uncovered);
                        }
                    }
                }
            }
        }
    }
}

fn schedule(at: &mut Option<Instant>, enabled: bool, period: Duration) {
    if !enabled {
        *at = None;
    } else if at.is_none() {
        *at = Some(Instant::now() + period);
    }
}

/// `None` does not register a timer with the runtime.
async fn until(at: Option<Instant>) {
    match at {
        Some(t) => tokio::time::sleep_until(t).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;

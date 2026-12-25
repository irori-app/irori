//! Automatic and bulk missing-artwork lookup coordinator (`iroriAutoFillArtwork`).
//!
//! Fills only empty, non-cleared artwork slots (`Cover`, `Square`, `Wide`,
//! `Background`, `Logo`, `Icon`) across enabled sources without replacing store
//! or user-chosen artwork, remembers negative matches across restarts, supports
//! cancellation, bounded concurrency, live progress events, and 1-click Undo.

mod refresh;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures::StreamExt as _;
use irori_core::process::CancellationToken;
use irori_core::{ArtSlotKind, Event, ExtraInfo, GameId, GameInfo, GameOverrides, Runner, util};
use irori_extras::igdb::ImageSize;
use irori_extras::wiki;
use parking_lot::Mutex;
use tokio::sync::mpsc;

use crate::Backend;
use crate::store_facts::LearnedArtSnapshot;

/// Maximum concurrent per-game artwork lookups during bulk or auto-fill runs.
const MAX_CONCURRENCY: usize = 2;
/// Polite spacing between consecutive artwork lookups per worker slot.
const LOOKUP_SPACING: Duration = Duration::from_millis(250);
/// Rebuild the library snapshot after every N newly filled games for live pop-in.
const REBUILD_EVERY: usize = 3;
/// Bounded queue depth for event-driven automatic new-game artwork fills.
const AUTO_QUEUE_CAPACITY: usize = 256;

/// What triggered an artwork fill run (used by UI banners and summary toasts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkFillKind {
    Metadata,
    ManualSelection,
    LibraryBacklog,
    AutoNewGames,
}

/// Final summary of a completed or cancelled artwork fill run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtworkFillSummary {
    pub revision: u64,
    pub kind: Option<ArtworkFillKind>,
    pub attempted: usize,
    pub filled_games: usize,
    pub no_match: usize,
    pub skipped_complete: usize,
    pub cancelled: bool,
    pub offline: bool,
    pub can_undo: bool,
    pub undone: bool,
}

/// Live UI-observable state of `ArtworkFillCoordinator`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ArtworkFillState {
    #[default]
    Idle,
    Running {
        kind: ArtworkFillKind,
        completed: usize,
        total: usize,
        filled_games: usize,
        no_match: usize,
    },
    Finished(ArtworkFillSummary),
}

/// Live progress tick emitted by `Backend::find_missing_artwork`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArtworkFillProgress {
    pub completed: usize,
    pub total: usize,
    pub filled_games: usize,
    pub no_match: usize,
}

/// Per-game previous learned artwork state for 1-click Undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkUndoEntry {
    pub key: String,
    pub previous: LearnedArtSnapshot,
}

/// Detailed return value of `Backend::find_missing_artwork`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtworkFillReport {
    pub attempted: usize,
    pub filled_games: usize,
    pub no_match: usize,
    pub skipped_complete: usize,
    pub cancelled: bool,
    pub offline: bool,
    pub undo_entries: Vec<ArtworkUndoEntry>,
}

struct ActiveRun {
    cancel: CancellationToken,
    state: ArtworkFillState,
    last_undo: Vec<ArtworkUndoEntry>,
}

impl Default for ActiveRun {
    fn default() -> Self {
        Self {
            cancel: CancellationToken::new(),
            state: ArtworkFillState::Idle,
            last_undo: Vec::new(),
        }
    }
}

/// Shared backend state for manual bulk, Settings backlog, and automatic
/// new-game artwork fill. Zero idle CPU when no games are queued.
pub(crate) struct ArtworkFillCoordinator {
    inner: Mutex<ActiveRun>,
    revision: AtomicU64,
    auto_tx: Mutex<Option<mpsc::Sender<Vec<GameId>>>>,
}

impl Default for ArtworkFillCoordinator {
    fn default() -> Self {
        Self {
            inner: Mutex::new(ActiveRun::default()),
            revision: AtomicU64::new(0),
            auto_tx: Mutex::new(None),
        }
    }
}

/// Five managed artwork slots surfaced in the per-game Artwork studio.
const MANAGED_SLOTS: [ArtSlotKind; 5] = [
    ArtSlotKind::Cover,
    ArtSlotKind::Wide,
    ArtSlotKind::Background,
    ArtSlotKind::Logo,
    ArtSlotKind::Icon,
];

fn slot_value(game: &GameInfo, slot: ArtSlotKind) -> Option<&str> {
    match slot {
        ArtSlotKind::Cover => game.art_cover.as_deref(),
        ArtSlotKind::Square => game.art_square.as_deref(),
        ArtSlotKind::Wide => game.art_wide.as_deref(),
        ArtSlotKind::Background => game.art_background.as_deref(),
        ArtSlotKind::Logo => game.art_logo.as_deref(),
        ArtSlotKind::Icon => game.art_icon.as_deref(),
    }
    .filter(|s| !s.trim().is_empty())
}

fn is_local_runner(runner: Runner) -> bool {
    matches!(
        runner,
        Runner::Sideload | Runner::Emulation | Runner::Launchers
    )
}

/// Which of the 6 canonical artwork slots (`[Cover, Square, Wide, Background,
/// Logo, Icon]`) are currently empty and not explicitly cleared by the user.
fn missing_art_slots(game: &GameInfo, overrides: Option<&GameOverrides>) -> [bool; 6] {
    let cleared = overrides.map(|o| &o.cleared_art);
    let needs = |slot: ArtSlotKind| {
        slot_value(game, slot).is_none() && cleared.is_none_or(|c| !c.contains(&slot))
    };
    [
        needs(ArtSlotKind::Cover),
        needs(ArtSlotKind::Square),
        needs(ArtSlotKind::Wide),
        needs(ArtSlotKind::Background),
        needs(ArtSlotKind::Logo),
        needs(ArtSlotKind::Icon),
    ]
}

/// Whether `game` lacks at least one of the 5 managed artwork slots
/// (`Cover`, `Wide`, `Background`, `Logo`, `Icon`) that was not explicitly
/// cleared by the user.
pub fn has_missing_artwork(game: &GameInfo, overrides: Option<&GameOverrides>) -> bool {
    let cleared = overrides.map(|o| &o.cleared_art);
    MANAGED_SLOTS
        .iter()
        .any(|&slot| slot_value(game, slot).is_none() && cleared.is_none_or(|c| !c.contains(&slot)))
}

/// Whether `game` should be counted in the automatic/backlog queue (avoids
/// flagging hundreds of healthy store games solely for missing optional icons
/// when no SteamGridDB key is configured).
fn needs_backlog_fill(
    game: &GameInfo,
    overrides: Option<&GameOverrides>,
    has_sgdb_key: bool,
) -> bool {
    let cleared = overrides.map(|o| &o.cleared_art);
    let missing = |slot: ArtSlotKind| {
        slot_value(game, slot).is_none() && cleared.is_none_or(|c| !c.contains(&slot))
    };
    if missing(ArtSlotKind::Cover) || missing(ArtSlotKind::Background) {
        return true;
    }
    if is_local_runner(game.runner()) || has_sgdb_key {
        return missing(ArtSlotKind::Wide)
            || missing(ArtSlotKind::Logo)
            || missing(ArtSlotKind::Icon);
    }
    false
}

fn fill_if_needed(target: &mut Option<String>, candidate: Option<String>, needed: bool) {
    if needed
        && target.is_none()
        && let Some(url) = candidate
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    {
        *target = Some(url);
    }
}

fn merge_extra_metadata(dst: &mut ExtraInfo, src: ExtraInfo) {
    if dst.developers.is_empty() && !src.developers.is_empty() {
        dst.developers = src.developers;
    }
    if dst.publishers.is_empty() && !src.publishers.is_empty() {
        dst.publishers = src.publishers;
    }
    if dst.genres.is_empty() && !src.genres.is_empty() {
        dst.genres = src.genres;
    }
    if dst.release_date.is_none() && src.release_date.is_some() {
        dst.release_date = src.release_date;
    }
    if dst.series.is_none() && src.series.is_some() {
        dst.series = src.series;
    }
    if dst.description.is_none() && src.description.is_some() {
        dst.description = src.description;
    }
    if dst.short_description.is_none() && src.short_description.is_some() {
        dst.short_description = src.short_description;
    }
    if dst.themes.is_empty() && !src.themes.is_empty() {
        dst.themes = src.themes;
    }
    if dst.screenshots.is_empty() && !src.screenshots.is_empty() {
        dst.screenshots = src.screenshots;
    }
}

fn strip_disallowed(found: &mut ExtraInfo, needed: [bool; 6]) {
    if !needed[0] {
        found.art_cover = None;
    }
    if !needed[1] {
        found.art_square = None;
    }
    if !needed[2] {
        found.art_wide = None;
    }
    if !needed[3] {
        found.art_background = None;
    }
    if !needed[4] {
        found.art_logo = None;
    }
    if !needed[5] {
        found.art_icon = None;
    }
}

enum SingleOutcome {
    Skipped,
    Filled(ArtworkUndoEntry),
    NoMatch,
}

impl Backend {
    /// Current live state of any manual or automatic missing-artwork fill run.
    pub fn artwork_fill_state(&self) -> ArtworkFillState {
        self.artwork_fill.inner.lock().state.clone()
    }

    /// Games currently in the library that qualify for backlog artwork fill
    /// (have missing non-cleared artwork and have not already been checked).
    pub fn games_missing_artwork(&self) -> Vec<GameId> {
        let library = self.library();
        let user = self.userdata.snapshot();
        let has_sgdb = self.steamgrid_key_saved_cached();
        library
            .all_games()
            .filter(|g| !g.is_dlc)
            .filter(|g| {
                let key = g.key_str();
                !self.store_facts.is_auto_art_checked(key.as_str())
                    && needs_backlog_fill(g, user.overrides.get(key.as_str()), has_sgdb)
            })
            .map(|g| g.id())
            .collect()
    }

    /// Count of library games eligible for the 1-click `Settings -> Find now`
    /// backlog row (non-blocking, allocation-free).
    pub fn missing_artwork_backlog_count(&self) -> usize {
        let library = self.library();
        let user = self.userdata.snapshot();
        let has_sgdb = self.steamgrid_key_saved_cached();
        library
            .all_games()
            .filter(|g| !g.is_dlc)
            .filter(|g| {
                let key = g.key_str();
                !self.store_facts.is_auto_art_checked(key.as_str())
                    && needs_backlog_fill(g, user.overrides.get(key.as_str()), has_sgdb)
            })
            .count()
    }

    /// Spawn the dormant event-driven background worker that listens for newly
    /// added games when `iroriAutoFillArtwork` is enabled. Consumes 0% CPU when
    /// idle.
    pub(crate) fn spawn_auto_artwork_worker(&self) {
        let (tx, mut rx) = mpsc::channel::<Vec<GameId>>(AUTO_QUEUE_CAPACITY);
        *self.artwork_fill.auto_tx.lock() = Some(tx);
        let b = self.clone();
        self.spawn(async move {
            while let Some(first_batch) = rx.recv().await {
                // Coalesce bursts (such as Scan folder adding many games at once).
                tokio::time::sleep(Duration::from_millis(120)).await;
                let mut seen = HashSet::new();
                let mut ids = Vec::new();
                for id in first_batch {
                    if seen.insert(id.clone()) {
                        ids.push(id);
                    }
                }
                while let Ok(more) = rx.try_recv() {
                    for id in more {
                        if seen.insert(id.clone()) {
                            ids.push(id);
                        }
                    }
                }
                if ids.is_empty()
                    || !b.settings.app().auto_fill_artwork
                    || b.working_offline()
                    || !b.is_online()
                {
                    continue;
                }
                b.run_coordinated_artwork_fill(ids, ArtworkFillKind::AutoNewGames, false)
                    .await;
            }
        });
    }

    /// Queue newly added game keys for automatic background artwork fill when
    /// `iroriAutoFillArtwork` is enabled.
    pub(crate) fn enqueue_auto_artwork_fill(&self, mut new_keys: Vec<String>) {
        new_keys.retain(|key| !self.skip_media(key));
        if new_keys.is_empty() || !self.settings.app().auto_fill_artwork || self.isolated {
            return;
        }
        let ids: Vec<GameId> = new_keys
            .into_iter()
            .filter_map(|key| {
                let (runner, app) = key.split_once(':')?;
                Some(GameId::new(Runner::from_id(runner)?, app))
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        if let Some(tx) = self.artwork_fill.auto_tx.lock().clone()
            && let Err(e) = tx.try_send(ids)
        {
            tracing::debug!("skipping auto artwork fill enqueue (queue busy/closed): {e}");
        }
    }

    /// Start a coordinated, cancellable artwork fill run on `irori-io`,
    /// broadcasting progress and completion via [`Event::ArtworkFillChanged`].
    pub fn start_artwork_fill(&self, ids: Vec<GameId>, kind: ArtworkFillKind, force_retry: bool) {
        let b = self.clone();
        self.spawn(async move {
            b.run_coordinated_artwork_fill(ids, kind, force_retry).await;
        });
    }

    /// Cancel any in-flight artwork fill run immediately.
    pub fn cancel_artwork_fill(&self) {
        let cancel = self.artwork_fill.inner.lock().cancel.clone();
        cancel.cancel();
    }

    /// Dismiss a finished artwork fill summary back to [`ArtworkFillState::Idle`].
    pub fn dismiss_artwork_fill_summary(&self) {
        let mut guard = self.artwork_fill.inner.lock();
        if matches!(guard.state, ArtworkFillState::Finished(_)) {
            guard.state = ArtworkFillState::Idle;
            drop(guard);
            self.bus.emit(Event::ArtworkFillChanged);
        }
    }

    /// Revert the learned artwork slots added by the most recent artwork fill
    /// run in a single atomic disk write. Returns how many games were restored.
    pub fn undo_last_artwork_fill(&self) -> usize {
        let entries: Vec<(String, LearnedArtSnapshot)> = {
            let mut guard = self.artwork_fill.inner.lock();
            let taken = std::mem::take(&mut guard.last_undo);
            if taken.is_empty() {
                return 0;
            }
            if let ArtworkFillState::Finished(ref mut summary) = guard.state {
                summary.can_undo = false;
                summary.undone = true;
                summary.revision = self.artwork_fill.revision.fetch_add(1, Ordering::Relaxed) + 1;
            }
            taken.into_iter().map(|e| (e.key, e.previous)).collect()
        };
        let restored = self.store_facts.restore_art_batch(&entries);
        if restored > 0 {
            self.rebuild_library();
        }
        self.bus.emit(Event::ArtworkFillChanged);
        restored
    }

    async fn run_coordinated_artwork_fill(
        &self,
        ids: Vec<GameId>,
        kind: ArtworkFillKind,
        force_retry: bool,
    ) {
        let cancel = CancellationToken::new();
        {
            let mut guard = self.artwork_fill.inner.lock();
            if let ArtworkFillState::Running { kind: active, .. } = guard.state
                && (active == ArtworkFillKind::Metadata || kind == ArtworkFillKind::Metadata)
            {
                return;
            }
            guard.cancel.cancel();
            guard.cancel = cancel.clone();
            guard.state = ArtworkFillState::Running {
                kind,
                completed: 0,
                total: ids.len(),
                filled_games: 0,
                no_match: 0,
            };
        }
        self.bus.emit(Event::ArtworkFillChanged);

        let b_progress = self.clone();
        let progress = move |p: ArtworkFillProgress| {
            let mut guard = b_progress.artwork_fill.inner.lock();
            if matches!(guard.state, ArtworkFillState::Running { .. }) {
                guard.state = ArtworkFillState::Running {
                    kind,
                    completed: p.completed,
                    total: p.total,
                    filled_games: p.filled_games,
                    no_match: p.no_match,
                };
            }
            drop(guard);
            b_progress.bus.emit(Event::ArtworkFillChanged);
        };
        let report = if kind == ArtworkFillKind::Metadata {
            self.refresh_ordered_library(&ids, cancel, progress).await
        } else {
            self.find_missing_artwork(&ids, force_retry, cancel, progress)
                .await
        };

        let rev = self.artwork_fill.revision.fetch_add(1, Ordering::Relaxed) + 1;
        let can_undo = !report.undo_entries.is_empty();
        let summary = ArtworkFillSummary {
            revision: rev,
            kind: Some(kind),
            attempted: report.attempted,
            filled_games: report.filled_games,
            no_match: report.no_match,
            skipped_complete: report.skipped_complete,
            cancelled: report.cancelled,
            offline: report.offline,
            can_undo,
            undone: false,
        };
        {
            let mut guard = self.artwork_fill.inner.lock();
            guard.last_undo = report.undo_entries;
            guard.state = if kind == ArtworkFillKind::AutoNewGames && report.attempted == 0 {
                ArtworkFillState::Idle
            } else {
                ArtworkFillState::Finished(summary)
            };
        }
        self.bus.emit(Event::ArtworkFillChanged);
    }

    /// Look up missing artwork slots for `ids` with bounded concurrency, polite
    /// spacing, cancellation, and negative-result persistence.
    pub(crate) async fn find_missing_artwork<F>(
        &self,
        ids: &[GameId],
        force_retry: bool,
        cancel: CancellationToken,
        on_progress: F,
    ) -> ArtworkFillReport
    where
        F: Fn(ArtworkFillProgress) + Send + Sync + 'static,
    {
        if self.working_offline() || (!self.isolated && !self.is_online()) {
            return ArtworkFillReport {
                offline: true,
                ..Default::default()
            };
        }

        let library = self.library();
        let user = self.userdata.snapshot();
        let has_sgdb = self.steamgrid_key_saved_cached();
        let mut work = Vec::new();
        let mut skipped_complete = 0usize;

        for id in ids {
            let Some(game) = library.get(id).cloned() else {
                continue;
            };
            let key = game.key_str();
            let overrides = user.overrides.get(key.as_str()).cloned();
            let needs_any = if force_retry {
                has_missing_artwork(&game, overrides.as_ref())
            } else {
                !self.store_facts.is_auto_art_checked(key.as_str())
                    && needs_backlog_fill(&game, overrides.as_ref(), has_sgdb)
            };
            if !needs_any {
                skipped_complete += 1;
                continue;
            }
            work.push((game, overrides));
        }

        let total = work.len();
        if total == 0 {
            return ArtworkFillReport {
                skipped_complete,
                ..Default::default()
            };
        }

        on_progress(ArtworkFillProgress {
            completed: 0,
            total,
            filled_games: 0,
            no_match: 0,
        });

        let mut report = ArtworkFillReport {
            skipped_complete,
            ..Default::default()
        };
        let mut since_rebuild = 0usize;
        let mut stream = futures::stream::iter(work.into_iter().map(|(game, overrides)| {
            let b = self.clone();
            let cancel = cancel.clone();
            async move {
                if cancel.is_cancelled() {
                    return None;
                }
                let (outcome, used_network) = b
                    .resolve_missing_artwork_for_game(&game, overrides.as_ref())
                    .await;
                if used_network && !cancel.is_cancelled() {
                    tokio::select! {
                        () = cancel.cancelled() => {}
                        () = tokio::time::sleep(LOOKUP_SPACING) => {}
                    }
                }
                Some(outcome)
            }
        }))
        .buffer_unordered(MAX_CONCURRENCY);

        let mut completed = 0usize;
        while let Some(res) = stream.next().await {
            let Some(outcome) = res else {
                report.cancelled = true;
                continue;
            };
            completed += 1;
            match outcome {
                SingleOutcome::Skipped => report.skipped_complete += 1,
                SingleOutcome::Filled(undo) => {
                    report.attempted += 1;
                    report.filled_games += 1;
                    report.undo_entries.push(undo);
                    since_rebuild += 1;
                    if since_rebuild >= REBUILD_EVERY {
                        since_rebuild = 0;
                        self.rebuild_library();
                    }
                }
                SingleOutcome::NoMatch => {
                    report.attempted += 1;
                    report.no_match += 1;
                }
            }
            on_progress(ArtworkFillProgress {
                completed,
                total,
                filled_games: report.filled_games,
                no_match: report.no_match,
            });
            if cancel.is_cancelled() {
                report.cancelled = true;
            }
        }

        if since_rebuild > 0 {
            self.rebuild_library();
        }
        report
    }

    async fn resolve_missing_artwork_for_game(
        &self,
        game: &GameInfo,
        overrides: Option<&GameOverrides>,
    ) -> (SingleOutcome, bool) {
        let mut needed = missing_art_slots(game, overrides);
        let id = game.id();
        let key = id.key();
        if !needed[0]
            && crate::store_facts::is_speculative_libretro_cover(game)
            && overrides.is_none_or(|o| {
                !o.cleared_art.contains(&ArtSlotKind::Cover) && o.art_cover.is_none()
            })
            && self
                .store_facts
                .learned_art_slot(&key, ArtSlotKind::Cover)
                .is_none()
        {
            needed[0] = true;
        }
        if !needed.into_iter().any(|n| n) {
            return (SingleOutcome::Skipped, false);
        }
        let mut found = ExtraInfo::default();
        let mut used_network = false;
        let ui_lang = self.settings.app().ui_language.clone();

        // 1. Emulation store native LaunchBox / Libretro probe.
        if game.runner() == Runner::Emulation
            && let Some(store) = self.store(Runner::Emulation)
            && let Ok(extra) = store.extra_info(&game.app_name).await
        {
            fill_if_needed(&mut found.art_cover, extra.art_cover.clone(), needed[0]);
            fill_if_needed(&mut found.art_square, extra.art_square.clone(), needed[1]);
            fill_if_needed(&mut found.art_wide, extra.art_wide.clone(), needed[2]);
            fill_if_needed(
                &mut found.art_background,
                extra.art_background.clone(),
                needed[3],
            );
            fill_if_needed(&mut found.art_logo, extra.art_logo.clone(), needed[4]);
            fill_if_needed(&mut found.art_icon, extra.art_icon.clone(), needed[5]);
            merge_extra_metadata(&mut found, extra);
        }

        // 2. Steam CDN assets (linked app ID or strict title match for PC games).
        if game.runner() != Runner::Emulation && !self.isolated {
            used_network = true;
            let steam_app = if game.runner() == Runner::Steam {
                game.app_name.parse::<u32>().ok()
            } else {
                self.steam_link(game).app_id()
            };
            let steam_art = if let Some(app_id) = steam_app {
                Some(wiki::resolve_steam_artwork_in(u64::from(app_id), &ui_lang).await)
            } else if !matches!(self.steam_link(game), crate::SteamLink::NoneChosen) {
                wiki::resolve_steam_artwork_for_title_in(&game.title, &ui_lang)
                    .await
                    .map(|(_, art)| art)
            } else {
                None
            };
            if let Some(art) = steam_art {
                fill_if_needed(&mut found.art_cover, Some(art.cover_url), needed[0]);
                fill_if_needed(&mut found.art_wide, Some(art.header_url), needed[2]);
                fill_if_needed(&mut found.art_background, Some(art.hero_url), needed[3]);
                fill_if_needed(&mut found.art_logo, art.logo_url, needed[4]);
                fill_if_needed(&mut found.art_icon, art.icon_url, needed[5]);
            }
        }

        // 3. Enabled keyless sources (GameDB, LaunchBox PC/DOS, Lutris) and opt-in IGDB.
        let still_cover = needed[0] && found.art_cover.is_none();
        let still_bg = needed[3] && found.art_background.is_none();
        let still_logo = needed[4] && found.art_logo.is_none();

        if (still_cover || still_bg) && self.settings.app().gamedb {
            used_network = true;
            if let Ok(Some(g)) = self.gamedb_game(game).await {
                irori_extras::gamedb::fill_extra(&mut found, &g);
            }
        }

        if game.runner() != Runner::Emulation
            && ((needed[0] && found.art_cover.is_none())
                || (needed[3] && found.art_background.is_none())
                || still_logo)
        {
            self.fill_from_launchbox_pc_mode(&id, &mut found, true)
                .await;
            self.fill_from_launchbox_pc_mode(&id, &mut found, false)
                .await;
        }

        if ((needed[0] && found.art_cover.is_none())
            || (needed[3] && found.art_background.is_none()))
            && self.settings.app().lutris
        {
            used_network = true;
            if let Ok(Some(g)) = self.lutris_game(game).await {
                irori_extras::lutris::fill_extra(&mut found, &g);
            }
        }

        if ((needed[0] && found.art_cover.is_none())
            || (needed[3] && found.art_background.is_none()))
            && self.settings.app().igdb
        {
            used_network = true;
            if let Ok(Some(g)) = self.igdb_game(game).await {
                let cover = g
                    .cover_url(ImageSize::Original)
                    .or_else(|| g.cover_url(ImageSize::CoverBig));
                let bg = g
                    .artworks
                    .first()
                    .or_else(|| g.screenshots.first())
                    .and_then(|hash| irori_extras::igdb::image_url(hash, ImageSize::HD));
                fill_if_needed(&mut found.art_cover, cover, needed[0]);
                fill_if_needed(&mut found.art_background, bg, needed[3]);
            }
        }

        // 4. Personal-key SteamGridDB for any remaining missing slots (all 6 slots).
        if self.steamgrid_key_saved_cached()
            && ((needed[0] && found.art_cover.is_none())
                || (needed[1] && found.art_square.is_none())
                || (needed[2] && found.art_wide.is_none())
                || (needed[3] && found.art_background.is_none())
                || (needed[4] && found.art_logo.is_none())
                || (needed[5] && found.art_icon.is_none()))
        {
            used_network = true;
            self.fill_missing_art_from_steamgrid(&id, &mut found).await;
        }

        // 5. Local Windows `.exe` icon fallback (offline, zero network).
        if needed[5]
            && found.art_icon.is_none()
            && irori_extras::shortcuts::icon::windows_program(game).is_some()
            && let Some(path) = irori_extras::shortcuts::icon::ensure_exe_icon(game).await
        {
            found.art_icon = Some(path.to_string_lossy().into_owned());
        }

        strip_disallowed(&mut found, needed);
        let (added, previous) =
            self.store_facts
                .commit_artwork_update(&key, &found, util::unix_now());
        let outcome = if added {
            SingleOutcome::Filled(ArtworkUndoEntry { key, previous })
        } else {
            SingleOutcome::NoMatch
        };
        (outcome, used_network)
    }
}

#[cfg(test)]
mod tests;

//! Headless sequential bulk install queue for `Stores > Mods`.
//!
//! Tracks source `GameId`, item progression, FOMOD pause/resume, between-item
//! cancellation, game-launch interruption, and failure reporting without GPUI.

use std::collections::VecDeque;
use std::path::PathBuf;

use irori_core::GameId;
use irori_services_mods::{ModStoreAction, ModStoreCard};

use super::selection::{MAX_BULK_ITEMS, is_card_eligible};

/// One item queued for sequential installation.
#[derive(Debug, Clone)]
pub(super) enum BulkItem {
    Card(Box<ModStoreCard>),
    Archive { path: PathBuf, display_name: String },
}

impl BulkItem {
    pub(super) fn display_name(&self) -> &str {
        match self {
            BulkItem::Card(c) => &c.name,
            BulkItem::Archive { display_name, .. } => display_name,
        }
    }

    pub(super) fn is_update(&self) -> bool {
        matches!(
            self,
            BulkItem::Card(c) if c.installed_mod_id.is_some() && c.has_update
        )
    }

    pub(super) fn workshop_card_id(&self) -> Option<&str> {
        match self {
            BulkItem::Card(c)
                if matches!(c.action, ModStoreAction::SteamWorkshopSubscribe { .. }) =>
            {
                Some(c.id.as_str())
            }
            _ => None,
        }
    }
}

/// Classification used to choose grammatically clean confirmation titles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConfirmKind {
    NewOnly,
    UpdatesOnly,
    Mixed,
}

/// Validated batch ready for optional confirmation and execution.
#[derive(Debug, Clone)]
pub(super) struct BulkPlan {
    pub items: Vec<BulkItem>,
    pub updates: usize,
    pub skipped: usize,
}

impl BulkPlan {
    pub(super) fn from_cards(cards: Vec<ModStoreCard>, cap: usize) -> Self {
        let mut items = Vec::new();
        let mut updates = 0usize;
        let mut skipped = 0usize;
        for card in cards {
            if !is_card_eligible(&card) {
                skipped += 1;
                continue;
            }
            if items.len() >= cap {
                skipped += 1;
                continue;
            }
            if card.installed_mod_id.is_some() && card.has_update {
                updates += 1;
            }
            items.push(BulkItem::Card(Box::new(card)));
        }
        Self {
            items,
            updates,
            skipped,
        }
    }

    pub(super) fn from_archives(paths: Vec<PathBuf>, cap: usize) -> Self {
        let mut items = Vec::new();
        let mut skipped = 0usize;
        for path in paths {
            if items.len() >= cap {
                skipped += 1;
                continue;
            }
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let display_name = irori_services_mods::mods::name_from_archive(&file_name);
            items.push(BulkItem::Archive { path, display_name });
        }
        Self {
            items,
            updates: 0,
            skipped,
        }
    }

    /// Confirm every batch of 2+ mods or any single update that replaces files.
    pub(super) fn needs_confirmation(&self) -> bool {
        self.items.len() >= 2 || self.updates > 0
    }

    pub(super) fn confirm_kind(&self) -> ConfirmKind {
        if self.updates == 0 {
            ConfirmKind::NewOnly
        } else if self.updates == self.items.len() {
            ConfirmKind::UpdatesOnly
        } else {
            ConfirmKind::Mixed
        }
    }

    /// Up to `limit` `(display_name, is_update)` preview rows plus remaining count.
    pub(super) fn preview_entries(&self, limit: usize) -> (Vec<(String, bool)>, usize) {
        let rows: Vec<(String, bool)> = self
            .items
            .iter()
            .take(limit)
            .map(|i| (i.display_name().to_string(), i.is_update()))
            .collect();
        let remaining = self.items.len().saturating_sub(rows.len());
        (rows, remaining)
    }
}

/// Dismissible failure report persisted in the Mod Store after a batch finishes
/// with errors so the user can inspect which mods failed after toasts fade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BulkFailureReport {
    pub game_title: String,
    pub failures: Vec<(String, String)>,
}

impl BulkFailureReport {
    pub(super) fn formatted_names(&self, limit: usize) -> (String, usize) {
        let shown: Vec<&str> = self
            .failures
            .iter()
            .take(limit)
            .map(|(name, _)| name.as_str())
            .collect();
        let remaining = self.failures.len().saturating_sub(shown.len());
        (shown.join(", "), remaining)
    }

    pub(super) fn first_error(&self) -> Option<&str> {
        self.failures.first().map(|(_, err)| err.as_str())
    }
}

/// Final outcome emitted once a [`BulkQueue`] completes or stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BulkSummary {
    pub game_title: String,
    pub total: usize,
    pub installed: usize,
    pub failed: Vec<(String, String)>,
    pub skipped_fomod: usize,
    pub cancelled: bool,
    pub stopped_for_running: bool,
    pub remaining: usize,
}

#[derive(Debug, Clone)]
struct ActiveItem {
    item: BulkItem,
    name: String,
    workshop_card_id: Option<String>,
}

/// Sequential batch install state machine bound to the originating `GameId`.
#[derive(Debug)]
pub(super) struct BulkQueue {
    pub game: GameId,
    pub game_title: String,
    pending: VecDeque<BulkItem>,
    total: usize,
    processed: usize,
    current: Option<ActiveItem>,
    pub(super) retry: Vec<BulkItem>,
    waiting_fomod: bool,
    fomod_was_installed: bool,
    cancel_requested: bool,
    stopped_for_running: bool,
    installed: usize,
    failed: Vec<(String, String)>,
    skipped_fomod: usize,
}

impl BulkQueue {
    pub(super) fn new(game: GameId, game_title: String, items: Vec<BulkItem>) -> Self {
        let total = items.len();
        Self {
            game,
            game_title,
            pending: items.into(),
            total,
            processed: 0,
            current: None,
            retry: Vec::new(),
            waiting_fomod: false,
            fomod_was_installed: false,
            cancel_requested: false,
            stopped_for_running: false,
            installed: 0,
            failed: Vec::new(),
            skipped_fomod: 0,
        }
    }

    /// Pop the next item to install, or `None` when paused, stopping, or done.
    pub(super) fn next(&mut self) -> Option<BulkItem> {
        if self.current.is_some()
            || self.waiting_fomod
            || self.cancel_requested
            || self.stopped_for_running
        {
            return None;
        }
        let item = self.pending.pop_front()?;
        self.current = Some(ActiveItem {
            item: item.clone(),
            name: item.display_name().to_string(),
            workshop_card_id: item.workshop_card_id().map(str::to_string),
        });
        Some(item)
    }

    pub(super) fn current_workshop_card_id(&self) -> Option<String> {
        self.current
            .as_ref()
            .and_then(|c| c.workshop_card_id.clone())
    }

    pub(super) fn record_ok(&mut self) {
        if self.current.take().is_some() {
            self.installed += 1;
            self.processed += 1;
        }
    }

    pub(super) fn record_err(&mut self, error: String) {
        if let Some(active) = self.current.take() {
            self.retry.push(active.item);
            self.failed.push((active.name, error));
            self.processed += 1;
        }
    }

    pub(super) fn pause_fomod(&mut self) {
        self.waiting_fomod = true;
        self.fomod_was_installed = false;
    }

    pub(super) fn fomod_installed(&mut self) {
        if self.waiting_fomod {
            self.fomod_was_installed = true;
        }
    }

    pub(super) fn resume_fomod(&mut self) {
        if !self.waiting_fomod {
            return;
        }
        self.waiting_fomod = false;
        let installed = std::mem::take(&mut self.fomod_was_installed);
        if installed {
            self.record_ok();
        } else if self.current.take().is_some() {
            self.skipped_fomod += 1;
            self.processed += 1;
        }
    }

    pub(super) fn is_waiting_fomod(&self) -> bool {
        self.waiting_fomod
    }

    pub(super) fn request_cancel(&mut self) {
        self.cancel_requested = true;
    }

    pub(super) fn is_stopping(&self) -> bool {
        self.cancel_requested
    }

    pub(super) fn stop_running(&mut self) {
        self.stopped_for_running = true;
    }

    pub(super) fn is_finished(&self) -> bool {
        self.current.is_none()
            && !self.waiting_fomod
            && (self.pending.is_empty() || self.cancel_requested || self.stopped_for_running)
    }

    /// `(current_1_based, total, current_item_name)`.
    pub(super) fn progress(&self) -> (usize, usize, Option<&str>) {
        let step = if self.current.is_some() {
            (self.processed + 1).min(self.total)
        } else {
            self.processed.min(self.total)
        };
        (
            step,
            self.total,
            self.current.as_ref().map(|c| c.name.as_str()),
        )
    }

    pub(super) fn progress_fraction(&self) -> f32 {
        if self.total == 0 {
            return 1.0;
        }
        let frac = self.processed as f32 / self.total as f32;
        frac.clamp(0.04, 1.0)
    }

    pub(super) fn into_summary(self) -> BulkSummary {
        let remaining = self.pending.len();
        BulkSummary {
            game_title: self.game_title,
            total: self.total,
            installed: self.installed,
            failed: self.failed,
            skipped_fomod: self.skipped_fomod,
            cancelled: self.cancel_requested && !self.stopped_for_running,
            stopped_for_running: self.stopped_for_running,
            remaining,
        }
    }
}

/// Cap used by the UI when constructing batches.
pub(super) const fn default_cap() -> usize {
    MAX_BULK_ITEMS
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;
    use irori_services_mods::StoreModProviderKind;

    use super::*;

    fn test_game() -> GameId {
        GameId::new(Runner::Steam, "3241660")
    }

    fn test_card(id: &str, installed: bool, has_update: bool) -> ModStoreCard {
        ModStoreCard {
            id: id.into(),
            provider: StoreModProviderKind::Thunderstore,
            name: id.into(),
            author: "author".into(),
            version: Some("2.0".into()),
            summary: String::new(),
            icon_url: None,
            page_url: None,
            downloads: 10,
            likes: 1,
            updated_at: None,
            categories: Vec::new(),
            dependencies: Vec::new(),
            installed_mod_id: installed.then(|| id.into()),
            installed_version: installed.then(|| "1.0".into()),
            has_update,
            action: ModStoreAction::DirectThunderstore {
                community: "repo".into(),
                namespace: "ns".into(),
                name: id.into(),
                version: "2.0".into(),
                dep_count: 0,
            },
        }
    }

    #[test]
    fn plan_classifies_confirmation_and_kinds() {
        let one_new = BulkPlan::from_cards(vec![test_card("a", false, false)], default_cap());
        assert!(!one_new.needs_confirmation());
        assert_eq!(one_new.confirm_kind(), ConfirmKind::NewOnly);

        let two_new = BulkPlan::from_cards(
            vec![test_card("a", false, false), test_card("b", false, false)],
            default_cap(),
        );
        assert!(two_new.needs_confirmation());
        assert_eq!(two_new.confirm_kind(), ConfirmKind::NewOnly);

        let one_upd = BulkPlan::from_cards(vec![test_card("u", true, true)], default_cap());
        assert!(one_upd.needs_confirmation());
        assert_eq!(one_upd.confirm_kind(), ConfirmKind::UpdatesOnly);

        let mixed = BulkPlan::from_cards(
            vec![
                test_card("a", false, false),
                test_card("u", true, true),
                test_card("done", true, false),
            ],
            default_cap(),
        );
        assert_eq!(mixed.items.len(), 2);
        assert_eq!(mixed.updates, 1);
        assert_eq!(mixed.skipped, 1);
        assert_eq!(mixed.confirm_kind(), ConfirmKind::Mixed);
        let (rows, rem) = mixed.preview_entries(1);
        assert_eq!(rows, vec![("a".into(), false)]);
        assert_eq!(rem, 1);
    }

    #[test]
    fn queue_handles_fomod_pause_resume_and_errors_without_stopping_batch() {
        let plan = BulkPlan::from_cards(
            vec![
                test_card("first", false, false),
                test_card("fomod-ok", false, false),
                test_card("fomod-skip", false, false),
                test_card("broken", false, false),
            ],
            default_cap(),
        );
        let mut q = BulkQueue::new(test_game(), "Skyrim".into(), plan.items);

        // Item 1 succeeds
        assert_eq!(q.next().unwrap().display_name(), "first");
        assert_eq!(q.progress(), (1, 4, Some("first")));
        q.record_ok();

        // Item 2 pauses for FOMOD and installs
        assert_eq!(q.next().unwrap().display_name(), "fomod-ok");
        q.pause_fomod();
        assert!(q.next().is_none());
        assert!(!q.is_finished());
        q.fomod_installed();
        q.resume_fomod();

        // Item 3 pauses for FOMOD and user cancels dialog -> counted as skipped_fomod
        assert_eq!(q.next().unwrap().display_name(), "fomod-skip");
        q.pause_fomod();
        q.resume_fomod();

        // Item 4 errors
        assert_eq!(q.next().unwrap().display_name(), "broken");
        q.record_err("HTTP 503".into());
        assert_eq!(q.retry.len(), 1);
        assert_eq!(q.retry[0].display_name(), "broken");

        assert!(q.next().is_none());
        assert!(q.is_finished());
        let s = q.into_summary();
        assert_eq!(s.installed, 2);
        assert_eq!(s.skipped_fomod, 1);
        assert_eq!(s.failed, vec![("broken".into(), "HTTP 503".into())]);
        assert!(!s.cancelled);
    }

    #[test]
    fn cancel_finishes_current_item_and_skips_rest() {
        let plan = BulkPlan::from_cards(
            vec![
                test_card("m1", false, false),
                test_card("m2", false, false),
                test_card("m3", false, false),
            ],
            default_cap(),
        );
        let mut q = BulkQueue::new(test_game(), "R.E.P.O.".into(), plan.items);
        assert_eq!(q.next().unwrap().display_name(), "m1");
        q.request_cancel();
        assert!(q.is_stopping());
        assert!(!q.is_finished());
        q.record_ok();
        assert!(q.next().is_none());
        assert!(q.is_finished());

        let s = q.into_summary();
        assert!(s.cancelled);
        assert_eq!(s.installed, 1);
        assert_eq!(s.remaining, 2);
    }

    #[test]
    fn stop_running_marks_batch_interrupted() {
        let plan = BulkPlan::from_cards(
            vec![test_card("m1", false, false), test_card("m2", false, false)],
            default_cap(),
        );
        let mut q = BulkQueue::new(test_game(), "Skyrim".into(), plan.items);
        let _ = q.next();
        q.record_ok();
        q.stop_running();
        assert!(q.next().is_none());
        assert!(q.is_finished());
        let s = q.into_summary();
        assert!(s.stopped_for_running);
        assert!(!s.cancelled);
        assert_eq!(s.remaining, 1);
    }

    #[test]
    fn failure_report_formats_capped_names() {
        let report = BulkFailureReport {
            game_title: "Skyrim".into(),
            failures: vec![
                ("A".into(), "err1".into()),
                ("B".into(), "err2".into()),
                ("C".into(), "err3".into()),
                ("D".into(), "err4".into()),
            ],
        };
        assert_eq!(report.formatted_names(3), ("A, B, C".into(), 1));
        assert_eq!(report.first_error(), Some("err1"));
    }
}

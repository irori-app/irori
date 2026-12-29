//! Unified virtualized log and diagnostics viewer shared by Settings -> Logs,
//! Game Settings -> Diagnostics, and the game Diagnostics sheet.
//!
//! Features event-driven `notify` file tailing with automatic bottom-pinning,
//! friendly source names, harmless-entry classification, inline row expansion
//! (±2 lines of context), automatic home-path redaction (`~`), and a single
//! Diagnostics card with a review step before making changes.

mod actions;
pub use actions::open_folder_async;
mod diagnostic;
#[cfg(test)]
mod review_tests;
mod rows;
mod toolbar;

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    AppContext as _, Context, Entity, ListAlignment, ListState, Pixels, Render, SharedString,
    Subscription, Task, Window, px,
};
use irori_core::{GameId, HostPlatform};
use irori_core_io::crash::{current_home_dir, redact_home_paths};
use irori_extras::known_fixes::{self, KnownFix};
use irori_extras::logs::UploadedLog;
use irori_services::troubleshoot::{Diagnosis, RedistMatch};
use irori_settings_schema::WineInstallation;

use crate::fix::{self, Undo};
use crate::game_log::{
    self, DisplayRow, LaunchSummary, LevelFilter, LogStamp, ParsedLine, ParsedTail, Verdict,
    build_rows_filtered, extract_launch_summary, has_any_timestamp, verdict,
};
use irori_ui::i18n::{language, t};
use irori_ui::{backend, models};

/// Maximum lines retained from the tail of a log file.
pub const MAX_LINES: usize = 5000;
/// Debounce window for rapid bursts of log writes.
const WATCH_DEBOUNCE: Duration = Duration::from_millis(90);
/// Retry interval only while the log's parent directory does not yet exist.
const MISSING_DIR_RETRY: Duration = Duration::from_secs(2);

/// Configuration for [`LogViewer`].
#[derive(Debug, Clone)]
pub struct LogViewerOptions {
    /// Compact horizontal layout (for sheets).
    pub compact: bool,
    /// Render `Share` + `⋯` actions inside `LogViewer`'s toolbar.
    /// `LogsHubView` sets this to `false` and places them in its page header.
    pub show_header_actions: bool,
    /// Associated game when viewing a game's diagnostics / launch log.
    pub game_id: Option<GameId>,
}

impl Default for LogViewerOptions {
    fn default() -> Self {
        Self {
            compact: false,
            show_header_actions: true,
            game_id: None,
        }
    }
}

enum LoadState {
    Idle,
    Loading,
    Missing,
    Failed(SharedString),
    Loaded,
}

/// Unified GPUI log & diagnostics viewer entity.
pub struct LogViewer {
    path: PathBuf,
    /// Upload identifier kept in dpaste history (not translated).
    upload_name: Option<SharedString>,
    options: LogViewerOptions,
    home_dir: Option<PathBuf>,
    state: LoadState,
    stamp: Option<LogStamp>,
    file_size: u64,
    truncated: bool,
    lines: Arc<Vec<ParsedLine>>,
    rows: Arc<Vec<DisplayRow>>,
    launch_summary: LaunchSummary,
    verdict: Verdict,
    query: Entity<gpui_kit::component::input::InputState>,
    filter: LevelFilter,
    filter_user_picked: bool,
    hide_noise: bool,
    has_timestamps: bool,
    expanded_row: Option<usize>,
    highlighted_row: Option<usize>,
    pinned_to_bottom: bool,
    new_lines: usize,
    copied_report: bool,
    uploading: bool,
    uploads: Vec<UploadedLog>,
    deleting_uploads: HashSet<String>,
    diagnosis: Option<Diagnosis>,
    diagnostic_stamp: Option<LogStamp>,
    known_fix: Option<KnownFix>,
    alt_wine: Option<WineInstallation>,
    pending_bundled: Vec<PathBuf>,
    applying_fix: bool,
    fix_task: Option<Task<()>>,
    fix_cancel: Option<irori_core::CancellationToken>,
    last_undo: Option<Undo>,
    list_state: ListState,
    list_width: Rc<Cell<Pixels>>,
    watch_task: Option<Task<()>>,
    language: String,
    _subscriptions: Vec<Subscription>,
}

impl LogViewer {
    /// Create a new log viewer for `path`. Call [`Self::start`] when shown.
    pub fn new(
        path: PathBuf,
        upload_name: Option<SharedString>,
        options: LogViewerOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            gpui_kit::component::input::InputState::new(window, cx)
                .placeholder(t("ui.logs.search_placeholder"))
        });
        let q_sub = cx.subscribe(
            &query,
            |this: &mut Self, _, event: &gpui_kit::component::input::InputEvent, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    this.expanded_row = None;
                    this.refilter(cx);
                }
            },
        );
        let settings = models(cx).settings.clone();
        let s_sub = cx.observe(&settings, |_, _, cx| cx.notify());
        let statuses = models(cx).statuses.clone();
        let st_sub = cx.observe(&statuses, |this: &mut Self, _, cx| {
            if this.applying_fix {
                cx.notify();
            }
        });
        Self {
            path,
            upload_name,
            options,
            home_dir: current_home_dir(),
            state: LoadState::Idle,
            stamp: None,
            file_size: 0,
            truncated: false,
            lines: Arc::default(),
            rows: Arc::default(),
            launch_summary: LaunchSummary::default(),
            verdict: Verdict::default(),
            query,
            filter: LevelFilter::All,
            filter_user_picked: false,
            hide_noise: true,
            has_timestamps: false,
            expanded_row: None,
            highlighted_row: None,
            pinned_to_bottom: true,
            new_lines: 0,
            copied_report: false,
            uploading: false,
            uploads: Vec::new(),
            deleting_uploads: HashSet::new(),
            diagnosis: None,
            diagnostic_stamp: None,
            known_fix: None,
            alt_wine: None,
            pending_bundled: Vec::new(),
            applying_fix: false,
            fix_task: None,
            fix_cancel: None,
            last_undo: None,
            list_state: ListState::new(0, ListAlignment::Top, px(240.)),
            list_width: Rc::new(Cell::new(px(0.))),
            watch_task: None,
            language: language(),
            _subscriptions: vec![q_sub, s_sub, st_sub],
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn can_copy(&self) -> bool {
        !self.rows.is_empty()
    }

    pub fn can_upload(&self) -> bool {
        self.upload_name.is_some()
            && !self.uploading
            && matches!(self.state, LoadState::Loaded)
            && !self.lines.is_empty()
    }

    pub fn is_copied(&self) -> bool {
        self.copied_report
    }

    pub fn is_uploading(&self) -> bool {
        self.uploading
    }

    pub fn uploads(&self) -> &[UploadedLog] {
        &self.uploads
    }

    pub fn is_deleting_upload(&self, url: &str) -> bool {
        self.deleting_uploads.contains(url)
    }

    /// Switch the viewer to another log file (for example from the Logs Hub sidebar).
    pub fn set_source(
        &mut self,
        path: PathBuf,
        upload_name: Option<SharedString>,
        game_id: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.path == path && self.upload_name == upload_name && self.options.game_id == game_id {
            return;
        }
        let was_active = self.watch_task.is_some();
        self.watch_task = None;
        self.path = path;
        self.upload_name = upload_name;
        self.options.game_id = game_id;
        self.launch_summary = LaunchSummary::default();
        self.verdict = Verdict::default();
        self.stamp = None;
        self.file_size = 0;
        self.truncated = false;
        self.lines = Arc::default();
        self.rows = Arc::default();
        self.filter = LevelFilter::All;
        self.filter_user_picked = false;
        self.hide_noise = true;
        self.has_timestamps = false;
        self.expanded_row = None;
        self.highlighted_row = None;
        self.pinned_to_bottom = true;
        self.new_lines = 0;
        self.copied_report = false;
        self.diagnosis = None;
        self.diagnostic_stamp = None;
        self.known_fix = None;
        self.alt_wine = None;
        self.pending_bundled.clear();
        self.applying_fix = false;
        self.fix_task = None;
        self.fix_cancel = None;
        self.last_undo = None;
        self.list_state.reset(0);
        self.state = LoadState::Idle;
        if was_active {
            self.start(window, cx);
        }
        cx.notify();
    }

    /// Start loading and following the log via event-driven OS notifications.
    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state, LoadState::Idle) {
            self.state = LoadState::Loading;
        }
        self.load_uploads(window, cx);
        self.load_game_context(window, cx);
        self.watch_task = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(path) = this.update(cx, |this, _| this.path.clone()) else {
                return;
            };
            let initial = Self::read_once(&path, None, cx).await;
            if this
                .update_in(cx, |this, window, cx| this.apply_read(initial, window, cx))
                .is_err()
            {
                return;
            }
            let mut watcher_pair = game_log::watch_log_file(&path);
            loop {
                if let Some((_, ref mut rx)) = watcher_pair {
                    if rx.recv().await.is_none() {
                        break;
                    }
                    cx.background_executor().timer(WATCH_DEBOUNCE).await;
                    while rx.try_recv().is_ok() {}
                } else {
                    cx.background_executor().timer(MISSING_DIR_RETRY).await;
                    watcher_pair = game_log::watch_log_file(&path);
                }
                let Ok((cur_path, stamp)) =
                    this.update(cx, |this, _| (this.path.clone(), this.stamp))
                else {
                    break;
                };
                if cur_path != path {
                    break;
                }
                let result = Self::read_once(&path, stamp, cx).await;
                if this
                    .update_in(cx, |this, window, cx| this.apply_read(result, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn load_game_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.options.game_id.clone() else {
            return;
        };
        let b = backend(cx);
        let app = b.settings.app();
        let current_bin = b.settings.game(&game_id).wine_version.bin;
        let platform = b.game(&game_id).and_then(|g| g.installed_platform());
        let needs_wine = fix::manages_wine(&game_id.runner, platform, HostPlatform::current());
        let (runner, app_name) = (game_id.runner.clone(), game_id.app_name.clone());
        let id_diag = game_id.clone();

        let task = irori_ui::run(cx, async move {
            let known = known_fixes::lookup(&runner, &app_name).await;
            let bundled: Vec<PathBuf> = b
                .bundled_redists(&id_diag)
                .await
                .into_iter()
                .filter(|r| !r.already_installed && r.match_kind == RedistMatch::RequiredByImports)
                .map(|r| r.rel_path)
                .collect();
            let alt = if needs_wine {
                let found: Vec<WineInstallation> =
                    irori_runtime::wine_installations_with_sources(&app)
                        .await
                        .into_iter()
                        .map(|(w, _)| w)
                        .collect();
                fix::best_alternative_wine(&found, &current_bin)
            } else {
                None
            };
            Ok((known, bundled, alt))
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok((known, bundled, alt)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.options.game_id.as_ref() != Some(&game_id) {
                    return;
                }
                this.known_fix = known;
                this.pending_bundled = bundled;
                this.alt_wine = alt;
                cx.notify();
            });
        })
        .detach();
    }

    async fn read_once(
        path: &Path,
        stamp: Option<LogStamp>,
        cx: &mut gpui_kit::AsyncWindowContext,
    ) -> std::io::Result<Option<(LogStamp, Option<ParsedTail>)>> {
        let path = path.to_path_buf();
        let task = match cx.update(|_, cx| {
            irori_ui::run(cx, async move {
                Ok(game_log::read_structured_tail(&path, stamp, MAX_LINES).await)
            })
        }) {
            Ok(t) => t,
            Err(_) => return Ok(None),
        };
        match task.await {
            Ok(res) => res,
            Err(e) => Err(std::io::Error::other(e.to_string())),
        }
    }

    /// Stop watching the file (when the view is hidden).
    pub fn stop(&mut self) {
        self.watch_task = None;
    }

    fn is_at_bottom(&self) -> bool {
        self.list_state
            .is_scrolled_to_end()
            .unwrap_or(self.pinned_to_bottom)
    }

    fn apply_read(
        &mut self,
        result: std::io::Result<Option<(LogStamp, Option<ParsedTail>)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev_len = self.rows.len();
        let was_loaded = matches!(self.state, LoadState::Loaded);
        if was_loaded {
            self.pinned_to_bottom = self.is_at_bottom();
        }
        match result {
            Ok(None) => return,
            Ok(Some((stamp, None))) => {
                self.stamp = Some(stamp);
                self.file_size = 0;
                self.truncated = false;
                self.lines = Arc::default();
                self.verdict = Verdict::default();
                self.diagnosis = None;
                self.diagnostic_stamp = None;
                self.launch_summary = LaunchSummary::default();
                self.state = LoadState::Missing;
            }
            Ok(Some((stamp, Some(tail)))) => {
                self.stamp = Some(stamp);
                self.file_size = tail.file_size;
                self.truncated = tail.truncated;
                self.launch_summary = extract_launch_summary(&tail.lines);
                self.verdict = verdict(&tail.lines, self.launch_summary.output_start);
                self.lines = Arc::new(tail.lines);
                self.state = LoadState::Loaded;
                if !self.filter_user_picked {
                    self.filter = if self.verdict.errors > 0 {
                        LevelFilter::Errors
                    } else if self.verdict.warnings > 0 {
                        LevelFilter::Warnings
                    } else {
                        LevelFilter::All
                    };
                }
                if self.options.game_id.is_some() {
                    self.maybe_diagnose_game(window, cx);
                }
            }
            Err(e) => {
                self.state = LoadState::Failed(SharedString::from(e.to_string()));
            }
        }
        self.refilter(cx);
        if self.pinned_to_bottom {
            self.new_lines = 0;
            self.scroll_to_bottom();
        } else if was_loaded && self.rows.len() > prev_len {
            self.new_lines = self.new_lines.saturating_add(self.rows.len() - prev_len);
        }
    }

    fn maybe_diagnose_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.diagnostic_stamp == self.stamp {
            return;
        }
        let Some(game_id) = self.options.game_id.clone() else {
            return;
        };
        self.diagnostic_stamp = self.stamp;
        let source = (self.options.game_id.clone(), self.stamp);
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.troubleshoot_launch(&game_id, None).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(diag) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if (this.options.game_id.clone(), this.stamp) != source {
                    return;
                }
                this.diagnosis = Some(diag);
                this.update_highlighted_row();
                cx.notify();
            });
        })
        .detach();
    }

    fn update_highlighted_row(&mut self) {
        let evidence_line = self.diagnosis.as_ref().and_then(|diag| {
            let text = diag.findings.iter().find_map(|f| f.line())?.trim();
            diag.first_evidence_line()
                .filter(|&i| self.lines.get(i).is_some_and(|l| l.raw.trim() == text))
                .or_else(|| self.lines.iter().rposition(|l| l.raw.trim() == text))
        });
        self.highlighted_row = evidence_line.and_then(|target| {
            self.rows
                .iter()
                .position(|r| target >= r.entry_idx && target <= r.last_idx)
        });
    }

    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value();
        let rows = build_rows_filtered(
            &self.lines,
            self.launch_summary.output_start,
            self.filter,
            self.hide_noise,
            &query,
        );
        self.has_timestamps = has_any_timestamp(&self.lines, &rows);
        self.rows = Arc::new(rows);
        if self.expanded_row.is_some_and(|ix| ix >= self.rows.len()) {
            self.expanded_row = None;
        }
        self.list_state.reset(self.rows.len());
        self.update_highlighted_row();
        cx.notify();
    }

    pub(super) fn toggle_expanded_row(&mut self, row_idx: usize, cx: &mut Context<Self>) {
        let prev = self.expanded_row;
        self.expanded_row = if prev == Some(row_idx) {
            None
        } else {
            Some(row_idx)
        };
        let len = self.rows.len();
        if let Some(prev_idx) = prev
            && prev_idx != row_idx
            && prev_idx < len
        {
            self.list_state.remeasure_items(prev_idx..prev_idx + 1);
        }
        if row_idx < len {
            self.list_state.remeasure_items(row_idx..row_idx + 1);
        }
        cx.notify();
    }

    pub(super) fn scroll_to_bottom(&mut self) {
        if self.rows.is_empty() {
            return;
        }
        self.pinned_to_bottom = true;
        self.new_lines = 0;
        self.list_state.scroll_to_end();
    }

    pub(crate) fn redact(&self, text: &str) -> String {
        redact_home_paths(text, self.home_dir.as_deref())
    }
}

impl Render for LogViewer {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        self.render_view(window, cx)
    }
}

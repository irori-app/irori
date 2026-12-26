//! The unified downloads page ([`Route::Downloads`](irori_ui::Route::Downloads)):
//! active download hero, queued installs and updates, game and component
//! updates, Irori self-update banner, offline files and finished history.

mod actions;
mod add_dialog;
mod add_dialog_debrid;
mod add_dialog_parts;
mod header;
mod history;
mod indicator;
mod local_section;
mod queue;
mod sections;
mod space;
mod speed;
mod store_menus;
mod telemetry;
mod updates;
mod web_completed;
mod web_section;
mod when_done;

pub use actions::{DownloadsMemory, any_download_busy};
pub use add_dialog::open_add_download_dialog;
pub use indicator::{DownloadsBadge, DownloadsPanel, DownloadsPill};
#[cfg(test)]
pub(crate) use when_done::set_power_choices_for_tests;
pub use when_done::{
    DownloadCommand, download_command_keywords, download_commands, keep_on, run_download_command,
};

use std::sync::Arc;
use std::{cell::Cell, collections::HashSet, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, ExternalPaths, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, canvas,
    div, px, rems,
};
use irori_core::util::unix_now;
use irori_core::{GameId, GameInfo};
use irori_services::{AppUpdateStatus, SelfInstall, WebDownloadId, WebDownloadState};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::components::{GameCover, StoreBadge};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use crate::{DOWNLOADS_CONTEXT, format};
pub(crate) use queue::{Estimates, HistoryFilter, QueuePresentation, Step};
use speed::{SPEED_SAMPLES, SpeedHistory};

/// Bordered card container without inner padding so list rows can stretch
/// flush with full-width hairlines between them.
pub(super) fn list_card(cx: &App) -> Div {
    let c = UiColors::of(cx);
    v_flex()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(c.hairline)
        .bg(c.secondary)
        .overflow_hidden()
}

/// Shared hairline-separated list row shell with hover wash.
pub(super) fn list_row(id: ElementId, ix: usize, c: &UiColors) -> Stateful<Div> {
    let hover = c.muted_bg.opacity(0.35);
    h_flex()
        .id(id)
        .gap_3()
        .px_4()
        .py_3()
        .items_center()
        .when(ix > 0, |d| d.border_t_1().border_color(c.hairline))
        .hover(move |s| s.bg(hover))
}

/// Clickable game cover + title + store badge + subtitle body shared across
/// queue, game-updates, and store-history rows.
pub(super) fn game_row_body(
    open_id: ElementId,
    debug_sel: Option<String>,
    game_id: GameId,
    game: Arc<GameInfo>,
    title: String,
    subtitle: AnyElement,
    extra: Option<AnyElement>,
) -> AnyElement {
    let runner = game_id.runner.clone();
    h_flex()
        .id(open_id)
        .when_some(debug_sel, |el, sel| el.debug_selector(move || sel.clone()))
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .on_click(move |_, _, cx| navigate(Route::Game(game_id.clone()), cx))
        .child(GameCover::new(game).width(rems(3.5)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .min_w_0()
                        .child(div().text_base().font_semibold().truncate().child(title))
                        .child(StoreBadge::new(&runner).medium()),
                )
                .child(subtitle)
                .children(extra),
        )
        .into_any_element()
}

/// Uniform-height wrapper for Downloads section headers so side-by-side Bento
/// columns (`HTTP`/`TORRENTS` beside `HISTORY`) start their cards on the same baseline.
pub(super) fn section_header(title: irori_ui::components::SectionTitle) -> gpui_kit::Div {
    h_flex()
        .w_full()
        .min_h(rems(1.75))
        .items_center()
        .child(title)
}

/// The unified downloads and updates view: active transfer hero card,
/// drag-and-drop queue, game updates, component updates, Irori self-update
/// banner, offline files and filterable history.
///
/// Shows items of every store, including ZOOM, manually added apps and
/// redistributables. Observes downloads, library, components, app updates,
/// settings, art and status models.
pub struct DownloadsView {
    featured_link: Option<WebDownloadId>,
    detail_open: bool,
    telemetry_open: bool,
    focus: FocusHandle,
    queue: QueuePresentation,
    speeds: SpeedHistory,
    /// Web download IDs currently running a setup installer.
    installing_web: HashSet<WebDownloadId>,
    /// Unqueued game updates plus non-skipped, not-yet-running component updates.
    pending_updates: usize,
    /// Component updates currently downloading/extracting.
    running_components: usize,
    queuing_updates: bool,
    checking: bool,
    irori_copied: bool,
    irori_copy_reset: Option<Task<()>>,
    games_shown: usize,
    history_shown: usize,
    /// Which finished downloads the history lists.
    history_filter: HistoryFilter,
    /// When the queue's downloads start and finish.
    estimates: Estimates,
    /// The queue the disks were last read for.
    space_key: space::SpaceKey,
    /// Finished download count last seen, so idle disk pills refresh after
    /// an install completes.
    finished_count: usize,
    /// What the queue still downloads to each disk, and what is free there.
    disks: Vec<irori_services::QueueDisk>,
    /// Configured library folders last read for the idle disk pills.
    install_folders_key: Vec<String>,
    /// Whether `install_disks` has been read for `install_folders_key`.
    install_disks_loaded: bool,
    /// Free space on configured install disks for the idle empty state.
    install_disks: Vec<irori_services::QueueDisk>,
    /// Measured width of this view's own content area (excludes the sidebar).
    pub(super) viewport_width: Rc<Cell<Pixels>>,
    images: Entity<LruImageCache>,
    /// Redraws the countdown to sleeping or powering off every second while
    /// it runs, and only then.
    countdown_tick: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for DownloadsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DownloadsView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::init(cx);
        let m = models(cx).clone();
        let subscriptions = vec![
            cx.observe(&m.artwork_fill, |_, _, cx| cx.notify()),
            cx.observe(&m.downloads, |this, _, cx| {
                this.rebuild(cx);
                cx.notify();
            }),
            cx.observe(&m.library, |this, _, cx| {
                this.rebuild(cx);
                cx.notify();
            }),
            cx.observe(&m.components, |this, _, cx| {
                this.rebuild(cx);
                cx.notify();
            }),
            cx.observe(&m.app_update, |_, _, cx| cx.notify()),
            cx.observe(&m.settings, |this, _, cx| {
                this.sync_install_disks(cx);
            }),
            cx.observe(&art_store(cx), |_, _, cx| cx.notify()),
            // Progress while downloading, and the history's Play following a
            // launch; statuses change only while something happens.
            cx.observe(&m.statuses, |this, _, cx| {
                this.sample_speed(cx);
                cx.notify();
            }),
        ];
        let mut view = Self {
            featured_link: None,
            detail_open: false,
            telemetry_open: false,
            focus: cx.focus_handle(),
            queue: QueuePresentation::default(),
            speeds: SpeedHistory::new(SPEED_SAMPLES),
            installing_web: HashSet::new(),
            pending_updates: 0,
            running_components: 0,
            queuing_updates: false,
            checking: false,
            irori_copied: false,
            irori_copy_reset: None,
            games_shown: updates::GAMES_PAGE,
            history_shown: history::HISTORY_PAGE,
            history_filter: HistoryFilter::All,
            estimates: Estimates::default(),
            space_key: space::SpaceKey::new(),
            finished_count: 0,
            disks: Vec::new(),
            install_folders_key: Vec::new(),
            install_disks_loaded: false,
            install_disks: Vec::new(),
            viewport_width: Rc::new(Cell::new(px(0.))),
            images: LruImageCache::with_budget(48, STORES_IMAGE_BUDGET_BYTES, cx),
            countdown_tick: None,
            _subscriptions: subscriptions,
        };
        view.rebuild(cx);
        view.sync_install_disks(cx);
        view
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let m = models(cx).clone();
        let b = backend(cx);
        let library = m.library.read(cx);
        let snapshot = library.snapshot.clone();
        let game_updates = library.updates.clone();
        let components = m.components.read(cx).report.clone();
        let pending_components = components
            .pending()
            .filter(|u| !components.running.contains(&u.id))
            .count();
        self.running_components = components.running.len();
        let dl = m.downloads.read(cx);
        let downloads = &dl.queue;
        let web = &dl.web;
        self.queue = QueuePresentation::build(downloads, |id| {
            snapshot.get(id).cloned().or_else(|| b.game(id))
        });
        let pending_games = game_updates
            .iter()
            .filter(|id| !downloads.active.iter().any(|i| &i.id == *id))
            .count();
        self.pending_updates = pending_games + pending_components;
        let space_key = space::key_of(downloads, web);
        let finished = downloads.finished.len() + web.finished.len();
        if space_key != self.space_key {
            self.space_key = space_key;
            self.read_disks(cx);
        }
        if finished > self.finished_count {
            self.install_disks_loaded = false;
            self.sync_install_disks(cx);
        }
        self.finished_count = finished;
        self.sample_speed(cx);
    }

    fn sample_speed(&mut self, cx: &mut Context<Self>) -> bool {
        let id = self
            .queue
            .current
            .as_ref()
            .filter(|c| !c.paused)
            .map(|c| c.item.id.clone());
        let progress = id
            .as_ref()
            .and_then(|id| models(cx).statuses.read(cx).get(id))
            .and_then(|s| s.progress);
        let (web_active, web_speed, web_bytes_done) = {
            let web = &models(cx).downloads.read(cx).web;
            let transferring =
                !web.paused && web.active.iter().any(|w| w.state.is_network_active());
            let bytes = web
                .active
                .iter()
                .fold(0u64, |acc, w| acc.saturating_add(w.bytes_done));
            (transferring, web.total_speed, bytes)
        };
        let changed = self.speeds.record_combined(
            id.as_ref(),
            progress,
            web_active,
            web_speed,
            web_bytes_done,
        );
        // From the averaged rate, not the latest reading, so the times
        // shown hold still while the speed wobbles.
        self.estimates = if id.is_some() && !self.queue.paused {
            let rate = self.speeds.average_download();
            let sizes: Vec<u64> = self
                .queue
                .waiting
                .iter()
                .map(|r| r.item.download_size)
                .collect();
            queue::estimate(queue::current_left(progress, rate), &sizes, rate)
        } else {
            Estimates::default()
        };
        changed
    }

    fn all_active_paused(&self, web: &irori_services::WebDownloadSnapshot) -> bool {
        let store_active = self.queue.has_active();
        let web_active = !web.active.is_empty();
        let web_local_busy = web.active.iter().any(|w| {
            matches!(
                w.state,
                WebDownloadState::Extracting | WebDownloadState::Installing
            )
        });
        let web_paused = !web_local_busy
            && (web.paused
                || (web_active
                    && web
                        .active
                        .iter()
                        .all(|w| w.state == WebDownloadState::Paused)));
        match (store_active, web_active) {
            (true, true) => self.queue.paused && web_paused,
            (true, false) => self.queue.paused,
            (false, true) => web_paused,
            (false, false) => false,
        }
    }

    /// Status line under the title: independent facts joined by " · ".
    fn summary(
        &self,
        web: &irori_services::WebDownloadSnapshot,
        local_tasks: &irori_services::LocalTaskSnapshot,
        checked_at: Option<u64>,
        app_update: &AppUpdateStatus,
    ) -> String {
        let mut parts: Vec<SharedString> = Vec::new();
        let web_active = !web.active.is_empty();
        let web_running_count = web
            .active
            .iter()
            .filter(|w| match w.state {
                WebDownloadState::Extracting | WebDownloadState::Installing => true,
                WebDownloadState::FetchingMetadata
                | WebDownloadState::CloudResolving
                | WebDownloadState::CloudCaching
                | WebDownloadState::Running => !web.paused,
                _ => false,
            })
            .count();
        let web_paused = web_running_count == 0
            && (web.paused
                || (web_active
                    && web
                        .active
                        .iter()
                        .all(|w| w.state == WebDownloadState::Paused)));
        if let Some(c) = &self.queue.current {
            parts.push(if c.paused && (!web_active || web_paused) {
                t("manage.downloads.summary.paused")
            } else {
                t("manage.downloads.summary.downloading")
            });
        } else if web_active {
            parts.push(if web_paused {
                t("manage.downloads.summary.paused")
            } else {
                t("manage.downloads.summary.downloading")
            });
        } else if self.running_components > 0 {
            parts.push(t("manage.updates.updating"));
        } else if matches!(app_update.install, SelfInstall::Downloading { .. }) {
            parts.push(t("manage.downloads.summary.downloading"));
        } else if !local_tasks.active.is_empty() {
            let count = local_tasks.active.len().to_string();
            parts.push(if local_tasks.active.len() == 1 {
                t_args("manage.downloads.local.active_one", &[("count", &count)])
            } else {
                t_args("manage.downloads.local.active_other", &[("count", &count)])
            });
        }
        let store_running_count =
            usize::from(self.queue.current.as_ref().is_some_and(|c| !c.paused));
        let total_running = store_running_count + web_running_count;
        let total_active =
            usize::from(self.queue.current.is_some()) + self.queue.waiting.len() + web.active.len();
        let (also_running, waiting) = if total_running > 0 {
            (
                total_running.saturating_sub(1),
                total_active.saturating_sub(total_running),
            )
        } else {
            (
                0,
                total_active
                    .saturating_sub(usize::from(self.queue.current.is_some() || web_active)),
            )
        };
        if also_running > 0 {
            let count = also_running.to_string();
            parts.push(if also_running == 1 {
                t_args(
                    "manage.downloads.summary.also_downloading_one",
                    &[("count", &count)],
                )
            } else {
                t_args(
                    "manage.downloads.summary.also_downloading_other",
                    &[("count", &count)],
                )
            });
        }
        if waiting > 0 {
            let count = waiting.to_string();
            parts.push(if waiting == 1 {
                t_args("manage.downloads.summary.waiting_one", &[("count", &count)])
            } else {
                t_args(
                    "manage.downloads.summary.waiting_other",
                    &[("count", &count)],
                )
            });
        }
        if let Some(secs) = self.estimates.done {
            parts.push(t_args(
                "manage.downloads.summary.finish",
                &[("when", &format::finish_from_now(secs))],
            ));
        }
        let total_updates = self.pending_updates + usize::from(app_update.has_update());
        if total_updates > 0 {
            let count = total_updates.to_string();
            parts.push(if total_updates == 1 {
                t_args("manage.downloads.summary.updates_one", &[("count", &count)])
            } else {
                t_args(
                    "manage.downloads.summary.updates_other",
                    &[("count", &count)],
                )
            });
        }
        if parts.is_empty() {
            parts.push(t("manage.updates.up_to_date"));
        }
        if let Some(at) = checked_at {
            let when = format::relative_time(at, unix_now());
            parts.push(t_args("manage.updates.checked", &[("when", &when)]));
        }
        parts.join(" · ")
    }
}

impl Render for DownloadsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = models(cx).clone();
        let countdown = m.downloads.read(cx).queue.countdown;
        self.sync_countdown_tick(countdown.is_some(), cx);

        let report = m.components.read(cx).report.clone();
        let app_status = m.app_update.read(cx).status.clone();
        let game_update_ids = m.library.read(cx).updates.clone();
        let games = updates::sorted_games(game_update_ids.iter().cloned(), cx);
        let failed_stores = backend(cx).update_check_failures();
        let checking = self.checking || report.checking || app_status.checking;
        let checked_at = match (
            report.checked_at,
            app_status
                .checked_at
                .filter(|_| app_status.kind.can_check_manually()),
        ) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };

        let alerts = self.render_update_alerts(&report, &failed_stores, cx);
        let irori = self.render_irori(cx);
        let web = m.downloads.read(cx).web.clone();
        if self
            .featured_link
            .as_ref()
            .is_some_and(|id| !web.active.iter().any(|w| &w.id == id))
        {
            self.featured_link = None;
            self.detail_open = false;
        }
        if self.queue.current.is_none() && self.featured_link.is_none() {
            self.featured_link = web
                .active
                .iter()
                .find(|w| w.state.is_network_active())
                .or_else(|| web.active.first())
                .map(|w| w.id.clone());
        }
        let featured = self
            .featured_link
            .as_ref()
            .and_then(|id| web.active.iter().find(|w| &w.id == id))
            .map(|item| {
                list_card(cx)
                    .child(self.render_active_web_row(item, 0, web.paused, cx))
                    .into_any_element()
            });
        let current = self.render_current(window, cx);
        let telemetry = self.render_telemetry(window, cx);
        let web_active = self.render_web_active(&web, cx);
        let local_tasks = self.render_local_tasks(cx);
        let (has_web_active, has_web_finished, has_local_active) = {
            let d = m.downloads.read(cx);
            (
                !d.web.active.is_empty(),
                !d.web.finished.is_empty(),
                !d.local_tasks.active.is_empty(),
            )
        };
        let game_updates = self.render_game_updates(games, cx);
        let component_updates = self.render_component_updates(&report, cx);
        let files = self.render_files(cx);

        let is_completely_idle = self.queue.is_empty()
            && !has_web_active
            && !has_web_finished
            && local_tasks.is_none()
            && files.is_none()
            && game_updates.is_none()
            && component_updates.is_none()
            && irori.is_none();

        let show_idle_banner = !is_completely_idle
            && !self.queue.has_active()
            && !has_web_active
            && !has_local_active
            && game_updates.is_none()
            && component_updates.is_none()
            && irori.is_none();

        let body: AnyElement = if is_completely_idle {
            v_flex()
                .id("downloads-body")
                .flex_1()
                .min_h_0()
                .px_6()
                .pb_6()
                .when(!alerts.is_empty(), |d| {
                    d.child(v_flex().gap_3().pb_4().children(alerts))
                })
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.render_empty(cx)),
                )
                .into_any_element()
        } else {
            let lower = sections::arrange_lower_sections(
                [
                    web_active,
                    (!self.queue.waiting.is_empty())
                        .then(|| self.render_queue(cx).into_any_element()),
                    game_updates,
                    component_updates,
                    files,
                ],
                (!self.queue.history.is_empty() || has_web_finished)
                    .then(|| self.render_history(cx).into_any_element()),
                self.viewport_width.get(),
                window,
            );
            let sections = v_flex()
                .gap_4()
                .when(!alerts.is_empty(), |d| {
                    d.child(v_flex().gap_3().children(alerts))
                })
                .when(show_idle_banner, |d| d.child(self.render_idle_banner(cx)))
                .children(irori)
                .children(featured)
                .children(current)
                .children(local_tasks)
                .children(telemetry)
                .children(lower);
            div()
                .id("downloads-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(
                    div()
                        .px_6()
                        .pb_6()
                        .image_cache(self.images.clone())
                        .child(sections),
                )
                .into_any_element()
        };

        let width_cell = self.viewport_width.clone();
        let measure = canvas(
            move |bounds, window, _| {
                if width_cell.replace(bounds.size.width) != bounds.size.width {
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .w_full()
        .h_0();
        v_flex()
            .relative()
            .track_focus(&self.focus)
            .key_context(DOWNLOADS_CONTEXT)
            .on_action(cx.listener(Self::paste_link))
            .on_drop(cx.listener(Self::on_paths_dropped))
            .size_full()
            .min_h_0()
            .child(measure)
            .child(
                v_flex()
                    .px_6()
                    .pt_3()
                    .pb_3()
                    .gap_3()
                    .child(self.render_header(
                        checked_at,
                        checking,
                        &app_status,
                        is_completely_idle,
                        cx,
                    ))
                    .children(irori_ui::components::media_task(cx))
                    .children(artwork_result(cx))
                    .children(countdown.map(|c| when_done::countdown_banner(&c, cx))),
            )
            .child(body)
            .child(render_drop_overlay(cx))
    }
}

fn render_drop_overlay(cx: &App) -> AnyElement {
    let drop_hint_bg = cx.theme().background.opacity(0.82);
    let drop_border = cx.theme().primary;
    let drop_fg = cx.theme().foreground;
    let drop_muted = cx.theme().muted_foreground;
    div()
        .id("downloads-drop-target")
        .absolute()
        .inset_0()
        .drag_over::<ExternalPaths>(move |style, _, _, cx| {
            style
                .bg(drop_hint_bg)
                .border_2()
                .border_dashed()
                .border_color(drop_border)
                .rounded(cx.theme().radius_lg)
        })
        .child(
            div()
                .size_full()
                .invisible()
                .drag_over::<ExternalPaths>(|style, _, _, _| style.visible())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    v_flex()
                        .items_center()
                        .gap_2()
                        .px_8()
                        .py_6()
                        .rounded(cx.theme().radius_lg)
                        .bg(cx.theme().group_box)
                        .border_1()
                        .border_color(drop_border)
                        .child(
                            Icon::new(IconName::Download)
                                .large()
                                .text_color(drop_border),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(drop_fg)
                                .child(t("manage.downloads.drop.title")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(drop_muted)
                                .child(t("manage.downloads.drop.description")),
                        ),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
impl DownloadsView {
    pub(crate) fn queue_for_tests(&self) -> &QueuePresentation {
        &self.queue
    }

    pub(crate) fn summary_for_tests(&self, cx: &App) -> String {
        let app_status = models(cx).app_update.read(cx).status.clone();
        let (web, local_tasks) = {
            let d = models(cx).downloads.read(cx);
            (d.web.clone(), d.local_tasks.clone())
        };
        self.summary(&web, &local_tasks, None, &app_status)
    }

    pub(crate) fn set_install_disks_for_tests(&mut self, disks: Vec<irori_services::QueueDisk>) {
        self.install_disks = disks;
    }

    pub(crate) fn expand_telemetry_for_tests(&mut self) {
        self.telemetry_open = true;
    }

    pub(crate) fn set_disks_for_tests(&mut self, disks: Vec<irori_services::QueueDisk>) {
        self.disks = disks;
    }

    pub(crate) fn record_web_speed_for_tests(&mut self, speed: u64, bytes_done: u64) {
        self.speeds
            .record_combined(None, None, true, speed, bytes_done);
    }
}

mod artwork;
use artwork::artwork_result;

fn confirm_file_removal(
    key: &'static str,
    description: String,
    action: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    use irori_ui::settings_widgets::{ConfirmDialogSpec, open_confirm_dialog};
    open_confirm_dialog(
        ConfirmDialogSpec {
            id_prefix: "download-files",
            icon: IconName::Trash,
            title: if key == "manage.downloads.web.cancel_delete" {
                t("manage.downloads.removal.title")
            } else {
                t(key)
            },
            description: description.into(),
            confirm_label: if key == "manage.downloads.web.cancel_delete" {
                t("manage.downloads.removal.delete")
            } else {
                t(key)
            },
            danger: true,
        },
        action,
        window,
        cx,
    );
}

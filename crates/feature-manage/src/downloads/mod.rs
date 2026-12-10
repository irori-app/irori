//! The unified downloads page ([`Route::Downloads`](irori_ui::Route::Downloads)):
//! active download hero, queued installs and updates, game and component
//! updates, Irori self-update banner, offline files and finished history.

mod actions;
mod add_dialog;
mod add_dialog_parts;
mod history;
mod indicator;
mod queue;
mod sections;
mod space;
mod speed;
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

use std::{cell::Cell, collections::HashSet, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, ExternalPaths, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    Styled as _, Subscription, Task, Window, canvas, div, px, rems,
};
use irori_core::util::unix_now;
use irori_services::{AppUpdateStatus, SelfInstall, WebDownloadId, WebDownloadState};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::components::BrandMark;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models, navigate};

use crate::common::card;
use crate::{DOWNLOADS_CONTEXT, format};
pub(crate) use queue::{Estimates, HistoryFilter, QueuePresentation, Step};
use speed::{SPEED_SAMPLES, SpeedHistory};

/// Bordered card container without inner padding so list rows can stretch
/// flush with full-width hairlines between them.
pub(super) fn list_card(cx: &App) -> gpui_kit::Div {
    let theme = cx.theme();
    v_flex()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .bg(theme.secondary)
        .overflow_hidden()
}

/// The unified downloads and updates view: active transfer hero card,
/// drag-and-drop queue, game updates, component updates, Irori self-update
/// banner, offline files and filterable history.
///
/// Shows items of every store, including ZOOM, manually added apps and
/// redistributables. Observes downloads, library, components, app updates,
/// settings, art and status models.
pub struct DownloadsView {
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
                WebDownloadState::FetchingMetadata | WebDownloadState::Running => !web.paused,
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

    fn render_header(
        &self,
        checked_at: Option<u64>,
        checking: bool,
        app_update: &AppUpdateStatus,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (queue, web) = {
            let d = models(cx).downloads.read(cx);
            (d.queue.clone(), d.web.clone())
        };
        let active = self.queue.has_active() || !web.active.is_empty();
        let all_paused = self.all_active_paused(&web);
        let power_btn = when_done::power_menu_button(&queue, &web, cx);

        let mut primary_actions: Vec<AnyElement> = vec![
            Button::new("downloads-add")
                .debug_selector(|| "downloads-add".into())
                .small()
                .outline()
                .icon(IconName::Plus)
                .label(t("manage.downloads.add.button"))
                .on_click(|_, window, cx| open_add_download_dialog(None, window, cx))
                .into_any_element(),
        ];
        if self.pending_updates > 0 {
            primary_actions.push(
                Button::new("update-all")
                    .small()
                    .when(!all_paused, |b| b.primary())
                    .label(t_args(
                        "manage.downloads.update_all",
                        &[("count", &self.pending_updates.to_string())],
                    ))
                    .loading(self.queuing_updates)
                    .on_click(cx.listener(|this, _, window, cx| this.update_all(window, cx)))
                    .into_any_element(),
            );
        }
        if active {
            primary_actions.push(
                Button::new("toggle-pause")
                    .small()
                    .when(all_paused, |b| b.primary())
                    .when(!all_paused, |b| b.outline())
                    .icon(if all_paused {
                        IconName::Play
                    } else {
                        IconName::Pause
                    })
                    .label(if all_paused {
                        t("manage.downloads.resume")
                    } else {
                        t("manage.downloads.pause")
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_pause_all(cx)))
                    .into_any_element(),
            );
        }
        if let Some(power) = power_btn {
            primary_actions.push(power);
        }

        let mut utility_actions: Vec<AnyElement> = Vec::new();
        let check_btn = Button::new("updates-check")
            .small()
            .ghost()
            .icon(IconName::RefreshCw)
            .loading(checking)
            .on_click(cx.listener(|this, _, window, cx| this.check_now(window, cx)));
        let check_btn = if active {
            check_btn
                .tooltip(t("manage.updates.check_now"))
                .accessibility_label(t("manage.updates.check_now"))
        } else {
            check_btn.label(t("manage.updates.check_now"))
        };
        utility_actions.push(check_btn.into_any_element());
        utility_actions.push(
            Button::new("downloads-settings")
                .debug_selector(|| "downloads-settings".into())
                .small()
                .ghost()
                .icon(IconName::Settings)
                .tooltip(t("manage.downloads.settings"))
                .accessibility_label(t("manage.downloads.settings"))
                .on_click(|_, _, cx| navigate(Route::Settings("downloads".into()), cx))
                .into_any_element(),
        );

        let has_primary = !primary_actions.is_empty();
        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let status_dot = if active || self.running_components > 0 || self.pending_updates > 0 {
            theme.primary
        } else {
            theme.success
        };
        h_flex()
            .debug_selector(|| "downloads-header".into())
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_4()
            .gap_y_2()
            .child(
                h_flex()
                    .debug_selector(|| "downloads-title".into())
                    .flex_1()
                    .min_w(rems(12.))
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(rems(0.45))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(status_dot),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(muted)
                            .child(self.summary(&web, checked_at, app_update)),
                    ),
            )
            .child(
                h_flex()
                    .debug_selector(|| "downloads-header-actions".into())
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(primary_actions)
                    .when(has_primary, |row| {
                        row.child(div().w(px(1.)).h(rems(0.95)).mx_0p5().bg(border))
                    })
                    .children(utility_actions),
            )
    }

    /// Compact horizontal idle card shown above History/Files when nothing is
    /// downloading and no updates are pending, keeping the warm hearth mark and
    /// configured drive space pills visible post-download.
    fn render_idle_banner(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        card(cx)
            .id("downloads-idle-banner")
            .debug_selector(|| "downloads-idle-banner".into())
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_4()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .p_2p5()
                                    .rounded_full()
                                    .bg(theme.primary.opacity(0.10))
                                    .border_1()
                                    .border_color(theme.primary.opacity(0.18))
                                    .flex_shrink_0()
                                    .child(BrandMark::new(rems(2.5))),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_semibold()
                                            .child(t("manage.downloads.empty.title")),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(theme.muted_foreground)
                                            .child(t("manage.downloads.empty.description")),
                                    ),
                            ),
                    )
                    .children(space::render_compact_idle_pills(&self.install_disks, cx)),
            )
    }

    /// Cozy idle empty state with the static Irori bonfire mark (~72 px, 0%
    /// idle CPU), warm subtle halo, OS-neutral copy and configured drive pills.
    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .id("downloads-empty")
            .debug_selector(|| "downloads-empty".into())
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .child(
                div()
                    .p_5()
                    .rounded_full()
                    .bg(theme.primary.opacity(0.10))
                    .border_1()
                    .border_color(theme.primary.opacity(0.18))
                    .child(BrandMark::new(rems(4.5))),
            )
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(t("manage.downloads.empty.title")),
            )
            .child(
                div()
                    .max_w_96()
                    .text_sm()
                    .text_center()
                    .text_color(theme.muted_foreground)
                    .child(t("manage.downloads.empty.description")),
            )
            .children(space::render_idle_pills(&self.install_disks, cx))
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
        let current = self.render_current(window, cx);
        let telemetry = self.render_telemetry(window, cx);
        let web_active = self.render_web_active(cx);
        let (has_web_active, has_web_finished) = {
            let w = &m.downloads.read(cx).web;
            (!w.active.is_empty(), !w.finished.is_empty())
        };
        let game_updates = self.render_game_updates(games, cx);
        let component_updates = self.render_component_updates(&report, cx);
        let files = self.render_files(cx);

        let is_completely_idle = self.queue.is_empty()
            && !has_web_active
            && !has_web_finished
            && files.is_none()
            && game_updates.is_none()
            && component_updates.is_none()
            && irori.is_none();

        let show_idle_banner = !is_completely_idle
            && !self.queue.has_active()
            && !has_web_active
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
            let has_history = !self.queue.history.is_empty() || has_web_finished;
            let sections = v_flex()
                .gap_6()
                .when(!alerts.is_empty(), |d| {
                    d.child(v_flex().gap_3().children(alerts))
                })
                .when(show_idle_banner, |d| d.child(self.render_idle_banner(cx)))
                .children(irori)
                .children(current)
                .children(telemetry)
                .children(web_active)
                .when(!self.queue.waiting.is_empty(), |this| {
                    this.child(self.render_queue(cx))
                })
                .children(game_updates)
                .children(component_updates)
                .children(files)
                .when(has_history, |this| this.child(self.render_history(cx)));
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

        let drop_hint_bg = cx.theme().background.opacity(0.82);
        let drop_border = cx.theme().primary;
        let drop_fg = cx.theme().foreground;
        let drop_muted = cx.theme().muted_foreground;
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
                    .child(self.render_header(checked_at, checking, &app_status, cx))
                    .children(countdown.map(|c| when_done::countdown_banner(&c, cx))),
            )
            .child(body)
            .child(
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
                    ),
            )
    }
}

#[cfg(test)]
impl DownloadsView {
    pub(crate) fn queue_for_tests(&self) -> &QueuePresentation {
        &self.queue
    }

    pub(crate) fn summary_for_tests(&self, cx: &App) -> String {
        let app_status = models(cx).app_update.read(cx).status.clone();
        let web = models(cx).downloads.read(cx).web.clone();
        self.summary(&web, None, &app_status)
    }

    pub(crate) fn set_install_disks_for_tests(&mut self, disks: Vec<irori_services::QueueDisk>) {
        self.install_disks = disks;
    }

    pub(crate) fn set_disks_for_tests(&mut self, disks: Vec<irori_services::QueueDisk>) {
        self.disks = disks;
    }

    pub(crate) fn record_web_speed_for_tests(&mut self, speed: u64, bytes_done: u64) {
        self.speeds
            .record_combined(None, None, true, speed, bytes_done);
    }
}

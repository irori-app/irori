//! The downloads indicator outside the downloads page: the title bar's pill
//! (progress ring, percent, speed, how many more wait, and a panel with
//! pause and resume) and the sidebar's badge (the percent while a download
//! runs, else how many wait, else pending game and component updates).
//!
//! Each is its own small view that re-renders only when what it shows
//! changes: progress arrives a few times a second while downloading, and the
//! rest of the window doesn't redraw for it.

mod panel;

pub use panel::{DownloadsBadge, DownloadsPanel};

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Render, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, rems,
    transparent_black,
};
use irori_core::{GameId, InstallProgress};
use irori_services::{
    DownloadQueueSnapshot, LocalTaskSnapshot, PowerCountdown, WebDownloadSnapshot, WebDownloadState,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{Route, models, navigate};

use super::{open_add_download_dialog, when_done};
use crate::format;

/// One concurrently running store download surfaced in the title-bar popover.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActiveStoreIndicator {
    pub id: GameId,
    pub title: String,
    pub percent: Option<u8>,
    pub speed: Option<u64>,
}

/// What the indicators show, derived from the queue and the current
/// download's progress. Rates are rounded so a reading that changes only in
/// digits nobody sees doesn't redraw anything.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Indicator {
    /// Title of the download being worked on (running or paused).
    pub title: Option<String>,
    /// Whole percent done of the running download (or aggregate when multiple run).
    pub percent: Option<u8>,
    /// Download rate in bytes per second, rounded to 100 KiB/s.
    pub speed: Option<u64>,
    /// Seconds left of the running download, by the store's estimate,
    /// rounded to the minute past the first one.
    pub eta: Option<u64>,
    /// The queue (or its current download) is paused.
    pub paused: bool,
    /// True when at least one pausable store or web download is active.
    pub pausable: bool,
    /// Other active/transferring downloads running concurrently alongside the featured one.
    pub also_running: usize,
    /// Active local background tasks (prefix backups/restores/snapshots) beyond the featured item.
    pub local_also_running: usize,
    /// Downloads waiting in the queue (queued or paused) after the featured one.
    pub waiting: usize,
    /// Concurrently running store downloads (up to 3) for the title-bar popover.
    pub active_stores: Vec<ActiveStoreIndicator>,
    /// Unqueued game updates plus non-skipped component updates, shown on the
    /// sidebar badge when the download queue is idle.
    pub pending_updates: usize,
    /// The countdown to sleeping or powering off, once the queue is done.
    pub countdown: Option<PowerCountdown>,
}

/// The presentation state of [`DownloadsPill`] in the title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PillMode {
    Countdown,
    Running { percent: u8 },
    Paused,
    Active,
    Updates,
    Idle,
}

/// The rounding step of [`Indicator::speed`].
const SPEED_STEP: u64 = 100 * 1024;

impl Indicator {
    #[cfg(test)]
    pub fn new(
        queue: &DownloadQueueSnapshot,
        progress: Option<InstallProgress>,
        pending_updates: usize,
    ) -> Self {
        Self::from_snapshots(
            queue,
            &WebDownloadSnapshot::default(),
            progress,
            pending_updates,
        )
    }

    #[cfg(test)]
    pub fn from_snapshots(
        queue: &DownloadQueueSnapshot,
        web: &WebDownloadSnapshot,
        progress: Option<InstallProgress>,
        pending_updates: usize,
    ) -> Self {
        Self::from_all_snapshots(
            queue,
            web,
            &LocalTaskSnapshot::default(),
            progress,
            pending_updates,
        )
    }

    #[cfg(test)]
    pub fn from_all_snapshots(
        queue: &DownloadQueueSnapshot,
        web: &WebDownloadSnapshot,
        local_tasks: &LocalTaskSnapshot,
        progress: Option<InstallProgress>,
        pending_updates: usize,
    ) -> Self {
        Self::from_all_snapshots_with(queue, web, local_tasks, |_| progress, pending_updates)
    }

    pub fn from_all_snapshots_with(
        queue: &DownloadQueueSnapshot,
        web: &WebDownloadSnapshot,
        local_tasks: &LocalTaskSnapshot,
        progress_of: impl Fn(&GameId) -> Option<InstallProgress>,
        pending_updates: usize,
    ) -> Self {
        let store_paused = queue.is_all_paused();
        let running_stores: Vec<_> = if queue.paused {
            Vec::new()
        } else {
            queue.running().collect()
        };
        let store_current = running_stores.first().copied().or_else(|| queue.current());
        let store_running = running_stores.first().copied();
        let store_progress = store_running
            .and_then(|c| progress_of(&c.id))
            .unwrap_or_default();

        let (active_stores, store_speed, store_aggregate_pct) =
            panel::summarize_running_stores(&running_stores, &progress_of, SPEED_STEP);

        let web_item_running = |w: &irori_services::WebDownload| match w.state {
            WebDownloadState::Extracting | WebDownloadState::Installing => true,
            WebDownloadState::FetchingMetadata
            | WebDownloadState::CloudResolving
            | WebDownloadState::CloudCaching
            | WebDownloadState::Running => !web.paused,
            _ => false,
        };
        let web_all_paused = web.paused
            || (!web.active.is_empty()
                && web
                    .active
                    .iter()
                    .all(|w| w.state == WebDownloadState::Paused));
        let web_running = web
            .active
            .iter()
            .find(|w| !web.paused && w.state.is_network_active())
            .or_else(|| web.active.iter().find(|w| web_item_running(w)));
        let web_primary = web_running
            .or_else(|| {
                (!web_all_paused)
                    .then(|| {
                        web.active
                            .iter()
                            .find(|w| w.state != WebDownloadState::Paused)
                    })
                    .flatten()
            })
            .or_else(|| web.active.first());

        let local_running = local_tasks.current();
        let local_running_count = local_tasks.active.len();
        let pausable = !queue.active.is_empty() || !web.active.is_empty();
        let total_active = queue.active.len() + web.active.len() + local_running_count;
        let store_running_count = running_stores.len();
        let web_running_count = web.active.iter().filter(|w| web_item_running(w)).count();
        let dl_running = store_running_count + web_running_count;
        let total_running = dl_running + local_running_count;
        let combined_paused = if local_running_count > 0 && dl_running == 0 {
            false
        } else {
            match (!queue.active.is_empty(), !web.active.is_empty()) {
                (true, true) => store_paused && web_all_paused && web_running_count == 0,
                (true, false) => store_paused,
                (false, true) => web_all_paused && web_running_count == 0,
                (false, false) => false,
            }
        };

        let web_speed = if web_all_paused { 0 } else { web.total_speed };
        let combined_speed = store_speed.saturating_add(web_speed);

        let (title, percent, eta, featured_running, featured_is_local) =
            if let Some(cur) = store_running {
                (
                    Some(cur.title.clone()),
                    store_aggregate_pct,
                    store_progress.eta_secs,
                    true,
                    false,
                )
            } else if let Some(w) = web_running {
                let pct = (w.state == WebDownloadState::Running)
                    .then(|| {
                        w.progress_percent()
                            .map(|p| p.clamp(0.0, 100.0).floor() as u8)
                    })
                    .flatten();
                let eta = w.state.is_network_active().then_some(w.eta_secs).flatten();
                (Some(w.title.clone()), pct, eta, true, false)
            } else if let Some(lt) = local_running {
                (Some(lt.title.clone()), lt.percent, None, true, true)
            } else if let Some(cur) = store_current {
                (Some(cur.title.clone()), None, None, false, false)
            } else if let Some(w) = web_primary {
                (Some(w.title.clone()), None, None, false, false)
            } else {
                (None, None, None, false, false)
            };

        let (also_running, local_also_running, waiting) = if featured_running {
            let extra_dl = if featured_is_local {
                dl_running
            } else {
                dl_running.saturating_sub(1)
            };
            let extra_local = if featured_is_local {
                local_running_count.saturating_sub(1)
            } else {
                local_running_count
            };
            (
                extra_dl,
                extra_local,
                total_active.saturating_sub(total_running),
            )
        } else {
            (
                0,
                local_running_count,
                total_active.saturating_sub(usize::from(title.is_some())),
            )
        };

        Self {
            title,
            percent,
            speed: (combined_speed > 0).then(|| (combined_speed / SPEED_STEP).max(1) * SPEED_STEP),
            eta: eta
                .filter(|s| *s > 0)
                .map(|s| if s > 60 { s.div_ceil(60) * 60 } else { s }),
            paused: combined_paused,
            pausable,
            also_running,
            local_also_running,
            waiting,
            active_stores,
            pending_updates,
            countdown: queue.countdown,
        }
    }

    /// Anything to show: a download running, paused or waiting.
    pub fn is_active(&self) -> bool {
        self.title.is_some()
            || self.also_running > 0
            || self.local_also_running > 0
            || self.waiting > 0
    }

    /// Visual presentation mode of the title bar's [`DownloadsPill`].
    pub(crate) fn pill_mode(&self) -> PillMode {
        if self.countdown.is_some() {
            PillMode::Countdown
        } else if let Some(percent) = self.percent {
            PillMode::Running { percent }
        } else if self.paused && self.title.is_some() {
            PillMode::Paused
        } else if self.is_active() {
            PillMode::Active
        } else if self.pending_updates > 0 {
            PillMode::Updates
        } else {
            PillMode::Idle
        }
    }

    /// Secondary status text for concurrent transfers and queued items in the
    /// downloads popover (empty when only the featured item exists).
    pub(crate) fn secondary_summary(&self) -> Option<SharedString> {
        let mut parts: Vec<SharedString> = Vec::new();
        if self.also_running > 0 {
            let count = self.also_running.to_string();
            parts.push(if self.also_running == 1 {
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
        if self.local_also_running > 0 {
            let count = self.local_also_running.to_string();
            parts.push(if self.local_also_running == 1 {
                t_args("manage.downloads.local.active_one", &[("count", &count)])
            } else {
                t_args("manage.downloads.local.active_other", &[("count", &count)])
            });
        }
        if self.waiting > 0 {
            let count = self.waiting.to_string();
            parts.push(if self.waiting == 1 {
                t_args("manage.downloads.summary.waiting_one", &[("count", &count)])
            } else {
                t_args(
                    "manage.downloads.summary.waiting_other",
                    &[("count", &count)],
                )
            });
        }
        (!parts.is_empty()).then(|| parts.join(" · ").into())
    }

    /// The sidebar badge: the percent of the running download, else how
    /// many downloads are in the queue, else pending updates when idle.
    pub fn badge(&self) -> Option<String> {
        if let Some(p) = self.percent {
            return Some(format!("{p}%"));
        }
        let queued = self.also_running + self.waiting + usize::from(self.title.is_some());
        if queued > 0 {
            return Some(queued.to_string());
        }
        (self.pending_updates > 0).then(|| self.pending_updates.to_string())
    }

    /// Read the indicator from the models.
    fn now(cx: &App) -> Self {
        let m = models(cx);
        let dl = m.downloads.read(cx);
        let queue = &dl.queue;
        let web = &dl.web;
        let statuses = m.statuses.read(cx);
        let pending_games = m
            .library
            .read(cx)
            .updates
            .iter()
            .filter(|id| !queue.active.iter().any(|i| &i.id == *id))
            .count();
        let pending_components = m.components.read(cx).report.pending().count();
        let pending_app = usize::from(m.app_update.read(cx).status.has_update());
        Self::from_all_snapshots_with(
            queue,
            web,
            &dl.local_tasks,
            |id| statuses.get(id).and_then(|s| s.progress),
            pending_games + pending_components + pending_app,
        )
    }
}

/// Follow the queue, statuses and update models, redrawing the view only when
/// its indicator changed.
fn follow<V: 'static>(cx: &mut Context<V>, get: fn(&mut V) -> &mut Indicator) -> Vec<Subscription> {
    let m = models(cx).clone();
    let refresh = move |this: &mut V, cx: &mut Context<V>| {
        let now = Indicator::now(cx);
        let slot = get(this);
        if *slot != now {
            *slot = now;
            cx.notify();
        }
    };
    vec![
        cx.observe(&m.downloads, move |this, _, cx| refresh(this, cx)),
        cx.observe(&m.statuses, move |this, _, cx| refresh(this, cx)),
        cx.observe(&m.library, move |this, _, cx| refresh(this, cx)),
        cx.observe(&m.components, move |this, _, cx| refresh(this, cx)),
        cx.observe(&m.app_update, move |this, _, cx| refresh(this, cx)),
    ]
}

/// The title bar's downloads pill. A click opens a panel with the current
/// download, pause or resume, and the way to the downloads page.
pub struct DownloadsPill {
    state: Indicator,
    open: bool,
    /// Redraws the countdown every second while it runs.
    tick: Option<Task<()>>,
    panel: Entity<DownloadsPanel>,
    _subscriptions: Vec<Subscription>,
}

impl DownloadsPill {
    pub fn new(cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let pill = cx.entity().downgrade();
        let close: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            let _ = pill.update(cx, |this, cx| {
                this.open = false;
                cx.notify();
            });
        });
        let panel = cx.new(|cx| DownloadsPanel::new(close, cx));
        Self {
            state: Indicator::now(cx),
            open: false,
            tick: None,
            panel,
            _subscriptions: follow(cx, |this: &mut Self| &mut this.state),
        }
    }
}

/// Keep `tick` redrawing the view every second while `counting`.
fn sync_tick<V: 'static>(tick: &mut Option<Task<()>>, counting: bool, cx: &mut Context<V>) {
    if !counting {
        *tick = None;
    } else if tick.is_none() {
        *tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(when_done::COUNTDOWN_TICK)
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }
}

type PillClickHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Custom pill trigger for [`DownloadsPill`] so it renders exact theme-token
/// fills and hover states matching `open-palette` without `ButtonCustomVariant`
/// mixing translucent alpha or clobbering the pill border on hover.
#[derive(IntoElement)]
struct PillTrigger {
    selected: bool,
    compact_icon: bool,
    bg: Hsla,
    hover_bg: Hsla,
    fg: Hsla,
    hover_fg: Hsla,
    border: Hsla,
    hover_border: Hsla,
    tooltip: SharedString,
    content: AnyElement,
    on_click: Option<PillClickHandler>,
}

impl Selectable for PillTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for PillTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (bg, fg, border) = if self.selected {
            (self.hover_bg, self.hover_fg, self.hover_border)
        } else {
            (self.bg, self.fg, self.border)
        };
        let hover_bg = self.hover_bg;
        let hover_fg = self.hover_fg;
        let hover_border = self.hover_border;
        let tooltip = self.tooltip;
        h_flex()
            .id("title-downloads")
            .keyboard_focusable(cx)
            .h(rems(2.0))
            .when_else(
                self.compact_icon,
                |el| el.w(rems(2.0)).flex_shrink_0(),
                |el| el.px_2p5().min_w_0().flex_shrink(1.),
            )
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(bg)
            .text_color(fg)
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .hover(move |s| {
                s.bg(hover_bg)
                    .border_color(hover_border)
                    .text_color(hover_fg)
            })
            .when_some(self.on_click, |el, handler| {
                el.on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, window, cx| handler(window, cx))
            })
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .child(self.content)
    }
}

fn render_pill_content(
    mode: PillMode,
    s: &Indicator,
    more: Option<gpui_kit::Div>,
    primary: Hsla,
    muted: Hsla,
    warning: Hsla,
) -> AnyElement {
    match mode {
        PillMode::Countdown => h_flex()
            .min_w_0()
            .gap_1p5()
            .items_center()
            .text_color(warning)
            .child(Icon::new(IconName::Power).size(rems(1.05)).flex_shrink_0())
            .children(s.countdown.map(|c| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .child(when_done::countdown_text(&c, Instant::now()))
            }))
            .into_any_element(),
        PillMode::Running { percent } => h_flex()
            .debug_selector(|| "title-downloads-running".into())
            .min_w_0()
            .gap_1p5()
            .items_center()
            .child(
                div()
                    .debug_selector(|| "title-download-progress".into())
                    .flex_shrink_0()
                    .child(
                        ProgressCircle::new("title-download-progress")
                            .value(f32::from(percent))
                            .color(primary)
                            .flex_shrink_0(),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .child(format!("{percent}%")),
            )
            .children(s.speed.map(|speed| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(muted)
                    .child(format::rate(Some(speed)))
            }))
            .children(more)
            .into_any_element(),
        PillMode::Paused => h_flex()
            .min_w_0()
            .gap_1p5()
            .items_center()
            .child(
                Icon::new(IconName::CirclePause)
                    .size(rems(1.05))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .child(t("manage.downloads.summary.paused")),
            )
            .children(more)
            .into_any_element(),
        PillMode::Active => h_flex()
            .gap_1p5()
            .items_center()
            .child(
                Icon::new(IconName::Download)
                    .size(rems(1.1))
                    .flex_shrink_0(),
            )
            .children(more)
            .into_any_element(),
        PillMode::Updates => h_flex()
            .gap_1p5()
            .items_center()
            .child(
                Icon::new(IconName::Download)
                    .size(rems(1.1))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .debug_selector(|| "title-downloads-update-dot".into())
                    .flex_shrink_0()
                    .size(rems(0.45))
                    .rounded_full()
                    .bg(primary),
            )
            .into_any_element(),
        PillMode::Idle => Icon::new(IconName::Download)
            .size(rems(1.2))
            .into_any_element(),
    }
}

impl Render for DownloadsPill {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        sync_tick(&mut self.tick, self.state.countdown.is_some(), cx);
        let s = &self.state;
        let mode = s.pill_mode();
        let theme = cx.theme();
        let dark = theme.mode.is_dark();
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let idle_ghost = mode == PillMode::Idle;
        let border = if idle_ghost {
            transparent_black()
        } else {
            theme.border.opacity(0.45)
        };
        let hover_border = if idle_ghost {
            transparent_black()
        } else {
            theme.border.opacity(0.85)
        };
        let tooltip: SharedString = match mode {
            PillMode::Running { percent } => match &s.title {
                Some(title) => t_args(
                    "manage.downloads.pill.progress",
                    &[("title", title), ("percent", &percent.to_string())],
                ),
                None => t("manage.downloads.pill.title"),
            },
            PillMode::Paused => t("manage.downloads.pill.paused"),
            PillMode::Updates => {
                let count = s.pending_updates.to_string();
                if s.pending_updates == 1 {
                    t("manage.downloads.summary.updates_one")
                } else {
                    t_args(
                        "manage.downloads.summary.updates_other",
                        &[("count", &count)],
                    )
                }
            }
            PillMode::Idle => t("manage.downloads.add.title"),
            _ => t("manage.downloads.pill.title"),
        };
        let extra = s.also_running + s.waiting;
        let more = (extra > 0).then(|| {
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(muted)
                .child(format!("+{extra}"))
        });
        let hover_fg = theme.foreground;
        let (pill_bg, pill_hover, pill_fg) = match mode {
            PillMode::Countdown
            | PillMode::Running { .. }
            | PillMode::Paused
            | PillMode::Active => {
                if dark {
                    (theme.secondary, theme.secondary_hover, theme.foreground)
                } else {
                    (theme.background, theme.popover, theme.foreground)
                }
            }
            PillMode::Updates => {
                if dark {
                    (
                        theme.secondary.opacity(0.72),
                        theme.secondary,
                        theme.foreground,
                    )
                } else {
                    (
                        theme.background.opacity(0.78),
                        theme.background,
                        theme.foreground,
                    )
                }
            }
            PillMode::Idle => (
                transparent_black(),
                irori_ui::surface::hover_wash(cx),
                theme.muted_foreground,
            ),
        };
        let content = render_pill_content(mode, s, more, primary, muted, cx.theme().warning);
        let direct_action: Option<PillClickHandler> = match mode {
            PillMode::Idle => Some(Rc::new(|window, cx| {
                open_add_download_dialog(None, window, cx)
            })),
            PillMode::Updates => Some(Rc::new(|_, cx| navigate(Route::Downloads, cx))),
            _ => None,
        };
        let trigger = PillTrigger {
            selected: direct_action.is_none() && self.open,
            compact_icon: direct_action.is_some() && idle_ghost,
            bg: pill_bg,
            hover_bg: pill_hover,
            fg: pill_fg,
            hover_fg,
            border,
            hover_border,
            tooltip,
            content,
            on_click: direct_action,
        };
        if trigger.on_click.is_some() {
            return trigger.into_any_element();
        }
        let pill = cx.entity().downgrade();
        let panel = self.panel.clone();
        Popover::new("title-downloads-popover")
            .appearance(false)
            .anchor(gpui_kit::Anchor::TopRight)
            .open(self.open)
            .on_open_change(move |open, _, cx| {
                let open = *open;
                let _ = pill.update(cx, |this, cx| {
                    this.open = open;
                    cx.notify();
                });
            })
            .trigger(trigger)
            .content(move |_, _, cx| irori_ui::surface::popover_frame(panel.clone(), cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;

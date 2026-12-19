//! Settings -> Logs diagnostic hub: `PageHeader("Logs")` with visible labeled
//! logging settings, `Share` and secondary actions menu, responsive sources rail
//! (collapsing to a clean top source picker on Steam Deck / narrow windows),
//! and the shared [`LogViewer`].

mod sources;

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, Paths, task::spawn_blocking};
use irori_ui::components::PageHeader;
use irori_ui::i18n::t;
pub use irori_ui::log_viewer::{LogViewer, LogViewerOptions};
use irori_ui::style::{KeyboardFocusable as _, visible_size};
use irori_ui::{UiColors, backend, models};

use crate::widgets::{CAPSULE_RADIUS, ConfirmDialogSpec, open_confirm_dialog};
use sources::{LogSource, SourceKind, scan_sources, severity_badge};

/// Width of the Settings navigation sidebar (`view/sidebar.rs`).
const SETTINGS_SIDEBAR_REM: f32 = 15.;
/// Minimum usable panel width (after subtracting the Settings sidebar) to show
/// the left sources rail alongside [`LogViewer`] without cramping. Collapses to
/// the top picker on Steam Deck (`1280x800`), stays visible on `16:9` and `21:9`.
const MIN_RAIL_PANEL_REM: f32 = 58.;

/// Whether the left sources rail should appear beside [`LogViewer`].
pub(crate) fn should_show_sources_rail(visible_width: Pixels, rem_size: Pixels) -> bool {
    visible_width - rem_size * SETTINGS_SIDEBAR_REM >= rem_size * MIN_RAIL_PANEL_REM
}

fn severity_pill((text, bg, fg): (SharedString, Hsla, Hsla)) -> gpui_kit::Div {
    div()
        .flex_shrink_0()
        .px_1p5()
        .py_0p5()
        .rounded_full()
        .bg(bg.opacity(0.15))
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .child(text)
}

/// Settings -> Logs page: diagnostic hub with sources rail and unified viewer.
pub struct LogsHubView {
    viewer: Entity<LogViewer>,
    sources: Vec<LogSource>,
    active: usize,
    _subscriptions: Vec<Subscription>,
}

impl LogsHubView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = LogSource::app_current();
        let viewer = cx.new(|cx| {
            LogViewer::new(
                initial.path.clone(),
                initial.upload_name.clone(),
                LogViewerOptions {
                    compact: false,
                    show_header_actions: false,
                    game_id: None,
                },
                window,
                cx,
            )
        });
        let settings = models(cx).settings.clone();
        let statuses = models(cx).statuses.clone();
        let subs = vec![
            cx.observe(&viewer, |_, _, cx| cx.notify()),
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe_in(&statuses, window, |this, _, window, cx| {
                this.refresh_sources(window, cx);
            }),
        ];
        Self {
            viewer,
            sources: vec![initial],
            active: 0,
            _subscriptions: subs,
        }
    }

    /// Start watching the active log and refresh the sidebar sources off the UI thread.
    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.viewer.update(cx, |v, cx| v.start(window, cx));
        self.refresh_sources(window, cx);
    }

    /// Stop watching when leaving Settings -> Logs.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.viewer.update(cx, |v, _| v.stop());
    }

    fn refresh_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = Paths::get();
        let logs_dir = paths.logs_dir();
        let app_log = paths.launcher_log_file();
        let mut game_map: HashMap<PathBuf, (GameId, SharedString, bool)> = HashMap::new();
        for game in &models(cx).library.read(cx).snapshot.games {
            let id = game.id();
            let title: SharedString = game.title.clone().into();
            game_map.insert(paths.game_log_file(&id), (id.clone(), title.clone(), false));
            game_map.insert(paths.operation_log_file(&id), (id, title, true));
        }

        let app_current_label = t("settings.logs.source.app_current");
        let app_prev_label = t("settings.logs.source.app_previous");
        let install_sub = t("settings.logs.source.game_install");

        let task = irori_ui::run(cx, async move {
            let list = spawn_blocking(move || {
                scan_sources(
                    &logs_dir,
                    &app_log,
                    &game_map,
                    app_current_label,
                    app_prev_label,
                    install_sub,
                )
            })
            .await
            .unwrap_or_default();
            Ok(list)
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(sources) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let prev_path = this.sources.get(this.active).map(|s| s.path.clone());
                if !sources.is_empty() {
                    this.sources = sources;
                    this.active = prev_path
                        .and_then(|p| this.sources.iter().position(|s| s.path == p))
                        .unwrap_or(0);
                    this.sync_viewer_to_active(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_source(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.sources.len() || ix == self.active {
            return;
        }
        self.active = ix;
        self.sync_viewer_to_active(window, cx);
        cx.notify();
    }

    fn sync_viewer_to_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(src) = self.sources.get(self.active) else {
            return;
        };
        let (path, upload_name, game_id) =
            (src.path.clone(), src.upload_name.clone(), src.game_id());
        self.viewer.update(cx, |v, cx| {
            v.set_source(path, upload_name, game_id, window, cx);
        });
    }

    fn confirm_delete_crash(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "delete-crash-report",
                icon: IconName::Trash,
                title: t("settings.crash.delete"),
                description: t("settings.crash.delete_confirm"),
                confirm_label: t("settings.crash.delete"),
                danger: true,
            },
            move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.delete_crash(path.clone(), window, cx));
            },
            window,
            cx,
        );
    }

    fn delete_crash(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let logs_dir = Paths::get().logs_dir();
        let task = irori_ui::run(cx, async move {
            spawn_blocking(move || irori_core::crash::delete_report(&logs_dir, &path))
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(()) => this.refresh_sources(window, cx),
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}")).title(t("settings.crash.delete_failed")),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn render_source_picker_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let active = self.sources.get(self.active);
        let active_icon = active.map_or(IconName::Terminal, LogSource::icon);
        let active_title = active
            .map(|s| s.title.clone())
            .unwrap_or_else(|| t("settings.logs.source.app_current"));
        let active_sub = active.and_then(|s| s.subtitle.clone());
        let active_badge = active
            .and_then(|s| severity_badge(&s.summary, c.danger, c.danger_fg, c.warning, c.warn_fg));

        let hub = cx.entity().clone();
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(
                Button::new("hub-source-picker-btn")
                    .debug_selector(|| "hub-source-picker-btn".into())
                    .small()
                    .outline()
                    .rounded(CAPSULE_RADIUS)
                    .max_w_full()
                    .accessibility_label(active_title.clone())
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(active_icon)
                                    .xsmall()
                                    .flex_shrink_0()
                                    .text_color(c.muted),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .font_medium()
                                    .truncate()
                                    .child(active_title),
                            )
                            .when_some(active_sub, |row, sub| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(c.muted)
                                        .child(sub),
                                )
                            })
                            .when_some(active_badge, |row, b| row.child(severity_pill(b)))
                            .child(
                                Icon::new(IconName::ChevronDown)
                                    .xsmall()
                                    .flex_shrink_0()
                                    .text_color(c.muted),
                            ),
                    )
                    .dropdown_menu(move |mut menu, _, cx| {
                        let (sources, active_ix) = {
                            let h = hub.read(cx);
                            (h.sources.clone(), h.active)
                        };
                        for (ix, src) in sources.into_iter().enumerate() {
                            let label = match &src.subtitle {
                                Some(sub) => format!("{} ({sub})", src.title),
                                None => src.title.to_string(),
                            };
                            let hub = hub.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label)
                                    .icon(src.icon())
                                    .checked(ix == active_ix)
                                    .on_click(move |_, window, cx| {
                                        hub.update(cx, |h, cx| h.select_source(ix, window, cx));
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .into_any_element()
    }

    fn render_log_settings_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let logs_enabled = !models(cx).settings.read(cx).app.disable_logs;
        let c = UiColors::of(cx);
        let label = t("settings.logs.logging_button");
        Button::new("hub-log-settings")
            .debug_selector(|| "hub-log-settings".into())
            .small()
            .outline()
            .rounded(CAPSULE_RADIUS)
            .accessibility_label(label.clone())
            .tooltip(t("settings.group.logging"))
            .when(!logs_enabled, |b| b.border_color(c.warning.opacity(0.55)))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::new(IconName::SlidersHorizontal).xsmall())
                    .child(div().text_xs().font_medium().child(label))
                    .when(!logs_enabled, |r| {
                        r.child(div().flex_none().size_1p5().rounded_full().bg(c.warning))
                    })
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .xsmall()
                            .text_color(c.muted),
                    ),
            )
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let (logs_enabled, show_on_launch) = {
                    let app = &models(cx).settings.read(cx).app;
                    (!app.disable_logs, app.show_log_on_launch)
                };
                let launch_label = if logs_enabled {
                    t("settings.field.show_log_on_launch.label")
                } else {
                    t("settings.logs.show_on_launch_disabled")
                };
                menu.item(
                    PopupMenuItem::new(t("settings.logs.write_diagnostic"))
                        .checked(logs_enabled)
                        .on_click(|_, _, cx| {
                            backend(cx)
                                .settings
                                .update_app(|s| s.disable_logs = !s.disable_logs);
                        }),
                )
                .item(
                    PopupMenuItem::new(launch_label)
                        .checked(logs_enabled && show_on_launch)
                        .disabled(!logs_enabled)
                        .on_click(|_, _, cx| {
                            backend(cx).settings.update_app(|s| {
                                if !s.disable_logs {
                                    s.show_log_on_launch = !s.show_log_on_launch;
                                }
                            });
                        }),
                )
            })
            .into_any_element()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let actions = self
            .viewer
            .update(cx, |v, cx| v.render_header_actions("hub", cx));
        PageHeader::new(t("settings.page.logs"))
            .action(self.render_log_settings_menu(cx))
            .action(actions)
    }

    fn render_sources_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (active_bg, hover_bg, radius, radius_lg) = {
            let th = cx.theme();
            (th.list_active, th.list_hover, th.radius, th.radius_lg)
        };

        let (mut app_items, mut crash_items, mut game_items) = (Vec::new(), Vec::new(), Vec::new());
        for (ix, src) in self.sources.iter().enumerate() {
            match src.kind {
                SourceKind::AppCurrent | SourceKind::AppPrevious => app_items.push((ix, src)),
                SourceKind::Crash => crash_items.push((ix, src)),
                SourceKind::Game(_) => game_items.push((ix, src)),
            }
        }

        let groups = [
            (IconName::Terminal, t("settings.logs.group.app"), app_items),
            (
                IconName::TriangleAlert,
                t("settings.logs.group.crashes"),
                crash_items,
            ),
            (
                IconName::Gamepad2,
                t("settings.logs.group.games"),
                game_items,
            ),
        ];

        let mut first = true;
        let mut rail = v_flex()
            .id("logs-sources-rail")
            .debug_selector(|| "logs-sources-rail".into())
            .w(rems(13.5))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .p_2()
            .gap_1()
            .rounded(radius_lg)
            .border_1()
            .border_color(c.hairline)
            .bg(c.muted_bg.opacity(0.55))
            .overflow_y_scrollbar();

        for (icon, title, items) in groups {
            if items.is_empty() {
                continue;
            }
            let is_first = std::mem::replace(&mut first, false);
            rail = rail.child(
                v_flex()
                    .gap_0p5()
                    .when(!is_first, |v| v.pt_2())
                    .child(
                        h_flex()
                            .px_2()
                            .pb_0p5()
                            .gap_1p5()
                            .items_center()
                            .child(Icon::new(icon).xsmall().text_color(c.muted))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.muted)
                                    .child(title),
                            ),
                    )
                    .children(items.into_iter().map(|(ix, src)| {
                        let badge = severity_badge(
                            &src.summary,
                            c.danger,
                            c.danger_fg,
                            c.warning,
                            c.warn_fg,
                        );
                        h_flex()
                            .id(ElementId::Name(format!("log-src-{}", src.id).into()))
                            .w_full()
                            .px_2()
                            .py_1p5()
                            .gap_2()
                            .items_center()
                            .rounded(radius)
                            .cursor_pointer()
                            .keyboard_focusable(cx)
                            .when(ix == self.active, |d| d.bg(active_bg))
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_source(ix, window, cx);
                            }))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .truncate()
                                            .child(src.title.clone()),
                                    )
                                    .when_some(src.subtitle.clone(), |col, sub| {
                                        col.child(
                                            div()
                                                .text_xs()
                                                .text_color(c.muted)
                                                .truncate()
                                                .child(sub),
                                        )
                                    }),
                            )
                            .when_some(badge, |r, b| r.child(severity_pill(b)))
                    })),
            );
        }
        rail.into_any_element()
    }

    fn render_crash_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let src = self.sources.get(self.active)?;
        let SourceKind::Crash = src.kind else {
            return None;
        };
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
        let (review_path, delete_path) = (src.path.clone(), src.path.clone());
        Some(
            h_flex()
                .w_full()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .rounded(radius)
                .border_1()
                .border_color(c.warning.opacity(0.4))
                .bg(c.warning.opacity(0.1))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .text_color(c.warn_fg),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .truncate()
                        .child(t("settings.crash.recent_help")),
                )
                .child(
                    Button::new("hub-crash-review")
                        .xsmall()
                        .outline()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.crash.review_action"))
                        .on_click(move |_, window, cx| {
                            crate::open_crash_report_sheet(review_path.clone(), window, cx);
                        }),
                )
                .child(
                    Button::new("hub-crash-delete")
                        .xsmall()
                        .ghost()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Trash)
                        .accessibility_label(t("settings.crash.delete"))
                        .tooltip(t("settings.crash.delete"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_delete_crash(delete_path.clone(), window, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}

impl Render for LogsHubView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let show_rail = should_show_sources_rail(visible_size(window).width, window.rem_size());
        let picker =
            (!show_rail && self.sources.len() > 1).then(|| self.render_source_picker_bar(cx));
        v_flex()
            .id("logs-hub")
            .size_full()
            .min_h_0()
            .min_w_0()
            .gap_3()
            .child(self.render_header(cx))
            .children(picker)
            .child(
                h_flex()
                    .flex_1()
                    .items_stretch()
                    .min_h_0()
                    .min_w_0()
                    .gap_3()
                    .when(show_rail, |row| row.child(self.render_sources_rail(cx)))
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .min_h_0()
                            .min_w_0()
                            .gap_2()
                            .children(self.render_crash_bar(cx))
                            .child(
                                v_flex()
                                    .debug_selector(|| "logs-hub-viewer".into())
                                    .flex_1()
                                    .size_full()
                                    .min_h_0()
                                    .min_w_0()
                                    .child(self.viewer.clone()),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::*;

    #[test]
    fn rail_collapses_on_steam_deck_and_expands_on_desktop_widescreen() {
        let rem = px(18.);
        // Steam Deck 1280x800 (with and without 40px CSD shadow): usable panel < 58 rem.
        assert!(!should_show_sources_rail(px(1240.), rem));
        assert!(!should_show_sources_rail(px(1280.), rem));
        // Standard 1440x900, 16:9 1920x1080, and 21:9 2560x1080: usable panel >= 58 rem.
        assert!(should_show_sources_rail(px(1400.), rem));
        assert!(should_show_sources_rail(px(1880.), rem));
        assert!(should_show_sources_rail(px(2520.), rem));
    }
}

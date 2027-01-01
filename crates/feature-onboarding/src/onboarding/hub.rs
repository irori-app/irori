//! "Getting started": a checklist to come back to after onboarding, from
//! the sidebar badge, Settings -> About, the command palette, onboarding's
//! last page, and the empty library. Three steps count towards its progress,
//! each ticking itself from what the library and settings already say:
//!
//! - **Your games**: the library has a game. Store logins, emulation setup,
//!   other launchers found here, and the usual ROM folders are offered in place.
//! - **Your look**: the layout, density, accent or theme differs from the
//!   defaults, or the user said the defaults suit them.
//! - **While you play**: one of the switches is on (in-game overlay, replay
//!   buffer, save backups after playing, staying in the tray), or the user
//!   said none is wanted.
//!
//! Tips follow and don't count. Every switch writes the setting at once,
//! as Settings does. What the user said (and whether the sidebar shortcut was
//! dismissed) is kept in `getting-started.json` in the state folder.

use std::path::PathBuf;

use irori_services_backups::BackupsServiceExt as _;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_core::Paths;
use irori_core_io::json_store;
use irori_settings_schema::settings::{AppSettings, UiPrefs};
use irori_ui::components::{Pill, divided_stack};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::theme::UiColors;
use irori_ui::{Route, models, navigate};
use serde::{Deserialize, Serialize};

use super::launchers::{self, Imports, Launcher, import_status_tonal};
use super::{icon_badge, inset_bg, outline_pill, tonal_accent};
use crate::common::{PILL, backend_op, info_tip, row_between};

/// What the user said in the checklist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HubState {
    /// The user acted on bringing games in (stores or emulation).
    #[serde(default)]
    pub games: bool,
    /// The look is as wanted, defaults included.
    #[serde(default)]
    pub look: bool,
    /// No switch for playing is wanted.
    #[serde(default)]
    pub play: bool,
    /// The user dismissed the sidebar Getting started shortcut.
    #[serde(default)]
    pub dismissed: bool,
}

fn state_file() -> PathBuf {
    Paths::get().state_dir().join("getting-started.json")
}

/// Shared reactive state loaded once off the UI thread so the sidebar badge
/// and the Getting started dialog stay in sync with zero disk I/O in `render`.
pub(super) struct HubModel {
    pub(super) loaded: bool,
    pub(super) state: HubState,
}

struct HubModelHandle(Entity<HubModel>);
impl Global for HubModelHandle {}

pub(super) fn hub_model(cx: &mut App) -> Entity<HubModel> {
    if let Some(h) = cx.try_global::<HubModelHandle>() {
        return h.0.clone();
    }
    let entity = cx.new(|_| HubModel {
        loaded: false,
        state: HubState::default(),
    });
    cx.set_global(HubModelHandle(entity.clone()));
    let b = irori_ui::backend(cx);
    let read = irori_ui::run(cx, async move {
        Ok(
            b.spawn_blocking(|| json_store::read_or_default::<HubState>(&state_file()))
                .await?,
        )
    });
    let weak = entity.downgrade();
    cx.spawn(async move |cx| {
        let state = read.await.unwrap_or_default();
        let _ = weak.update(cx, |m, cx| {
            if !m.loaded {
                m.state = state;
                m.loaded = true;
                cx.notify();
            }
        });
    })
    .detach();
    entity
}

pub(super) fn update_hub_state(change: impl FnOnce(&mut HubState), cx: &mut App) {
    let model = hub_model(cx);
    let state = model.update(cx, |m, cx| {
        m.loaded = true;
        change(&mut m.state);
        cx.notify();
        m.state
    });
    backend_op(cx, move |_| {
        if let Err(e) = json_store::write(&state_file(), &state) {
            tracing::warn!("saving Getting started: {e:#}");
        }
    });
}

/// Whether the look differs from what a new Irori shows.
pub(crate) fn look_changed(ui: &UiPrefs) -> bool {
    let defaults = UiPrefs::default();
    ui.library_layout != defaults.library_layout
        || ui.density != defaults.density
        || ui.accent_color != defaults.accent_color
        || ui.theme_name != defaults.theme_name
        || ui.theme != defaults.theme
}

/// Whether one of the switches for playing is on.
pub(crate) fn play_switched(app: &AppSettings) -> bool {
    app.overlay.enabled
        || (cfg!(target_os = "linux") && app.game.replay.enabled)
        || app.game.ludusavi_auto_backup
        || app.exit_to_tray
}

/// Steps done and steps in all.
pub(crate) fn progress(has_games: bool, app: &AppSettings, state: HubState) -> (usize, usize) {
    let done = [
        has_games || state.games,
        state.look || look_changed(&app.ui),
        state.play || play_switched(app),
    ];
    (done.iter().filter(|d| **d).count(), done.len())
}

/// Whether the discreet sidebar shortcut should show.
pub(crate) fn sidebar_shortcut_visible(
    loaded: bool,
    has_games: bool,
    app: &AppSettings,
    state: HubState,
) -> bool {
    if !loaded || state.dismissed {
        return false;
    }
    let (done, total) = progress(has_games, app, state);
    done < total
}

/// Maximum height for the scrollable steps region so the Getting started dialog
/// stays inside the visible window (accounting for dialog margins, title,
/// progress header, and footer button) and grows in available room as the
/// interface size shrinks.
fn max_steps_height(visible_height: Pixels, dialog_margin: Pixels, rem: Pixels) -> Pixels {
    (visible_height - dialog_margin * 2. - rem * 12.).max(rem * 10.)
}

/// Open the checklist.
pub fn open_getting_started(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let view = cx.new(|cx| GettingStarted::new(window, cx));
    irori_ui::components::open_dialog(window, cx, move |d, window, _| {
        d.title(t("manage.hub.title"))
            .width(window.rem_size() * 32.)
            .child(view.clone())
    });
}

pub use super::hub_badge::GettingStartedBadge;

#[cfg(test)]
pub(crate) fn hub_state_for_tests(cx: &App) -> HubState {
    cx.try_global::<HubModelHandle>()
        .map(|h| h.0.read(cx).state)
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn reset_hub_state_for_tests(cx: &mut App) {
    let model = hub_model(cx);
    model.update(cx, |m, cx| {
        m.loaded = true;
        m.state = HubState::default();
        cx.notify();
    });
}

pub(crate) struct GettingStarted {
    hub: Entity<HubModel>,
    launchers: Imports,
    expanded: std::collections::HashSet<&'static str>,
    ludusavi_installed: bool,
    _subscriptions: Vec<Subscription>,
}

impl GettingStarted {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let hub = hub_model(cx);
        let found = launchers::detect_in_background(cx);
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.launchers = Imports::new(&found);
                cx.notify();
            });
        })
        .detach();
        let b = irori_ui::backend(cx);
        let ludusavi_probe =
            irori_ui::run(cx, async move { Ok(b.ludusavi_info().await.is_some()) });
        cx.spawn_in(window, async move |this, cx| {
            let installed = ludusavi_probe.await.unwrap_or(false);
            let _ = this.update(cx, |this, cx| {
                if this.ludusavi_installed != installed {
                    this.ludusavi_installed = installed;
                    cx.notify();
                }
            });
        })
        .detach();
        Self {
            _subscriptions: vec![
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.observe(&m.library, |_, _, cx| cx.notify()),
                cx.observe(&m.settings, |_, _, cx| cx.notify()),
                cx.observe(&m.accounts, |_, _, cx| cx.notify()),
            ],
            hub,
            launchers: Imports::default(),
            expanded: Default::default(),
            ludusavi_installed: false,
        }
    }

    fn remember(&mut self, change: impl FnOnce(&mut HubState), cx: &mut Context<Self>) {
        update_hub_state(change, cx);
    }

    fn run_import(&mut self, launcher: Launcher, window: &mut Window, cx: &mut Context<Self>) {
        self.expanded.insert("hub-games");
        launchers::spawn_import(|v| &mut v.launchers, launcher, self, window, cx);
    }

    fn action_btn(
        &self,
        id: &'static str,
        icon: Option<IconName>,
        label: SharedString,
        mark: fn(&mut HubState),
        go: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        outline_pill(id, label)
            .debug_selector(move || id.into())
            .when_some(icon, |b, i| b.icon(i))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.remember(mark, cx);
                window.close_dialog(cx);
                go(window, cx);
            }))
    }

    fn done_btn(
        &self,
        id: &'static str,
        label: SharedString,
        mark: fn(&mut HubState),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Button::new(id)
            .debug_selector(move || id.into())
            .outline()
            .xsmall()
            .rounded(PILL)
            .icon(IconName::Check)
            .label(label)
            .on_click(cx.listener(move |this, _, _, cx| this.remember(mark, cx)))
            .into_any_element()
    }

    fn step(
        &self,
        id: &'static str,
        done: bool,
        title: SharedString,
        header_action: Option<AnyElement>,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let open = !done || self.expanded.contains(id);
        let (icon, toggle) = match id {
            "hub-games" => (IconName::Gamepad2, "hub-games-toggle"),
            "hub-look" => (IconName::Palette, "hub-look-toggle"),
            _ => (IconName::Compass, "hub-play-toggle"),
        };
        let badge = icon_badge(
            Icon::new(if done { IconName::Check } else { icon }).small(),
            rems(1.8),
            Some(if done { c.success } else { c.primary }),
            cx.theme().popover,
            cx,
        );
        let heading = h_flex()
            .min_w_0()
            .flex_1()
            .items_center()
            .gap_2()
            .child(badge)
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .font_semibold()
                    .child(title.clone()),
            );
        v_flex()
            .id(id)
            .debug_selector(move || id.into())
            .flex_shrink_0()
            .w_full()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if done {
                c.hairline
            } else {
                c.primary.opacity(0.28)
            })
            .bg(if done {
                inset_bg(cx)
            } else {
                c.primary.opacity(0.035)
            })
            .px_3()
            .py_2p5()
            .gap_2()
            .child(
                row_between()
                    .gap_2()
                    .child(heading.id(format!("{id}-heading")).when(done, |row| {
                        row.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_step(id, cx)))
                    }))
                    .children(header_action)
                    .when(done, |row| {
                        row.child(
                            Button::new(toggle)
                                .debug_selector(move || toggle.into())
                                .ghost()
                                .small()
                                .icon(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .tooltip(title)
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.toggle_step(id, cx)),
                                ),
                        )
                    }),
            )
            .when(open, |card| card.child(body))
            .into_any_element()
    }

    fn toggle_step(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id);
        }
        cx.notify();
    }

    fn render_games(&self, done: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (popover, radius, bg) = (cx.theme().popover, cx.theme().radius, inset_bg(cx));
        let imports: Vec<AnyElement> = self
            .launchers
            .entries
            .clone()
            .into_iter()
            .map(|(launcher, state)| {
                let view = cx.entity().downgrade();
                let run = move |window: &mut Window, cx: &mut App| {
                    let _ = view.update(cx, |this, cx| this.run_import(launcher, window, cx));
                };
                row_between()
                    .gap_2p5()
                    .px_2p5()
                    .py_1p5()
                    .rounded(radius)
                    .bg(bg)
                    .border_1()
                    .border_color(c.hairline)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(icon_badge(
                                launcher.icon().xsmall(),
                                rems(1.65),
                                Some(c.primary),
                                popover,
                                cx,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_medium()
                                    .truncate()
                                    .child(launcher.name()),
                            ),
                    )
                    .child(import_status_tonal(launcher, &state, run, cx))
                    .into_any_element()
            })
            .collect();
        let accounts_btn = Button::new("hub-accounts")
            .debug_selector(|| "hub-accounts".into())
            .small()
            .rounded(PILL)
            .map(|b| {
                if done {
                    b.outline()
                } else {
                    tonal_accent(b, popover, cx)
                }
            })
            .icon(IconName::LogIn)
            .label(t("manage.hub.games.log_in"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.remember(|s| s.games = true, cx);
                window.close_dialog(cx);
                irori_ui::hooks::request_stores_tab("stores", cx);
                navigate(Route::Stores, cx);
            }));
        let body = v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(accounts_btn)
                    .child(self.action_btn(
                        "hub-install-folders",
                        Some(IconName::FolderOpen),
                        t("manage.onboarding.steps.folder"),
                        |_| {},
                        |_, cx| navigate(Route::Settings("storage/folders".into()), cx),
                        cx,
                    ))
                    .child(self.action_btn(
                        "hub-emulation",
                        Some(IconName::Gamepad2),
                        t("manage.hub.games.emulation"),
                        |s| s.games = true,
                        irori_ui::hooks::open_emulation_setup,
                        cx,
                    )),
            )
            .children(imports)
            .into_any_element();
        self.step(
            "hub-games",
            done,
            t("manage.hub.games.title"),
            None,
            body,
            cx,
        )
    }

    fn render_look(&self, done: bool, cx: &mut Context<Self>) -> AnyElement {
        let keep_btn = (!done).then(|| {
            self.done_btn(
                "hub-look-done",
                t("manage.hub.look.keep"),
                |s| s.look = true,
                cx,
            )
        });
        let body = h_flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(self.action_btn(
                "hub-open-view",
                Some(IconName::LayoutGrid),
                t("manage.hub.look.open_view"),
                |s| s.look = true,
                irori_ui::hooks::open_library_look,
                cx,
            ))
            .child(self.action_btn(
                "hub-appearance",
                Some(IconName::Palette),
                t("manage.hub.look.appearance"),
                |s| s.look = true,
                |_, cx| navigate(Route::Settings("appearance".into()), cx),
                cx,
            ))
            .into_any_element();
        self.step(
            "hub-look",
            done,
            t("manage.hub.look.title"),
            keep_btn,
            body,
            cx,
        )
    }

    fn render_play(&self, done: bool, cx: &mut Context<Self>) -> AnyElement {
        let app = models(cx).settings.read(cx).app.clone();
        let c = UiColors::of(cx);
        let none_btn = (!done).then(|| {
            self.done_btn(
                "hub-play-done",
                t("manage.hub.play.none"),
                |s| s.play = true,
                cx,
            )
        });
        type PlaySwitchSpec = (
            bool,
            &'static str,
            SharedString,
            SharedString,
            bool,
            fn(&mut AppSettings, bool),
        );
        let specs: [PlaySwitchSpec; 4] = [
            (
                true,
                "hub-overlay",
                t("manage.hub.play.overlay"),
                t("manage.hub.play.overlay_tip"),
                app.overlay.enabled,
                |s, on| s.overlay.enabled = on,
            ),
            (
                cfg!(target_os = "linux"),
                "hub-replay",
                t("manage.hub.play.replay"),
                t("manage.hub.play.replay_tip"),
                app.game.replay.enabled,
                |s, on| s.game.replay.enabled = on,
            ),
            (
                true,
                "hub-tray",
                t("manage.hub.play.tray"),
                t("manage.hub.play.tray_tip"),
                app.exit_to_tray,
                |s, on| s.exit_to_tray = on,
            ),
            (
                self.ludusavi_installed || app.game.ludusavi_auto_backup,
                "hub-backups",
                t("manage.hub.play.backups"),
                t("manage.hub.play.backups_tip"),
                app.game.ludusavi_auto_backup,
                |s, on| s.game.ludusavi_auto_backup = on,
            ),
        ];
        let rows: Vec<AnyElement> = specs
            .into_iter()
            .filter(|s| s.0)
            .map(|(_, id, label, tip, checked, set)| {
                row_between()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .font_medium()
                                    .truncate()
                                    .child(label),
                            )
                            .child(info_tip(id, tip, cx)),
                    )
                    .child(
                        Switch::new(id)
                            .small()
                            .checked(checked)
                            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                this.expanded.insert("hub-play");
                                let on = *on;
                                backend_op(cx, move |b| b.settings.update_app(|s| set(s, on)));
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        let switches = div()
            .w_full()
            .overflow_hidden()
            .rounded(cx.theme().radius)
            .bg(inset_bg(cx))
            .border_1()
            .border_color(c.hairline)
            .child(divided_stack(rows, cx));
        let hud_label = if cfg!(target_os = "macos") {
            t("manage.hub.play.hud_macos")
        } else {
            t("manage.hub.play.hud_linux")
        };
        let (saves_icon, saves_label) = if self.ludusavi_installed {
            (None, t("manage.hub.play.saves_settings"))
        } else {
            (Some(IconName::HardDrive), t("manage.hub.play.setup_saves"))
        };
        let body = v_flex()
            .gap_2p5()
            .child(switches)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .when(!cfg!(target_os = "windows"), |row| {
                        row.child(self.action_btn(
                            "hub-hud",
                            Some(IconName::Gauge),
                            hud_label,
                            |s| s.play = true,
                            |_, cx| navigate(Route::Settings("hud".into()), cx),
                            cx,
                        ))
                    })
                    .child(self.action_btn(
                        "hub-saves",
                        saves_icon,
                        saves_label,
                        |s| s.play = true,
                        |_, cx| navigate(Route::Settings("saves".into()), cx),
                        cx,
                    )),
            )
            .into_any_element();
        self.step(
            "hub-play",
            done,
            t("manage.hub.play.title"),
            none_btn,
            body,
            cx,
        )
    }
}

impl Render for GettingStarted {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_games = !models(cx).library.read(cx).snapshot.is_empty();
        let app = models(cx).settings.read(cx).app.clone();
        let state = self.hub.read(cx).state;
        let (done, total) = progress(has_games, &app, state);
        let c = UiColors::of(cx);
        let max_steps_h = max_steps_height(
            visible_size(window).height,
            cx.theme().spacing_tokens().lg,
            window.rem_size(),
        );
        let steps = vec![
            self.render_games(has_games || state.games, cx),
            self.render_look(state.look || look_changed(&app.ui), cx),
            self.render_play(state.play || play_switched(&app), cx),
        ];
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().child(
                        Progress::new("hub-progress").value(done as f32 * 100. / total as f32),
                    ))
                    .child(Pill::neutral(t_args(
                        "manage.hub.sidebar.progress",
                        &[("done", &done.to_string()), ("total", &total.to_string())],
                    ))),
            )
            .child(
                // Keep `max_h` outside `overflow_y_scrollbar()`: `Scrollable`
                // retains `max_size` on its inner content element, which caps
                // content height to the viewport and disables vertical scroll.
                v_flex()
                    .debug_selector(|| "hub-steps-viewport".into())
                    .w_full()
                    .max_h(max_steps_h)
                    .child(
                        v_flex().flex_1().w_full().overflow_hidden().child(
                            div().flex_1().w_full().overflow_hidden().child(
                                v_flex()
                                    .id("hub-steps")
                                    .debug_selector(|| "hub-steps".into())
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .gap_2()
                                    .children(steps),
                            ),
                        ),
                    ),
            )
            .child(
                row_between()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        outline_pill("hub-tour", t("manage.hub.tour"))
                            .debug_selector(|| "hub-tour".into())
                            .icon(IconName::Compass)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                irori_ui_dialogs::tour::start(window, cx);
                            }),
                    )
                    .child(
                        Button::new("hub-close")
                            .debug_selector(|| "hub-close".into())
                            .map(|b| {
                                if done == total {
                                    b.primary()
                                } else {
                                    b.outline()
                                }
                            })
                            .rounded(PILL)
                            .label(if done == total {
                                t("manage.hub.close")
                            } else {
                                t("manage.hub.later")
                            })
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

#[cfg(test)]
#[path = "hub_tests.rs"]
mod tests;

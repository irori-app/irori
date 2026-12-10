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
    IntoElement, ParentElement as _, Pixels, Render, SharedString, Styled as _, Subscription,
    Window, div, rems,
};
use irori_core::settings::{AppSettings, UiPrefs};
use irori_core::{Paths, json_store};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::{Route, models, navigate};
use serde::{Deserialize, Serialize};

use super::launchers::{self, Imports, Launcher, import_status, on_import_ok};
use crate::common::{PILL, backend_op};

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
    window.open_dialog(cx, move |d, window, _| {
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
            ludusavi_installed: false,
        }
    }

    fn remember(&mut self, change: impl FnOnce(&mut HubState), cx: &mut Context<Self>) {
        update_hub_state(change, cx);
    }

    fn run_import(&mut self, launcher: Launcher, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.launchers.start(launcher, cx) else {
            return;
        };
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Ok(outcome) = &result {
                    on_import_ok(outcome, window, cx);
                }
                this.launchers.finish(launcher, result);
                cx.notify();
            });
        })
        .detach();
    }

    fn step(
        &self,
        id: &'static str,
        done: bool,
        title: SharedString,
        header_action: Option<AnyElement>,
        body: AnyElement,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let success = theme.success;
        v_flex()
            .id(id)
            .debug_selector(move || id.into())
            .flex_shrink_0()
            .w_full()
            .py_3()
            .gap_2p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(if done {
                                    IconName::CircleCheck
                                } else {
                                    IconName::Circle
                                })
                                .small()
                                .text_color(if done {
                                    success
                                } else {
                                    muted
                                }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_semibold()
                                    .when(done, |d| d.text_color(muted))
                                    .child(title),
                            ),
                    )
                    .children(header_action),
            )
            .child(div().pl(rems(1.6)).child(body))
            .into_any_element()
    }

    fn render_games(&self, done: bool, cx: &mut Context<Self>) -> AnyElement {
        let any_logged_in = models(cx).accounts.read(cx).any_logged_in();
        let imports = self
            .launchers
            .entries
            .clone()
            .into_iter()
            .map(|(launcher, state)| {
                let view = cx.entity().downgrade();
                let run = move |window: &mut Window, cx: &mut App| {
                    let _ = view.update(cx, |this, cx| this.run_import(launcher, window, cx));
                };
                h_flex()
                    .gap_3()
                    .child(div().flex_1().min_w_0().text_sm().child(launcher.title()))
                    .child(import_status(launcher, &state, run, cx))
                    .into_any_element()
            });
        let body = v_flex()
            .gap_2p5()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("hub-accounts")
                            .debug_selector(|| "hub-accounts".into())
                            .small()
                            .rounded(PILL)
                            .when(!any_logged_in, |b| b.primary())
                            .when(any_logged_in, |b| b.outline())
                            .icon(IconName::LogIn)
                            .label(t("manage.hub.games.log_in"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.remember(|s| s.games = true, cx);
                                window.close_dialog(cx);
                                crate::request_stores_tab("stores", cx);
                                navigate(Route::Stores, cx);
                            })),
                    )
                    .child(
                        Button::new("hub-emulation")
                            .debug_selector(|| "hub-emulation".into())
                            .small()
                            .outline()
                            .rounded(PILL)
                            .icon(IconName::Gamepad2)
                            .label(t("manage.hub.games.emulation"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.remember(|s| s.games = true, cx);
                                window.close_dialog(cx);
                                crate::open_emulation_setup(window, cx);
                            })),
                    ),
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
            Button::new("hub-look-done")
                .debug_selector(|| "hub-look-done".into())
                .outline()
                .xsmall()
                .rounded(PILL)
                .icon(IconName::Check)
                .label(t("manage.hub.look.keep"))
                .on_click(cx.listener(|this, _, _, cx| this.remember(|s| s.look = true, cx)))
                .into_any_element()
        });
        let body = h_flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("hub-open-view")
                    .debug_selector(|| "hub-open-view".into())
                    .outline()
                    .small()
                    .rounded(PILL)
                    .icon(IconName::LayoutGrid)
                    .label(t("manage.hub.look.open_view"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.remember(|s| s.look = true, cx);
                        window.close_dialog(cx);
                        irori_ui::hooks::open_library_look(window, cx);
                    })),
            )
            .child(
                Button::new("hub-appearance")
                    .debug_selector(|| "hub-appearance".into())
                    .outline()
                    .small()
                    .rounded(PILL)
                    .icon(IconName::Palette)
                    .label(t("manage.hub.look.appearance"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.remember(|s| s.look = true, cx);
                        window.close_dialog(cx);
                        navigate(Route::Settings("appearance".into()), cx);
                    })),
            )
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
        let none_btn = (!done).then(|| {
            Button::new("hub-play-done")
                .debug_selector(|| "hub-play-done".into())
                .outline()
                .xsmall()
                .rounded(PILL)
                .icon(IconName::Check)
                .label(t("manage.hub.play.none"))
                .on_click(cx.listener(|this, _, _, cx| this.remember(|s| s.play = true, cx)))
                .into_any_element()
        });
        let play_switch = |id: &'static str,
                           label: SharedString,
                           checked: bool,
                           set: fn(&mut AppSettings, bool)| {
            Switch::new(id)
                .small()
                .label(label)
                .checked(checked)
                .on_change(move |on: &bool, _, cx| {
                    let on = *on;
                    backend_op(cx, move |b| b.settings.update_app(|s| set(s, on)));
                })
        };
        let mut switches = v_flex().gap_2().child(play_switch(
            "hub-overlay",
            t("manage.hub.play.overlay"),
            app.overlay.enabled,
            |s, on| s.overlay.enabled = on,
        ));
        if cfg!(target_os = "linux") {
            switches = switches.child(play_switch(
                "hub-replay",
                t("manage.hub.play.replay"),
                app.game.replay.enabled,
                |s, on| s.game.replay.enabled = on,
            ));
        }
        switches = switches.child(play_switch(
            "hub-tray",
            t("manage.hub.play.tray"),
            app.exit_to_tray,
            |s, on| s.exit_to_tray = on,
        ));
        if self.ludusavi_installed || app.game.ludusavi_auto_backup {
            switches = switches.child(play_switch(
                "hub-backups",
                t("manage.hub.play.backups"),
                app.game.ludusavi_auto_backup,
                |s, on| s.game.ludusavi_auto_backup = on,
            ));
        }
        let hud_label = if cfg!(target_os = "macos") {
            t("manage.hub.play.hud_macos")
        } else {
            t("manage.hub.play.hud_linux")
        };
        let saves_btn = if self.ludusavi_installed {
            Button::new("hub-saves")
                .outline()
                .small()
                .rounded(PILL)
                .label(t("manage.hub.play.saves_settings"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.remember(|s| s.play = true, cx);
                    window.close_dialog(cx);
                    navigate(Route::Settings("saves".into()), cx);
                }))
        } else {
            Button::new("hub-saves")
                .outline()
                .small()
                .rounded(PILL)
                .icon(IconName::HardDrive)
                .label(t("manage.hub.play.setup_saves"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.remember(|s| s.play = true, cx);
                    window.close_dialog(cx);
                    navigate(Route::Settings("saves".into()), cx);
                }))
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
                        row.child(
                            Button::new("hub-hud")
                                .outline()
                                .small()
                                .rounded(PILL)
                                .icon(IconName::Gauge)
                                .label(hud_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.remember(|s| s.play = true, cx);
                                    window.close_dialog(cx);
                                    navigate(Route::Settings("hud".into()), cx);
                                })),
                        )
                    })
                    .child(saves_btn),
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
        let games_done = has_games || state.games;
        let look = state.look || look_changed(&app.ui);
        let play = state.play || play_switched(&app);
        let hairline = irori_ui::surface::hairline_color(cx);
        let muted = cx.theme().muted_foreground;
        let max_steps_h = max_steps_height(
            visible_size(window).height,
            cx.theme().spacing_tokens().lg,
            window.rem_size(),
        );
        let divider = || div().w_full().h(gpui_kit::px(1.)).bg(hairline);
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
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_medium()
                            .text_color(muted)
                            .child(t_args(
                                "manage.hub.sidebar.progress",
                                &[("done", &done.to_string()), ("total", &total.to_string())],
                            )),
                    ),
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
                                    .child(self.render_games(games_done, cx))
                                    .child(divider())
                                    .child(self.render_look(look, cx))
                                    .child(divider())
                                    .child(self.render_play(play, cx)),
                            ),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(hairline)
                    .child(
                        Button::new("hub-tour")
                            .debug_selector(|| "hub-tour".into())
                            .outline()
                            .small()
                            .rounded(PILL)
                            .icon(IconName::Compass)
                            .label(t("manage.hub.tour"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                irori_ui::tour::start(window, cx);
                            }),
                    )
                    .child(
                        Button::new("hub-close")
                            .debug_selector(|| "hub-close".into())
                            .primary()
                            .rounded(PILL)
                            .label(t("manage.hub.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_tick_from_the_library_and_settings() {
        let mut app = AppSettings::default();
        // A new Irori with an empty library.
        assert_eq!(progress(false, &app, HubState::default()), (0, 3));
        assert_eq!(progress(true, &app, HubState::default()), (1, 3));

        app.ui.density = irori_core::settings::Density::Compact;
        assert!(look_changed(&app.ui));
        assert_eq!(progress(true, &app, HubState::default()), (2, 3));

        app.exit_to_tray = true;
        assert!(play_switched(&app));
        assert_eq!(progress(true, &app, HubState::default()), (3, 3));
    }

    #[test]
    fn saying_the_defaults_suit_counts_too() {
        let app = AppSettings::default();
        assert!(!look_changed(&app.ui));
        assert!(!play_switched(&app));
        let said = HubState {
            games: false,
            look: true,
            play: true,
            dismissed: false,
        };
        assert_eq!(progress(false, &app, said), (2, 3));
        assert_eq!(
            progress(
                false,
                &app,
                HubState {
                    games: true,
                    ..Default::default()
                }
            ),
            (1, 3)
        );
        let text = serde_json::to_string(&said).unwrap();
        assert_eq!(serde_json::from_str::<HubState>(&text).unwrap(), said);
        assert_eq!(
            serde_json::from_str::<HubState>("{}").unwrap(),
            HubState::default()
        );
    }

    #[test]
    fn sidebar_shortcut_hides_when_unloaded_dismissed_or_complete() {
        let app = AppSettings::default();
        assert!(!sidebar_shortcut_visible(
            false,
            false,
            &app,
            HubState::default()
        ));
        assert!(sidebar_shortcut_visible(
            true,
            false,
            &app,
            HubState::default()
        ));
        assert!(!sidebar_shortcut_visible(
            true,
            false,
            &app,
            HubState {
                dismissed: true,
                ..Default::default()
            }
        ));
        assert!(!sidebar_shortcut_visible(
            true,
            true,
            &app,
            HubState {
                games: false,
                look: true,
                play: true,
                dismissed: false,
            }
        ));
    }

    #[test]
    fn max_steps_height_grows_as_interface_size_shrinks() {
        use gpui_kit::px;

        let visible_h = px(1034.);
        let margin = px(16.);
        let h_100 = max_steps_height(visible_h, margin, px(18.));
        let h_88 = max_steps_height(visible_h, margin, px(15.75));
        let h_75 = max_steps_height(visible_h, margin, px(13.5));

        assert!(
            h_88 > h_100 && h_75 > h_88,
            "smaller interface size must grant more vertical space: 100%={h_100:?}, 88%={h_88:?}, 75%={h_75:?}"
        );

        let tiny = max_steps_height(px(300.), margin, px(18.));
        assert_eq!(tiny, px(180.));
    }
}

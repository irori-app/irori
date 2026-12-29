//! First-run controller-first welcome flow for Big Picture / Game Mode and
//! controller-navigable empty library actions.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{Paths, json_store};
use irori_ui::components::{BrandMark, BrandWordmark};
use irori_ui::i18n::{LANGUAGES, resolve_locale, t, t_args};
use irori_ui::{Route, backend, models, navigate};

use super::chrome::{active_kind, glyph};
use super::overlay::step_index;
use super::row_helpers::{bp_muted, bp_v_box};
use super::tab_rail::bp_sheet_box;
use super::{BigPictureView, Colors};
use crate::layout::Metrics;
use irori_ui::gamepad::GamepadInput;

fn marker_file() -> PathBuf {
    Paths::get().state_dir().join("bigpicture-welcome-done")
}

/// Whether Big Picture should greet the user with the 2-step controller
/// welcome flow.
pub(crate) fn should_show_welcome() -> bool {
    !marker_file().exists()
}

/// Record that Big Picture's welcome flow was completed or skipped.
pub(crate) fn mark_welcome_done() -> anyhow::Result<()> {
    json_store::write_bytes(&marker_file(), b"done\n")
}

/// Exit Big Picture into Desktop setup: onboarding if never completed and no
/// store account is connected yet, else the Accounts page.
pub(crate) fn open_desktop_setup(cx: &mut App) {
    let onboarding_done = Paths::get().state_dir().join("onboarding-done").exists();
    let any_logged_in = models(cx).accounts.read(cx).any_logged_in();
    navigate(
        if !onboarding_done && !any_logged_in {
            Route::Onboarding
        } else {
            Route::Stores
        },
        cx,
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WelcomeStep {
    Intro,
    Sources,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WelcomeState {
    pub step: WelcomeStep,
    /// Focused row inside the current step.
    pub ix: usize,
}

impl Default for WelcomeState {
    fn default() -> Self {
        Self {
            step: WelcomeStep::Intro,
            // Start on Continue so users whose OS language was already detected
            // move forward in one press; Up focuses the language selector.
            ix: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WelcomeAction {
    AddRoms,
    Start,
    Emulation,
    DesktopSetup,
    Exit,
}

impl WelcomeAction {
    fn meta(
        self,
        in_welcome: bool,
        rom_count: usize,
        adding: bool,
    ) -> (&'static str, IconName, SharedString, bool) {
        match self {
            Self::AddRoms => (
                if in_welcome {
                    "bp-welcome-add-roms"
                } else {
                    "bp-empty-roms"
                },
                IconName::Joystick,
                count_msg(
                    rom_count,
                    "bigpicture.welcome.add_roms_one",
                    "bigpicture.welcome.add_roms_other",
                ),
                adding,
            ),
            Self::Start => (
                "bp-welcome-start",
                IconName::Play,
                t("bigpicture.welcome.start"),
                false,
            ),
            Self::Emulation => (
                "bp-empty-emulation",
                IconName::Joystick,
                t("bigpicture.menu.set_up_emulation"),
                false,
            ),
            Self::DesktopSetup => (
                if in_welcome {
                    "bp-welcome-desktop"
                } else {
                    "bp-empty-desktop"
                },
                IconName::Monitor,
                t("bigpicture.welcome.desktop_setup"),
                false,
            ),
            Self::Exit => (
                "bp-empty-exit",
                IconName::LogOut,
                t("bigpicture.exit"),
                false,
            ),
        }
    }
}

fn language_index(code: &str) -> usize {
    let resolved = resolve_locale(code);
    LANGUAGES
        .iter()
        .position(|l| l.code == resolved)
        .unwrap_or(0)
}

fn cycle_language(current: &str, delta: isize) -> &'static str {
    let next = (language_index(current) as isize + delta).rem_euclid(LANGUAGES.len() as isize);
    LANGUAGES[next as usize].code
}

fn count_msg(count: usize, one: &'static str, other: &'static str) -> SharedString {
    if count == 1 {
        t(one)
    } else {
        t_args(other, &[("count", &count.to_string())])
    }
}

fn intro_heading(title: SharedString, body: SharedString, c: Colors) -> gpui_kit::Div {
    v_flex()
        .gap_1p5()
        .child(div().text_3xl().font_extrabold().child(title))
        .child(div().text_base().text_color(c.muted_foreground).child(body))
}

fn centered_card(id: Option<&'static str>, m: Metrics, child: AnyElement) -> AnyElement {
    let base = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .px(rems(m.gutter))
        .child(child);
    match id {
        Some(id) => base.id(id).into_any_element(),
        None => base.into_any_element(),
    }
}

impl BigPictureView {
    /// Probe common ROM folders off the UI thread so Welcome Step 2 and the
    /// Empty state can offer 1-click ROM import without blocking rendering.
    pub(super) fn probe_rom_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (_, plan) = b.rom_sources().await;
            Ok(plan.add.into_iter().map(|(_, path)| path).collect())
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(folders) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.found_roms = folders;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn finish_welcome(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = mark_welcome_done() {
            tracing::warn!("saving Big Picture welcome state: {e:#}");
        }
        self.welcome = None;
        cx.notify();
    }

    fn set_language_delta(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let current = models(cx).settings.read(cx).app.ui_language.clone();
        let next = cycle_language(&current, delta).to_string();
        irori_ui::i18n::set_language(&next);
        let b = backend(cx);
        let worker = b.clone();
        drop(b.spawn_blocking(move || {
            worker.settings.update_app(|s| s.ui_language = next);
        }));
        window.refresh();
        cx.notify();
    }

    fn add_found_roms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding_roms || self.found_roms.is_empty() {
            return;
        }
        let folders = self.found_roms.clone();
        let count = folders.len();
        self.adding_roms = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.add_rom_folders(folders).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.adding_roms = false;
                match result {
                    Ok(()) => {
                        this.found_roms.clear();
                        let msg = count_msg(
                            count,
                            "bigpicture.welcome.roms_added_one",
                            "bigpicture.welcome.roms_added_other",
                        );
                        window.push_notification(Notification::success(msg), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("bigpicture.welcome.roms_failed")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn source_actions(&self, cx: &App) -> Vec<WelcomeAction> {
        let has_games = !models(cx).library.read(cx).snapshot.games.is_empty();
        let mut actions = Vec::with_capacity(3);
        if !self.found_roms.is_empty() {
            actions.push(WelcomeAction::AddRoms);
        }
        actions.extend(if has_games {
            [WelcomeAction::Start, WelcomeAction::DesktopSetup]
        } else {
            [WelcomeAction::DesktopSetup, WelcomeAction::Start]
        });
        actions
    }

    fn empty_actions(&self) -> [WelcomeAction; 3] {
        let first = if self.found_roms.is_empty() {
            WelcomeAction::Emulation
        } else {
            WelcomeAction::AddRoms
        };
        [first, WelcomeAction::DesktopSetup, WelcomeAction::Exit]
    }

    fn run_welcome_action(
        &mut self,
        action: WelcomeAction,
        in_welcome: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            WelcomeAction::AddRoms => self.add_found_roms(window, cx),
            WelcomeAction::Start => self.finish_welcome(cx),
            WelcomeAction::Emulation => {
                crate::exit_big_picture(cx);
                irori_ui::hooks::open_emulation_setup(window, cx);
            }
            WelcomeAction::DesktopSetup => {
                if in_welcome {
                    self.finish_welcome(cx);
                }
                open_desktop_setup(cx);
            }
            WelcomeAction::Exit => crate::exit_big_picture(cx),
        }
    }

    fn action_rows(
        &self,
        actions: &[WelcomeAction],
        ix: usize,
        in_welcome: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let ix = ix.min(actions.len().saturating_sub(1));
        let rom_count = self.found_roms.len();
        v_flex()
            .gap_2()
            .children(actions.iter().copied().enumerate().map(|(i, action)| {
                let (id, icon, label, loading) =
                    action.meta(in_welcome, rom_count, self.adding_roms);
                Self::overlay_row(
                    id.into(),
                    icon,
                    label,
                    i == ix && (in_welcome || self.home_focus != super::HomeFocus::Friends),
                    false,
                    loading,
                    c,
                    move |this, window, cx| this.run_welcome_action(action, in_welcome, window, cx),
                    cx,
                )
            }))
    }

    pub(super) fn welcome_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut state) = self.welcome else {
            return;
        };
        match state.step {
            WelcomeStep::Intro => match input {
                GamepadInput::Up | GamepadInput::Down => {
                    state.ix = usize::from(input == GamepadInput::Down);
                    self.welcome = Some(state);
                    cx.notify();
                }
                GamepadInput::Left if state.ix == 0 => self.set_language_delta(-1, window, cx),
                GamepadInput::Right if state.ix == 0 => self.set_language_delta(1, window, cx),
                GamepadInput::Confirm => {
                    self.welcome = Some(if state.ix == 0 {
                        WelcomeState { ix: 1, ..state }
                    } else {
                        WelcomeState {
                            step: WelcomeStep::Sources,
                            ix: 0,
                        }
                    });
                    cx.notify();
                }
                GamepadInput::Back => self.finish_welcome(cx),
                _ => {}
            },
            WelcomeStep::Sources => {
                let actions = self.source_actions(cx);
                state.ix = state.ix.min(actions.len().saturating_sub(1));
                if let Some(next) = step_index(state.ix, actions.len(), input) {
                    state.ix = next;
                    self.welcome = Some(state);
                    cx.notify();
                } else if input == GamepadInput::Confirm {
                    if let Some(&action) = actions.get(state.ix) {
                        self.run_welcome_action(action, true, window, cx);
                    }
                } else if input == GamepadInput::Back {
                    self.welcome = Some(WelcomeState::default());
                    cx.notify();
                }
            }
        }
    }

    pub(super) fn empty_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actions = self.empty_actions();
        self.empty_ix = self.empty_ix.min(actions.len().saturating_sub(1));
        if self.home_focus == super::HomeFocus::Friends {
            return self.friends_input(input, window, cx);
        }
        if input == GamepadInput::Up && self.empty_ix == 0 {
            return self.focus_above_home(cx);
        }
        if let Some(next) = step_index(self.empty_ix, actions.len(), input) {
            self.empty_ix = next;
            cx.notify();
        } else if matches!(input, GamepadInput::Confirm | GamepadInput::Alt) {
            self.run_welcome_action(actions[self.empty_ix], false, window, cx);
        } else if input == GamepadInput::Back {
            if irori_core::platform::in_standalone_session() {
                self.open_menu(cx);
            } else {
                crate::exit_big_picture(cx);
            }
        }
    }

    fn control_card(
        inputs: &[GamepadInput],
        label: SharedString,
        c: Colors,
        cx: &App,
    ) -> AnyElement {
        let kind = active_kind(cx);
        h_flex()
            .flex_1()
            .min_w(rems(16.))
            .p_3()
            .gap_3()
            .items_center()
            .rounded(c.radius_lg)
            .border_1()
            .border_color(c.border)
            .bg(c.background.opacity(0.65))
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .children(inputs.iter().map(|i| glyph(*i, kind, c, cx))),
            )
            .child(div().flex_1().min_w_0().text_sm().child(label))
            .into_any_element()
    }

    fn render_welcome_intro(&self, ix: usize, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let lang_code = models(cx).settings.read(cx).app.ui_language.clone();
        let lang_name = LANGUAGES[language_index(&lang_code)].native_name;
        let lang_focused = ix == 0;
        let lang_arrow =
            |id: &'static str, icon: IconName, delta: isize, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .cursor_pointer()
                    .p_1()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_language_delta(delta, window, cx);
                    }))
                    .child(Icon::new(icon).small())
            };
        let lang_row = h_flex()
            .id("bp-welcome-language")
            .role(Role::MenuItem)
            .aria_selected(lang_focused)
            .w_full()
            .h(rems(3.))
            .px_4()
            .gap_3()
            .items_center()
            .rounded(c.radius_lg)
            .cursor_pointer()
            .map(|d| {
                if lang_focused {
                    d.bg(c.foreground).text_color(c.background)
                } else {
                    d.border_1()
                        .border_color(c.border)
                        .bg(c.background.opacity(0.5))
                        .text_color(c.foreground)
                }
            })
            .child(Icon::new(IconName::Globe))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_medium()
                    .child(t("bigpicture.welcome.language")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(lang_arrow(
                        "bp-welcome-lang-prev",
                        IconName::ChevronLeft,
                        -1,
                        cx,
                    ))
                    .child(div().font_semibold().child(lang_name))
                    .child(lang_arrow(
                        "bp-welcome-lang-next",
                        IconName::ChevronRight,
                        1,
                        cx,
                    )),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(w) = &mut this.welcome {
                    w.ix = 0;
                    cx.notify();
                }
            }));

        let control_rows: [[(&[GamepadInput], &str); 2]; 2] = [
            [
                (
                    &[GamepadInput::PrevPage, GamepadInput::NextPage],
                    "bigpicture.welcome.controls.tabs",
                ),
                (&[GamepadInput::Menu], "bigpicture.welcome.controls.menu"),
            ],
            [
                (&[GamepadInput::Guide], "bigpicture.welcome.controls.guide"),
                (
                    &[GamepadInput::Confirm, GamepadInput::Back],
                    "bigpicture.welcome.controls.play",
                ),
            ],
        ];
        let controls =
            v_flex()
                .gap_2p5()
                .children(control_rows.into_iter().map(|[left, right]| {
                    h_flex()
                        .flex_wrap()
                        .gap_2p5()
                        .child(Self::control_card(left.0, t(left.1), c, cx))
                        .child(Self::control_card(right.0, t(right.1), c, cx))
                }));

        let next_row = Self::simple_row(
            "bp-welcome-continue".into(),
            IconName::ArrowRight,
            t("bigpicture.welcome.continue"),
            ix == 1,
            c,
            |this, _, cx| {
                this.welcome = Some(WelcomeState {
                    step: WelcomeStep::Sources,
                    ix: 0,
                });
                cx.notify();
            },
            cx,
        );

        v_flex()
            .gap_5()
            .child(intro_heading(
                t("bigpicture.welcome.title"),
                t("bigpicture.welcome.intro_body"),
                c,
            ))
            .child(controls)
            .child(v_flex().gap_2().child(lang_row).child(next_row))
            .into_any_element()
    }

    fn render_welcome_sources(&self, ix: usize, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let summary = match models(cx).library.read(cx).snapshot.games.len() {
            0 => t("bigpicture.welcome.no_games"),
            n => count_msg(
                n,
                "bigpicture.welcome.games_ready_one",
                "bigpicture.welcome.games_ready_other",
            ),
        };
        let actions = self.source_actions(cx);
        v_flex()
            .gap_5()
            .child(intro_heading(
                t("bigpicture.welcome.sources_title"),
                summary,
                c,
            ))
            .child(self.action_rows(&actions, ix, true, c, cx))
            .into_any_element()
    }

    pub(super) fn render_welcome(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.welcome?;
        let step_num = match state.step {
            WelcomeStep::Intro => "1",
            WelcomeStep::Sources => "2",
        };
        let body = match state.step {
            WelcomeStep::Intro => self.render_welcome_intro(state.ix, c, cx),
            WelcomeStep::Sources => self.render_welcome_sources(state.ix, c, cx),
        };
        let max_w = m.width - 2.0 * m.gutter;
        let card = bp_sheet_box(
            "bp-welcome",
            Role::Dialog,
            t("bigpicture.welcome.title"),
            46.0_f32.min(max_w),
            max_w,
            c,
        )
        .p_8()
        .gap_5()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .child(BrandMark::new(rems(2.75)))
                        .child(BrandWordmark::new(rems(1.35), c.foreground)),
                )
                .child(bp_muted(
                    t_args(
                        "bigpicture.welcome.step",
                        &[("current", step_num), ("total", "2")],
                    ),
                    c,
                )),
        )
        .child(body);
        Some(centered_card(
            Some("bp-welcome-layer"),
            m,
            irori_ui::motion::fade_in("bp-welcome-in", card),
        ))
    }

    pub(super) fn render_empty_screen(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let refreshing = models(cx).library.read(cx).refreshing;
        let actions = self.empty_actions();
        let width = 38.0_f32.min(m.width - 2.0 * m.gutter);
        let card = bp_v_box(0.0, c.popover, c.border)
            .id("bp-empty")
            .w(rems(width))
            .p_8()
            .gap_5()
            .rounded(c.radius_lg)
            .shadow_lg()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(if refreshing {
                                Spinner::new().into_any_element()
                            } else {
                                Icon::new(IconName::Gamepad2)
                                    .large()
                                    .text_color(c.muted_foreground)
                                    .into_any_element()
                            })
                            .child(div().text_2xl().font_bold().child(t(if refreshing {
                                "bigpicture.empty.loading"
                            } else {
                                "bigpicture.empty.title"
                            }))),
                    )
                    .child(
                        div()
                            .text_base()
                            .text_color(c.muted_foreground)
                            .child(t("bigpicture.empty.description")),
                    ),
            )
            .child(self.action_rows(&actions, self.empty_ix, false, c, cx));

        centered_card(None, m, card.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_languages_in_both_directions() {
        assert_eq!(cycle_language("en", 1), LANGUAGES[1].code);
        assert_eq!(
            cycle_language("en", -1),
            LANGUAGES[LANGUAGES.len() - 1].code
        );
        assert_eq!(cycle_language("pt_BR", 0), "pt_BR");
    }
}

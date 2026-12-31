//! Controller-navigable empty library actions for Big Picture / Game Mode.

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::Paths;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models, navigate};

use super::overlay::step_index;
use super::row_helpers::bp_v_box;
use super::{BigPictureView, Colors};
use crate::layout::Metrics;
use irori_ui::gamepad::GamepadInput;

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
enum EmptyAction {
    AddRoms,
    Emulation,
    DesktopSetup,
    Exit,
}

impl EmptyAction {
    fn meta(self, rom_count: usize, adding: bool) -> (&'static str, IconName, SharedString, bool) {
        match self {
            Self::AddRoms => (
                "bp-empty-roms",
                IconName::Joystick,
                count_msg(
                    rom_count,
                    "bigpicture.welcome.add_roms_one",
                    "bigpicture.welcome.add_roms_other",
                ),
                adding,
            ),
            Self::Emulation => (
                "bp-empty-emulation",
                IconName::Joystick,
                t("bigpicture.menu.set_up_emulation"),
                false,
            ),
            Self::DesktopSetup => (
                "bp-empty-desktop",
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

fn count_msg(count: usize, one: &'static str, other: &'static str) -> SharedString {
    if count == 1 {
        t(one)
    } else {
        t_args(other, &[("count", &count.to_string())])
    }
}

fn centered_card(m: Metrics, child: AnyElement) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .px(rems(m.gutter))
        .child(child)
        .into_any_element()
}

impl BigPictureView {
    /// Probe common ROM folders off the UI thread so the Empty state can offer
    /// 1-click ROM import without blocking rendering.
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

    fn empty_actions(&self) -> [EmptyAction; 3] {
        let first = if self.found_roms.is_empty() {
            EmptyAction::Emulation
        } else {
            EmptyAction::AddRoms
        };
        [first, EmptyAction::DesktopSetup, EmptyAction::Exit]
    }

    fn run_empty_action(
        &mut self,
        action: EmptyAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            EmptyAction::AddRoms => self.add_found_roms(window, cx),
            EmptyAction::Emulation => {
                crate::exit_big_picture(cx);
                irori_ui::hooks::open_emulation_setup(window, cx);
            }
            EmptyAction::DesktopSetup => open_desktop_setup(cx),
            EmptyAction::Exit => crate::exit_big_picture(cx),
        }
    }

    fn action_rows(
        &self,
        actions: &[EmptyAction],
        ix: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let ix = ix.min(actions.len().saturating_sub(1));
        let rom_count = self.found_roms.len();
        v_flex()
            .gap_2()
            .children(actions.iter().copied().enumerate().map(|(i, action)| {
                let (id, icon, label, loading) = action.meta(rom_count, self.adding_roms);
                Self::overlay_row(
                    id.into(),
                    icon,
                    label,
                    i == ix,
                    false,
                    loading,
                    c,
                    move |this, window, cx| this.run_empty_action(action, window, cx),
                    cx,
                )
            }))
    }

    pub(super) fn empty_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actions = self.empty_actions();
        self.empty_ix = self.empty_ix.min(actions.len().saturating_sub(1));
        if let Some(next) = step_index(self.empty_ix, actions.len(), input) {
            self.empty_ix = next;
            cx.notify();
        } else if matches!(input, GamepadInput::Confirm | GamepadInput::Alt) {
            self.run_empty_action(actions[self.empty_ix], window, cx);
        } else if input == GamepadInput::Back {
            if irori_core::platform::in_standalone_session() {
                self.open_menu(cx);
            } else {
                crate::exit_big_picture(cx);
            }
        }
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
            .child(self.action_rows(&actions, self.empty_ix, c, cx));

        centered_card(m, card.into_any_element())
    }
}

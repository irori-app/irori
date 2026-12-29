//! Keep controller routing independent of the visible catalog.

use super::{BigPictureView, Overlay};
use gpui_kit::{
    Context, InteractiveElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window,
    div,
};
use irori_ui::gamepad::{self, GamepadInput};
use irori_ui::i18n::t;

impl BigPictureView {
    fn bind_input<A: gpui_kit::Action>(
        el: gpui_kit::Stateful<gpui_kit::Div>,
        input: GamepadInput,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        el.on_action(cx.listener(move |this, _: &A, w, cx| this.on_input(input, w, cx)))
    }

    // Input stays installed even while the catalog is suspended.
    pub(super) fn input_layer(&self, cx: &mut Context<Self>) -> gpui_kit::Stateful<gpui_kit::Div> {
        let root_div = div()
            .id("big-picture")
            .role(Role::Application)
            .aria_label(t("bigpicture.title"))
            .key_context(crate::CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down_during_intro))
            .on_key_down(cx.listener(Self::on_options_layout_key))
            .absolute()
            .inset_0()
            .size_full()
            .on_action(cx.listener(|this, _: &gamepad::ResumeRunningGame, w, cx| {
                this.on_resume_running_game_chord(w, cx)
            }));
        let root_div = Self::bind_input::<gamepad::Up>(root_div, GamepadInput::Up, cx);
        let root_div = Self::bind_input::<gamepad::Down>(root_div, GamepadInput::Down, cx);
        let root_div = Self::bind_input::<gamepad::Left>(root_div, GamepadInput::Left, cx);
        let root_div = Self::bind_input::<gamepad::Right>(root_div, GamepadInput::Right, cx);
        let root_div = Self::bind_input::<gamepad::Confirm>(root_div, GamepadInput::Confirm, cx);
        let root_div = Self::bind_input::<gamepad::Back>(root_div, GamepadInput::Back, cx);
        let root_div = Self::bind_input::<gamepad::Alt>(root_div, GamepadInput::Alt, cx);
        let root_div = Self::bind_input::<gamepad::Search>(root_div, GamepadInput::Search, cx);
        let root_div = Self::bind_input::<gamepad::Menu>(root_div, GamepadInput::Menu, cx)
            .on_action(cx.listener(|_, _: &crate::ToggleAmbientMute, _, cx| {
                irori_ui::ambient_media::toggle_mute(cx)
            }));
        let root_div = Self::bind_input::<gamepad::PrevPage>(root_div, GamepadInput::PrevPage, cx);
        let root_div = Self::bind_input::<gamepad::NextPage>(root_div, GamepadInput::NextPage, cx);
        let root_div =
            Self::bind_input::<gamepad::PrevTrigger>(root_div, GamepadInput::PrevTrigger, cx);
        let root_div =
            Self::bind_input::<gamepad::NextTrigger>(root_div, GamepadInput::NextTrigger, cx);
        Self::bind_input::<gamepad::Guide>(root_div, GamepadInput::Guide, cx)
    }

    pub(super) fn apply_pending_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if irori_ui_bigpicture::overlay_state::take_pending_ingame_return(cx) {
            self.apply_pending_ingame_return(window, cx);
        } else if irori_ui_bigpicture::overlay_state::take_pending_compose_osk(cx) {
            self.intro = None;
            if self.overlay == Some(Overlay::GameOsk) {
                self.overlay = None;
            } else {
                self.open_game_osk_modal(cx);
            }
            self.focus.focus(window, cx);
        }
    }
}

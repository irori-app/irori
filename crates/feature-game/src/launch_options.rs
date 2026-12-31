//! Launch options of a game that its own client starts (Steam): the
//! arguments Irori adds to the client's own launch options for this game.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement, Render,
    Styled, Subscription, Window,
};
use irori_core::GameId;
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, close_modal_button, modal_footer};
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::ops::{muted_sm, open_entity_modal, title_of};

/// Settings key the arguments are kept under (Heroic's name for a game's
/// own arguments).
const ARGS_KEY: &str = "launcherArgs";

/// Edit the extra arguments Irori passes when it starts `id`.
pub fn open_launch_options_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let title = title_of(&id, cx);
    let form = cx.new(|cx| LaunchOptionsForm::new(id, window, cx));
    let focus = form.read(cx).input.focus_handle(cx);
    open_entity_modal(
        t_args("game.launch_options.title", &[("title", &title)]),
        30.0,
        form,
        window,
        cx,
    );
    window.defer(cx, move |w, cx| focus.focus(w, cx));
}

struct LaunchOptionsForm {
    id: GameId,
    input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl LaunchOptionsForm {
    fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let current = backend(cx).settings.game(&id).launcher_args;
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("game.launch_options.placeholder"))
                .default_value(current)
        });
        let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.save(window, cx);
            }
        });
        Self {
            id,
            input,
            _subscriptions: vec![sub],
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.input.read(cx).value().trim().to_string();
        let value = (!value.is_empty()).then(|| Value::String(value));
        backend(cx)
            .settings
            .set_game_value(&self.id, ARGS_KEY, value);
        window.close_dialog(cx);
    }
}

impl Render for LaunchOptionsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = irori_ui::i18n::runner_name(&self.id.runner);
        v_flex()
            .gap_4()
            .child(muted_sm(
                t_args(
                    "game.launch_options.description",
                    &[("store", store.as_str())],
                ),
                cx,
            ))
            .child(Input::new(&self.input))
            .child(modal_footer(
                None,
                vec![
                    close_modal_button("launch-options-cancel", t("game.common.cancel")),
                    CapsuleBtn {
                        on_click: Some(Box::new(
                            cx.listener(|this, _, window, cx| this.save(window, cx)),
                        )),
                        ..CapsuleBtn::primary("launch-options-save", t("game.launch_options.save"))
                    }
                    .into_any_element(),
                ],
                cx,
            ))
    }
}

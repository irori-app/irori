//! Declarative `game_page_section` extension slots mounted in the Compatibility tab.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{AnyElement, Context, Window};
use irori_core::Runner;
use irori_ui::backend;
use irori_ui::components::ext_slot::{
    apply_ext_slot_feedback, ext_slot_action_handler, render_ext_slot_widget,
    restore_ext_slot_focus,
};
use irori_ui::components::ui_slot_node_to_widget;
use irori_ui::extensions::{
    CallCancelledError, GamePageSlotPayload, GamePageSlotState, UiActionPayload, UiSlotKind,
    fetch_game_page_sections, game_page_slot_payload, invoke_game_page_action,
};
use irori_ui::i18n::t;

use super::GamePage;

pub(super) type ExtSlotsState = GamePageSlotState;

impl GamePage {
    pub(super) fn has_ext_slots(&self) -> bool {
        !self.ext_slots.is_empty()
    }

    pub(super) fn ext_slot_payload(&self) -> Option<GamePageSlotPayload> {
        let g = self.game.as_ref()?;
        let steam = (g.runner() == Runner::Steam)
            .then(|| g.app_name.clone())
            .or_else(|| self.steam_link.app_id().map(|id| id.to_string()));
        Some(game_page_slot_payload(
            g.runner().id(),
            &g.app_name,
            &g.title,
            steam,
        ))
    }

    pub(super) fn load_ext_slots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let enabled = b.settings.app().enabled_extensions.clone();
        let Some(cancel) = self.ext_slots.prepare_load(&b.ext_host, &enabled) else {
            return;
        };
        let Some(payload) = self.ext_slot_payload() else {
            return;
        };
        let host = b.ext_host.clone();
        let guard = cancel.clone();
        let task = irori_ui::run(cx, async move {
            Ok(fetch_game_page_sections(host, enabled, payload, cancel).await)
        });
        self.spawn_task(
            task,
            move |this, res, _, _| {
                if let Ok(sections) = res {
                    this.ext_slots.apply_loaded_sections(&guard, sections);
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn sync_ext_slots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .ext_slots
            .enabled_changed(&backend(cx).settings.app().enabled_extensions)
        {
            self.load_ext_slots(window, cx);
        }
    }

    pub(super) fn render_ext_slots(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.render_named_slots(cx)
            .into_iter()
            .map(|(_, element)| element)
            .collect()
    }

    pub(super) fn render_named_slots(&self, cx: &mut Context<Self>) -> Vec<(String, AnyElement)> {
        let weak = cx.entity().downgrade();
        self.ext_slots
            .sections()
            .iter()
            .filter_map(|sec| {
                let widget = ui_slot_node_to_widget(&sec.node)?;
                let (ext_id, page) = (sec.ext_id.clone(), weak.clone());
                let cb = ext_slot_action_handler(move |action_id, window, cx| {
                    let id = ext_id.clone();
                    if let Some(entity) = page.upgrade() {
                        entity.update(cx, |this, cx| {
                            this.dispatch_ext_action(id, action_id, window, cx)
                        });
                    }
                });
                Some((
                    sec.ext_id.clone(),
                    render_ext_slot_widget(&sec.ext_id, &widget, Some(cb), cx),
                ))
            })
            .collect()
    }

    fn dispatch_ext_action(
        &mut self,
        ext_id: String,
        action_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.ext_slot_payload() else {
            return;
        };
        let (host, target) = (backend(cx).ext_host.clone(), ext_id.clone());
        let cancel = self.ext_slots.active_token();
        let guard = cancel.clone();
        let previous = window.focused(cx);
        let payload = UiActionPayload {
            slot: UiSlotKind::GamePageSection,
            action_id,
            game,
        };
        let task = irori_ui::run(cx, async move {
            invoke_game_page_action(host, target, payload, cancel).await
        });
        self.spawn_task(
            task,
            move |this, res, window, cx| {
                if guard.is_cancelled() {
                    return;
                }
                match res {
                    Ok(out) => {
                        apply_ext_slot_feedback(
                            out.copy_text,
                            out.notice,
                            t("game.compat.ext_copied"),
                            window,
                            cx,
                        );
                        if let Some(node) = out.node {
                            this.ext_slots.replace_section_node(&ext_id, node);
                        }
                    }
                    Err(err) if !CallCancelledError::is_in(&err) => {
                        restore_ext_slot_focus(previous.as_ref(), window, cx);
                        window.push_notification(
                            Notification::warning(t("game.compat.ext_action_failed")),
                            cx,
                        );
                    }
                    Err(_) => {}
                }
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
impl GamePage {
    pub(crate) fn focus_section_for_test(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.slot_focus.focus(w, cx);
    }
    pub(crate) fn set_ext_slot_sections_for_test(
        &mut self,
        sections: Vec<irori_ui::extensions::RenderedSlotSection>,
    ) {
        self.ext_slots.set_sections(sections);
    }
}

#[cfg(test)]
#[path = "ext_slots_tests.rs"]
mod tests;

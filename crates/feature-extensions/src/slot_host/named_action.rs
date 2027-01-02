//! Interactive `ui.action` dispatch for named v2 `extension_slot` widgets.

use std::sync::Arc;

use gpui_kit::{App, Window};
use irori_core::GameId;
use irori_extensions::ui_slot_runner::invoke_slot_action;
use irori_extensions::{CallCancelledError, UiActionOutcome, UiSlotKind};
use irori_ui::components::ext_slot::{
    ExtSlotActionFn, apply_ext_slot_feedback, ext_slot_action_handler, restore_ext_slot_focus,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::AppState;
use irori_ui::{backend, run, toast};

use super::{build_slot_action_params, install_slot_host, is_ext_suppressed};

/// Build an interactive `ExtSlotActionFn` wired into `render_ext_slot_widget`
/// for a named extension slot (`UiSlotKind::Named`).
pub(super) fn named_slot_action_handler(
    ext_id: String,
    slot: UiSlotKind,
    scope_key: String,
    game: Option<(GameId, String)>,
) -> ExtSlotActionFn {
    ext_slot_action_handler(move |action_id, window, cx| {
        dispatch_named_slot_action(
            ext_id.clone(),
            slot.clone(),
            scope_key.clone(),
            game.clone(),
            action_id,
            window,
            cx,
        );
    })
}

/// Apply a validated `ui.action` outcome for a named slot: surface `copy_text`
/// and `notice`, replace the cached `UiSlotNode` in `SlotCache`, and notify.
pub(super) fn apply_named_slot_outcome(
    ext_id: &str,
    slot: &UiSlotKind,
    scope_key: &str,
    out: UiActionOutcome,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    apply_ext_slot_feedback(
        out.copy_text,
        out.notice,
        t("manage.addons.slot.copied"),
        window,
        cx,
    );
    let Some(node) = out.node else {
        return false;
    };
    let model = install_slot_host(cx);
    let mut replaced = false;
    model.update(cx, |m, cx| {
        if m.cache
            .replace_section_node(slot.clone(), scope_key, ext_id, node)
        {
            replaced = true;
            m.bump(cx);
            cx.refresh_windows();
        }
    });
    replaced
}

/// Execute `invoke_slot_action` off-thread for a `UiSlotKind::Named` control
/// (`Button` or `Tabs`), cancelling any superseded in-flight action for the
/// same `(slot, scope_key)`.
pub(super) fn dispatch_named_slot_action(
    ext_id: String,
    slot: UiSlotKind,
    scope_key: String,
    game: Option<(GameId, String)>,
    action_id: String,
    window: &mut Window,
    cx: &mut App,
) {
    if cx.try_global::<AppState>().is_none() || is_ext_suppressed(cx) {
        return;
    }
    let cancel_key = (slot.clone(), scope_key.clone());
    let model = install_slot_host(cx);
    let (seq, cancel) = model.update(cx, |m, _| {
        m.begin_named_action(slot.clone(), scope_key.clone())
    });

    let target_id = ext_id.clone();
    let host = Arc::clone(&backend(cx).ext_host);
    let game_ref = game.as_ref().map(|(id, title)| (id, title.as_str()));
    let params = build_slot_action_params(slot.clone(), &action_id, game_ref);
    let previous = window.focused(cx);
    let guard = cancel.clone();
    let slot_for_ipc = slot.clone();
    let task = run(cx, async move {
        invoke_slot_action(host, target_id, slot_for_ipc, params, cancel).await
    });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            if let Err(e) = cx.update(|w, cx| {
                let model = install_slot_host(cx);
                model.update(cx, |m, _| m.finish_named_action(&cancel_key, seq));
                if guard.is_cancelled() {
                    return;
                }
                match res {
                    Ok(out) => {
                        apply_named_slot_outcome(&ext_id, &slot, &scope_key, out, w, cx);
                    }
                    Err(err) if !CallCancelledError::is_in(&err) => {
                        tracing::warn!(ext_id = %ext_id, error = %err, "named extension ui.action failed");
                        let title = t_args("manage.addons.slot.action_failed", &[("ext", &ext_id)]);
                        restore_ext_slot_focus(previous.as_ref(), w, cx);
                        toast::notify_error(title, &err, w, cx);
                    }
                    Err(_) => {}
                }
            }) {
                tracing::debug!("named slot action UI update dropped: {e:#}");
            }
        })
        .detach();
}

#[cfg(test)]
#[path = "named_action_tests.rs"]
mod tests;

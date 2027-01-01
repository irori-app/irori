//! Explicit actions for the selected game. Menu creation only reads registration data.
use crate::backend;
use crate::components::ext_slot::apply_ext_slot_feedback;
use crate::extensions::{
    UiActionPayload, UiSlotKind,
    ext_host::{CommandTarget, RegisteredCommand},
    game_page_slot_payload, invoke_game_page_action,
};
use crate::i18n::{language, t};
use gpui_kit::TaskExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Window};
use irori_core::cmd_spec::CancellationToken;
use irori_core::{GameId, Runner};

pub fn append_extension_commands(mut menu: PopupMenu, id: &GameId, cx: &App) -> PopupMenu {
    if crate::models::viewer_mode(cx) {
        return menu;
    }
    let commands = backend(cx)
        .ext_host
        .commands(CommandTarget::GameMenu, &language());
    for command in commands.into_iter().take(6) {
        let id = id.clone();
        menu = menu.item(
            PopupMenuItem::new(command.label.clone())
                .icon(IconName::Puzzle)
                .on_click(move |_, w, cx| execute(&id, &command, w, cx)),
        );
    }
    menu
}

fn execute(id: &GameId, command: &RegisteredCommand, w: &mut Window, cx: &mut App) {
    let backend = backend(cx);
    let host = backend.ext_host.clone();
    if crate::models::viewer_mode(cx)
        || !host
            .commands(CommandTarget::GameMenu, &language())
            .contains(command)
    {
        return;
    }
    let Some(game) = backend.game(id) else { return };
    let steam = (game.runner() == Runner::Steam).then(|| game.app_name.clone());
    let payload = UiActionPayload {
        slot: UiSlotKind::GamePageSection,
        action_id: command.action_id.clone(),
        game: game_page_slot_payload(game.runner().id(), &game.app_name, &game.title, steam),
    };
    let rev = command.revision;
    let ext = command.ext_id.clone();
    let guard = host.clone();
    let task = crate::run(cx, async move {
        invoke_game_page_action(host, ext, payload, CancellationToken::new()).await
    });
    w.spawn(cx, async move |cx| {
        let result = task.await;
        cx.update(|w, cx| {
            if guard.extension_revision() != rev
                || guard.is_suppressed()
                || crate::models::viewer_mode(cx)
            {
                return;
            }
            match result {
                Ok(out) => apply_ext_slot_feedback(
                    out.copy_text,
                    out.notice,
                    t("game.compat.ext_copied"),
                    w,
                    cx,
                ),
                Err(err) => {
                    crate::toast::notify_error(t("game.compat.ext_action_failed"), &err, w, cx)
                }
            }
        })
    })
    .detach_and_log_err(cx);
}

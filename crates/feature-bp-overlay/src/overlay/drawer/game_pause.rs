//! Anti-cheat-safe manual offline game pause/resume controls in the in-game
//! overlay drawer.

use gpui_kit::assets::IconName;
use gpui_kit::{App, Context};
use irori_core::GameId;
use irori_services::game_pause::GamePauseStatus;
use irori_ui::i18n::t;

use super::OverlayDrawerView;
use super::rows::DrawerRowSpec;

#[derive(Default)]
pub(super) struct GamePauseUiState {
    pub(super) status: GamePauseStatus,
    busy: bool,
}

impl GamePauseUiState {
    pub(super) fn new(status: GamePauseStatus) -> Self {
        Self {
            status,
            busy: false,
        }
    }
}

/// Idempotently auto-resume `game_id` if the player paused it from the drawer.
pub(super) fn auto_resume_if_paused(game_id: GameId, cx: &App) {
    let b = irori_ui::backend(cx);
    if !b.hw.game_pause_status(&game_id).paused {
        return;
    }
    let b_task = b.clone();
    b.spawn(async move {
        b_task.hw.resume_if_manually_paused(&game_id).await;
    });
}

impl OverlayDrawerView {
    pub(super) fn can_pause_game(&self) -> bool {
        self.game_pause.status.supported || self.game_pause.status.paused
    }

    pub(super) fn is_game_paused(&self) -> bool {
        self.game_pause.status.paused
    }

    pub(super) fn refresh_game_pause(&mut self, cx: &mut Context<Self>) {
        if self.game_pause.busy {
            return;
        }
        let next = irori_ui::backend(cx).hw.game_pause_status(&self.game_id);
        if next != self.game_pause.status {
            let focus = self.focused_item(cx);
            self.game_pause.status = next;
            self.restore_focus(focus, cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_game_pause(&mut self, cx: &mut Context<Self>) {
        if self.game_pause.busy {
            return;
        }
        let target = !self.game_pause.status.paused;
        if target && !self.game_pause.status.supported {
            return;
        }
        let id = self.game_id.clone();
        let b = irori_ui::backend(cx);
        self.game_pause.busy = true;
        let task = irori_ui::run(cx, async move { b.hw.set_game_paused(&id, target).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.game_pause.busy = false;
                let focus = this.focused_item(cx);
                match result {
                    Ok(status) => {
                        this.game_pause.status = status;
                        this.status_banner = None;
                    }
                    Err(err) => {
                        tracing::debug!(?err, "overlay manual game pause toggle rejected");
                        this.game_pause.status =
                            irori_ui::backend(cx).hw.game_pause_status(&this.game_id);
                        this.set_status(t("bigpicture.quick.live_failed"), true, cx);
                    }
                }
                this.restore_focus(focus, cx);
                cx.notify();
            }) {
                tracing::debug!(?err, "overlay drawer closed before game pause finished");
            }
        })
        .detach();
    }

    pub(super) fn game_pause_row_spec(&self) -> DrawerRowSpec {
        if self.game_pause.status.paused {
            DrawerRowSpec {
                accent: true,
                ..DrawerRowSpec::badge(
                    "ov-pause-game",
                    IconName::Play,
                    t("bigpicture.overlay.drawer.resume_game_pause"),
                    t("bigpicture.overlay.drawer.paused"),
                )
            }
        } else {
            DrawerRowSpec::plain(
                "ov-pause-game",
                IconName::Pause,
                t("bigpicture.overlay.drawer.pause_game"),
            )
        }
    }
}

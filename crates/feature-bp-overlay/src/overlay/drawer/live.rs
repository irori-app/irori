//! Only the transient MangoHud file belongs to a match. Keep edits out of
//! the stored profile and redraw from the service's read-back.
use super::{
    OverlayDrawerView,
    state::{DrawerPane, DrawerRow},
};
use gpui_kit::Context;
use irori_services::mangohud::MangoState;
use irori_ui::i18n::t;
use irori_ui_dialogs::perf::perf_domain::{fps_cap_options, step_slice};
use std::time::Instant;

pub(super) fn profile(
    game_id: &irori_core::GameId,
    cx: &gpui_kit::App,
) -> irori_settings_schema::GameSettings {
    let app = &irori_ui::models(cx).settings.read(cx).app;
    let backend = irori_ui::backend(cx);
    let mut defaults = app.game.clone();
    defaults.sandbox = app.store_sandbox_for(&game_id.runner);
    if let Some(overrides) = backend.settings.cached_overrides(game_id) {
        overrides.apply(&defaults)
    } else {
        defaults
    }
}

#[derive(Default)]
pub(super) struct LiveControls {
    pub(super) started: Option<Instant>,
    pub(super) hud: Option<MangoState>,
    pub(super) undo: Option<MangoState>,
    pub(super) trial: Option<MangoState>,
    pub(super) busy: bool,
    pub(super) gs_busy: bool,
}

impl LiveControls {
    pub(super) fn new(started: Option<Instant>) -> Self {
        Self {
            started,
            ..Self::default()
        }
    }
    fn next(&self, row: &DrawerRow, step: isize) -> Option<MangoState> {
        let mut next = self.hud?;
        match row {
            DrawerRow::SessionFps if next.limits => {
                next.fps_limit = step_slice(&fps_cap_options(next.fps_limit), next.fps_limit, step);
            }
            DrawerRow::SessionHud => next.visible = !next.visible,
            DrawerRow::UndoSession => return self.undo,
            _ => return None,
        }
        Some(next)
    }
}

impl OverlayDrawerView {
    pub(super) fn trial_allowed(&self) -> bool {
        self.live.hud.is_some_and(|m| m.limits || cfg!(windows))
            && (!self.gamescope_live.available || self.gamescope_live.fps_limit == 0)
    }

    pub(super) fn adjust_trial(&mut self, row: &DrawerRow, step: isize, cx: &mut Context<Self>) {
        if let Some(draft) = self.live.trial.as_mut() {
            match row {
                DrawerRow::TrialFps => {
                    draft.fps_limit =
                        step_slice(&fps_cap_options(draft.fps_limit), draft.fps_limit, step)
                }
                DrawerRow::TrialHud => draft.visible = !draft.visible,
                _ => return,
            }
            self.draft.preset = super::profiles::Preset::Custom;
            cx.notify();
        }
    }

    pub(super) fn open_trial(&mut self, cx: &mut Context<Self>) {
        self.set_preset(super::profiles::Preset::Balanced, cx);
        self.stack.push(DrawerPane::QuickTrial);
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    pub(super) fn apply_trial(&mut self, cx: &mut Context<Self>) {
        let Some(mut draft) = self.live.trial else {
            return;
        };
        if let Some(current) = self.live.hud.filter(|s| !s.limits) {
            draft = MangoState {
                visible: draft.visible,
                ..current
            };
        }
        if self.live.busy || self.live.gs_busy {
            return;
        }
        if !self.trial_allowed() || self.live.started.is_none() {
            self.set_status(t("bigpicture.quick.live_failed"), true, cx);
        } else if self.live.hud != Some(draft) {
            self.sync_session(Some((draft, false)), cx);
        }
    }

    pub(super) fn step_session(&mut self, row: &DrawerRow, step: isize, cx: &mut Context<Self>) {
        if let Some(next) = self.live.next(row, step) {
            if self.gamescope_live.available
                && self.gamescope_live.fps_limit > 0
                && next.fps_limit.is_some()
                && self.live.hud.is_some_and(|h| h.fps_limit != next.fps_limit)
            {
                return;
            }
            self.sync_session(Some((next, *row == DrawerRow::UndoSession)), cx);
        }
    }

    pub(super) fn sync_session(
        &mut self,
        edit: Option<(MangoState, bool)>,
        cx: &mut Context<Self>,
    ) {
        let Some(started) = self.live.started else {
            return;
        };
        if self.live.busy {
            return;
        }
        self.live.busy = true;
        let old = self.live.hud;
        let id = self.game_id.clone();
        let backend = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            irori_services_media_tuning::overlay::overlay_mangohud(
                backend,
                id,
                started,
                old.zip(edit.map(|e| e.0)),
            )
            .await
        });
        cx.spawn(async move |this, cx| {
            let response = task.await;
            this.update(cx, |this, cx| {
                this.live.busy = false;
                let focus = this.focused_item(cx);
                match response {
                    Ok(state) => {
                        if let Some((_, undo)) = edit {
                            this.live.undo = if undo { None } else { old };
                            this.status_banner = (this.stack.current() == DrawerPane::QuickTrial)
                                .then(|| {
                                    let label = if undo {
                                        t("bigpicture.overlay.drawer.restored")
                                    } else {
                                        t("bigpicture.perf.active_now")
                                    };
                                    (
                                        format!(
                                            "{} · {}",
                                            label,
                                            t("bigpicture.quick.this_session")
                                        )
                                        .into(),
                                        false,
                                    )
                                });
                        } else if old != state {
                            this.live.undo = this.session_undo(state, cx);
                        }
                        this.live.hud = state;
                        this.remember_session(cx);
                    }
                    Err(err) => {
                        tracing::debug!(?err, "session control unavailable");
                        this.live.undo = None;
                        this.live.hud = None;
                        if edit.is_some() {
                            this.set_status(t("bigpicture.quick.live_failed"), true, cx);
                            this.sync_session(None, cx);
                        }
                    }
                }
                let target = if focus == Some(DrawerRow::UndoSession) && this.live.undo.is_none() {
                    if this.stack.current() == DrawerPane::QuickTrial && this.trial_allowed() {
                        Some(DrawerRow::ApplyTrial)
                    } else {
                        Some(DrawerRow::OpenTrial)
                    }
                } else {
                    focus
                };
                this.restore_focus(target, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn ask_end(&mut self, restart: bool, cx: &mut Context<Self>) {
        self.stack.push(DrawerPane::EndSession(restart));
        self.scroll.scroll_to_item(0);
        cx.notify();
    }
    pub(super) fn confirm_end(&mut self, cx: &mut Context<Self>) {
        let DrawerPane::EndSession(restart) = self.stack.current() else {
            return;
        };
        let Some(started) = self.live.started else {
            self.set_status(t("bigpicture.overlay.output_unavailable"), true, cx);
            return;
        };
        let task = irori_ui_bigpicture::overlay_state::finish_session(
            self.game_id.clone(),
            started,
            restart,
            cx,
        );
        cx.spawn(async move |_, _| {
            if let Err(err) = task.await {
                tracing::warn!(?err, "could not end game session");
            }
        })
        .detach();
        (self.on_close)(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cap_respects_external_owner_and_hud_keeps_cap() {
        let state = MangoState {
            visible: false,
            limits: false,
            fps_limit: None,
        };
        let live = LiveControls {
            hud: Some(state),
            ..Default::default()
        };
        assert_eq!(live.next(&DrawerRow::SessionFps, 1), None);
        assert_eq!(
            live.next(&DrawerRow::SessionHud, 1),
            Some(MangoState {
                visible: true,
                ..state
            })
        );
        assert_eq!(
            LiveControls::default().next(&DrawerRow::SessionHud, 1),
            None
        );
    }
    #[test]
    fn custom_cap_and_undo_keep_visibility() {
        let state = MangoState {
            visible: true,
            limits: true,
            fps_limit: Some(171),
        };
        let mut live = LiveControls {
            hud: Some(state),
            ..Default::default()
        };
        let next = live.next(&DrawerRow::SessionFps, 1);
        assert_eq!(
            next,
            Some(MangoState {
                fps_limit: Some(180),
                ..state
            })
        );
        live.hud = next;
        live.undo = Some(state);
        assert_eq!(live.next(&DrawerRow::UndoSession, 1), Some(state));
    }
}

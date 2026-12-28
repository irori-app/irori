//! Only the detour from Changed stages edits. Rebase the edited keys on the
//! latest overrides at commit so unrelated changes and inheritance survive.
use super::{FormTarget, SettingsForm};
use crate::form::ReturnToChanged;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::{Context, Div, ParentElement as _, Styled as _, Window};
use irori_settings_schema::GameSettingsOverrides;
use irori_ui::{backend, i18n::t};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::form) struct Draft {
    reset: bool,
    changes: BTreeMap<&'static str, Value>,
}

impl Draft {
    pub(in crate::form) fn stage(&mut self, path: &'static str, value: &Value) -> bool {
        if !path.starts_with("gamescope.")
            && !matches!(
                path,
                "enableFSR"
                    | "enableWineWayland"
                    | "enableDXVKFpsLimit"
                    | "DXVKFpsCap"
                    | "iroriFpsLimiter"
            )
        {
            return false;
        }
        self.changes.insert(path, value.clone());
        true
    }

    pub(super) fn reset_group(&mut self) {
        self.reset = true;
        self.changes
            .retain(|path, _| !path.starts_with("gamescope."));
    }

    pub(in crate::form) fn apply_to(&self, overrides: &mut GameSettingsOverrides) {
        if self.reset {
            overrides.reset("gamescope");
        }
        for (&path, value) in &self.changes {
            if let Some(key) = path.strip_prefix("gamescope.") {
                let gs = overrides
                    .0
                    .entry("gamescope")
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(fields) = gs.as_object_mut() {
                    fields.insert(key.into(), value.clone());
                }
            } else {
                overrides.set(path, value.clone());
            }
        }
    }
}

impl SettingsForm {
    /// Treat a width and height as a single write, including a return to Auto.
    pub(super) fn save_resolution(
        &mut self,
        output: bool,
        width: &str,
        height: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let assign = |gs: &mut irori_settings_schema::GamescopeSettings| {
            if gs.is_enabled() && !gs.sets_window() {
                gs.enabled = Some(true);
            }
            if output {
                gs.upscale_width = width.into();
                gs.upscale_height = height.into();
            } else {
                gs.game_width = width.into();
                gs.game_height = height.into();
            }
        };
        if let FormTarget::Game(id) = &self.target {
            let mut direct = Draft::default();
            let patch = self.gamescope_draft.as_mut().unwrap_or(&mut direct);
            let (a, b_path) = if output {
                ("gamescope.upscaleWidth", "gamescope.upscaleHeight")
            } else {
                ("gamescope.gameWidth", "gamescope.gameHeight")
            };
            patch.changes.insert(a, width.into());
            patch.changes.insert(b_path, height.into());
            let gs = &self.effective.gamescope;
            if gs.is_enabled() && !gs.sets_window() {
                patch.changes.insert("gamescope.iroriEnabled", true.into());
            }
            if self.gamescope_draft.is_none() {
                let mut overrides = b.settings.overrides(id);
                direct.apply_to(&mut overrides);
                b.settings.replace_overrides(id, overrides);
            }
        } else {
            b.settings.update_app(|s| assign(&mut s.game.gamescope));
        }
        self.reload(w, cx);
    }

    pub(crate) fn begin_gamescope_draft(&mut self, cx: &mut Context<Self>) {
        self.gamescope_draft = Some(Draft::default());
        cx.notify();
    }

    pub(crate) fn end_gamescope_draft(
        &mut self,
        save: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.gamescope_draft.take() else {
            return;
        };
        if save
            && let FormTarget::Game(id) = &self.target
            && (draft.reset || !draft.changes.is_empty())
        {
            let b = backend(cx);
            let mut overrides = b.settings.overrides(id);
            draft.apply_to(&mut overrides);
            b.settings.replace_overrides(id, overrides);
            if draft.changes.contains_key("DXVKFpsCap") {
                self.mirror_fps_cap(self.selected_fps_cap(), cx);
            }
        }
        self.reload(w, cx);
    }

    pub(super) fn draft_actions(&self, cx: &Context<Self>) -> Div {
        let finish = |save| {
            cx.listener(move |this, _, w, cx| {
                this.end_gamescope_draft(save, w, cx);
                cx.emit(ReturnToChanged);
            })
        };
        h_flex()
            .w_full()
            .justify_end()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("gs-cancel")
                    .small()
                    .outline()
                    .label(t("settings.common.cancel"))
                    .on_click(finish(false)),
            )
            .child(
                Button::new("gs-apply")
                    .small()
                    .primary()
                    .label(t("settings.gamescope.apply_return"))
                    .on_click(finish(true)),
            )
    }
}

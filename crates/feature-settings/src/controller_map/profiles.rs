//! Per-game controller remap profile management for [`ButtonMapPanel`].

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, SharedString, Window};
use irori_bigpicture::gamepad::{self, ControllerInfo, ControllerKind};
use irori_core::controller_prefs::{ControllerPrefs, DEFAULT_GAME_PROFILE_ID};
use irori_ui::i18n::{t, t_args};

use crate::controllers::kind_label;

use super::{ButtonMapPanel, ProfileNameMode};

impl ButtonMapPanel {
    pub(super) fn set_game_remap_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let mut next = Self::prefs(cx);
        if next.game_remap_enabled != enabled {
            next.game_remap_enabled = enabled;
            Self::save(next, cx);
            cx.notify();
        }
    }

    pub(super) fn select_game_profile(
        &mut self,
        profile_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let mut next = Self::prefs(cx);
        next.active_game_profile = profile_id.filter(|id| id != DEFAULT_GAME_PROFILE_ID);
        Self::save(next, cx);
        self.profile_name_mode = None;
        self.stop_editing(cx);
        cx.notify();
    }

    pub(super) fn open_profile_create(
        &mut self,
        clone_from: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_editing(cx);
        self.profile_name_mode = Some(ProfileNameMode::Create { clone_from });
        self.profile_name_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn open_profile_rename(
        &mut self,
        profile_id: String,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_editing(cx);
        self.profile_name_mode = Some(ProfileNameMode::Rename { profile_id });
        self.profile_name_input.update(cx, |input, cx| {
            input.set_value(current_name, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn cancel_profile_name(&mut self, cx: &mut Context<Self>) {
        if self.profile_name_mode.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn commit_profile_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.profile_name_mode.take() else {
            return;
        };
        let typed = self.profile_name_input.read(cx).value().trim().to_owned();
        let mut next = Self::prefs(cx);
        match mode {
            ProfileNameMode::Create { clone_from } => {
                let id = next.create_game_profile(&typed, clone_from.as_deref());
                let name = next
                    .game_profile(&id)
                    .map(|p| p.name.clone())
                    .unwrap_or(typed);
                Self::save(next, cx);
                window.push_notification(
                    Notification::success(t_args(
                        "settings.controller_map.games.profile_created_toast",
                        &[("profile", name.as_str())],
                    )),
                    cx,
                );
            }
            ProfileNameMode::Rename { profile_id } => {
                if next.rename_game_profile(&profile_id, &typed) {
                    Self::save(next, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn delete_active_game_profile(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = Self::prefs(cx);
        let active_id = next.active_game_profile_id().to_owned();
        if active_id == DEFAULT_GAME_PROFILE_ID {
            return;
        }
        let name = next
            .game_profile(&active_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| active_id.clone());
        if next.delete_game_profile(&active_id) {
            Self::save(next, cx);
            self.profile_name_mode = None;
            self.stop_editing(cx);
            window.push_notification(
                Notification::info(t_args(
                    "settings.controller_map.games.profile_deleted_toast",
                    &[("profile", name.as_str())],
                )),
                cx,
            );
            cx.notify();
        }
    }

    pub(super) fn active_profile_display_name(prefs: &ControllerPrefs) -> SharedString {
        match prefs.active_game_profile_id() {
            DEFAULT_GAME_PROFILE_ID => t("settings.controller_map.games.profile_default"),
            id => prefs
                .game_profile(id)
                .map(|p| SharedString::from(p.name.clone()))
                .unwrap_or_else(|| t("settings.controller_map.games.profile_default")),
        }
    }

    pub(super) fn active_game_pad(shown: ControllerKind, cx: &App) -> ControllerInfo {
        gamepad::model(cx)
            .and_then(|m| m.read(cx).primary().cloned())
            .or_else(|| gamepad::controllers().into_iter().next())
            .unwrap_or_else(|| ControllerInfo::new(kind_label(shown), shown, None, None))
    }
}

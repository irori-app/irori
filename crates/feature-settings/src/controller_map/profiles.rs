//! Per-game controller remap profile management for [`ButtonMapPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, SharedString, Window};
use irori_bigpicture::gamepad::{ControllerInfo, ControllerKind};
use irori_core::GameId;
use irori_core::controller_prefs::{ControllerPrefs, DEFAULT_GAME_PROFILE_ID};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::controllers::{active_controller, kind_label};
use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};

use super::{ButtonMapPanel, ProfileNameMode};

/// Count how many non-DLC games in `game_ids` override `iroriControllerProfile`
/// to `profile_id`. Performs disk reads on cache miss; call off the UI thread.
pub(super) fn count_games_using_profile(
    settings: &irori_services::SettingsService,
    game_ids: &[GameId],
    profile_id: &str,
) -> usize {
    game_ids
        .iter()
        .filter(|id| {
            settings
                .game_string_override(id, "iroriControllerProfile")
                .is_some_and(|v| v.trim() == profile_id)
        })
        .count()
}

pub(super) fn delete_profile_description(profile_name: &str, game_count: usize) -> SharedString {
    match game_count {
        0 => t_args(
            "settings.controller_map.games.profile_delete_confirm",
            &[("profile", profile_name)],
        ),
        1 => t_args(
            "settings.controller_map.games.profile_delete_in_use_one",
            &[("profile", profile_name), ("count", "1")],
        ),
        n => {
            let count_str = n.to_string();
            t_args(
                "settings.controller_map.games.profile_delete_in_use_other",
                &[("profile", profile_name), ("count", count_str.as_str())],
            )
        }
    }
}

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

    pub(super) fn confirm_delete_active_game_profile(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.deleting_profile {
            return;
        }
        let prefs = Self::prefs(cx);
        let active_id = prefs.active_game_profile_id().to_owned();
        if active_id == DEFAULT_GAME_PROFILE_ID {
            return;
        }
        let name = prefs
            .game_profile(&active_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| active_id.clone());
        let game_ids: Vec<GameId> = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| !g.is_dlc)
            .map(|g| g.id())
            .collect();
        let open_modal = |name: &str,
                          count: usize,
                          target_id: String,
                          this: gpui_kit::WeakEntity<Self>,
                          window: &mut Window,
                          cx: &mut App| {
            let description = delete_profile_description(name, count);
            open_confirm_dialog(
                ConfirmDialogSpec {
                    id_prefix: "delete-controller-profile",
                    icon: IconName::Trash,
                    title: t("settings.controller_map.games.profile_delete"),
                    description,
                    confirm_label: t("settings.common.remove"),
                    danger: true,
                },
                move |window, cx| {
                    let target_id = target_id.clone();
                    let _ = this.update(cx, |panel, cx| {
                        panel.delete_game_profile_by_id(&target_id, window, cx);
                    });
                },
                window,
                cx,
            );
        };
        let this = cx.entity().downgrade();
        if game_ids.is_empty() {
            open_modal(&name, 0, active_id, this, window, cx);
            return;
        }
        self.deleting_profile = true;
        let backend_handle = backend(cx).clone();
        let profile_for_scan = active_id.clone();
        let count_task = irori_ui::state::run_infallible(cx, async move {
            let b = backend_handle;
            let b_scan = b.clone();
            b.spawn_blocking(move || {
                count_games_using_profile(&b_scan.settings, &game_ids, &profile_for_scan)
            })
            .await
            .unwrap_or(0)
        });
        let window_handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let count = count_task.await.unwrap_or(0);
            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |panel, _| panel.deleting_profile = false);
                open_modal(&name, count, active_id.clone(), this.clone(), window, cx);
            });
        })
        .detach();
    }

    pub(super) fn delete_game_profile_by_id(
        &mut self,
        profile_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if profile_id == DEFAULT_GAME_PROFILE_ID {
            return;
        }
        let mut next = Self::prefs(cx);
        let name = next
            .game_profile(profile_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| profile_id.to_owned());
        if next.delete_game_profile(profile_id) {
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

    #[cfg(test)]
    pub(super) fn delete_active_game_profile(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_id = Self::prefs(cx).active_game_profile_id().to_owned();
        self.delete_game_profile_by_id(&active_id, window, cx);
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
        active_controller(cx)
            .unwrap_or_else(|| ControllerInfo::new(kind_label(shown), shown, None, None))
    }
}

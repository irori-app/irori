//! Per-game controller remap profile management for [`ButtonMapPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, SharedString, Window};
use irori_core::GameId;
use irori_settings_schema::controller_prefs::{
    ControllerPrefs, DEFAULT_GAME_PROFILE_ID, GameRemapPreset,
};
use irori_ui::gamepad::{ControllerInfo, ControllerKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::controllers::{active_controller, kind_label};
use irori_ui::settings_widgets::{ConfirmDialogSpec, open_confirm_dialog};

use super::{ButtonMapPanel, ProfileNameMode};

pub(super) fn games_using_profile(
    settings: &irori_services::SettingsService,
    games: &[(GameId, String)],
    profile_id: &str,
) -> Vec<(GameId, String)> {
    let mut out: Vec<(GameId, String)> = games
        .iter()
        .filter(|(id, _)| {
            settings
                .game_string_override(id, "iroriControllerProfile")
                .is_some_and(|v| v.trim() == profile_id)
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        a.1.to_ascii_lowercase()
            .cmp(&b.1.to_ascii_lowercase())
            .then_with(|| a.1.cmp(&b.1))
    });
    out
}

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
        n => t_args(
            "settings.controller_map.games.profile_delete_in_use_other",
            &[("profile", profile_name), ("count", &n.to_string())],
        ),
    }
}

fn open_delete_modal(
    name: &str,
    count: usize,
    target_id: String,
    this: gpui_kit::WeakEntity<ButtonMapPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    open_confirm_dialog(
        ConfirmDialogSpec {
            id_prefix: "delete-controller-profile",
            icon: IconName::Trash,
            title: t("settings.controller_map.games.profile_delete"),
            description: delete_profile_description(name, count),
            confirm_label: t("settings.common.remove"),
            danger: true,
        },
        move |w, cx| {
            let id = target_id.clone();
            let _ = this.update(cx, |panel, cx| panel.delete_game_profile_by_id(&id, w, cx));
        },
        window,
        cx,
    );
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

    pub(super) fn set_virtual_xbox_pad(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let mut next = Self::prefs(cx);
        if next.virtual_xbox_pad != enabled {
            next.virtual_xbox_pad = enabled;
            Self::save(next, cx);
            cx.notify();
        }
    }

    pub(super) fn set_dsu_server_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let mut next = Self::prefs(cx);
        if next.dsu_server_enabled != enabled {
            next.dsu_server_enabled = enabled;
            Self::save(next, cx);
            backend(cx).sync_dsu_server();
            cx.notify();
        }
    }

    pub(super) fn configure_dsu_emulators(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx).clone();
        let task =
            irori_ui::state::run_infallible(
                cx,
                async move { b.configure_emulators_for_dsu().await },
            );
        cx.spawn_in(window, async move |_, cx| {
            let updated = task.await.unwrap_or_default();
            if let Err(err) = cx.update(|window, cx| {
                let msg = if updated.is_empty() {
                    t("settings.controller_map.games.dsu_configure_none")
                } else {
                    let list = updated.join(", ");
                    t_args(
                        "settings.controller_map.games.dsu_configure_done",
                        &[("emulators", list.as_str())],
                    )
                };
                window.push_notification(Notification::info(msg), cx);
            }) {
                tracing::debug!(?err, "settings window closed before DSU notice");
            }
        })
        .detach();
    }

    pub(super) fn select_game_profile(
        &mut self,
        profile_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let mut next = Self::prefs(cx);
        next.active_game_profile = profile_id.filter(|id| id != DEFAULT_GAME_PROFILE_ID);
        Self::save(next, cx);
        self.profile_usage_for = None;
        self.profile_usage_games.clear();
        self.profile_name_mode = None;
        self.stop_editing(cx);
        cx.notify();
    }

    pub(super) fn ensure_profile_usage_loaded(&mut self, active_id: &str, cx: &mut Context<Self>) {
        if self.profile_usage_for.as_deref() == Some(active_id) {
            return;
        }
        let target_id = active_id.to_owned();
        self.profile_usage_for = Some(target_id.clone());
        self.profile_usage_games.clear();
        let games: Vec<(GameId, String)> = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| !g.is_dlc)
            .map(|g| (g.id(), g.title.clone()))
            .collect();
        if games.is_empty() {
            self.profile_usage_games.clear();
            return;
        }
        let b = backend(cx).clone();
        let scan_id = target_id.clone();
        let task = irori_ui::state::run_infallible(cx, async move {
            let b_scan = b.clone();
            b.spawn_blocking(move || games_using_profile(&b_scan.settings, &games, &scan_id))
                .await
                .unwrap_or_default()
        });
        cx.spawn(async move |this, cx| {
            let found = task.await.unwrap_or_default();
            if let Err(err) = this.update(cx, |panel, cx| {
                if panel.profile_usage_for.as_deref() == Some(target_id.as_str()) {
                    panel.profile_usage_games = found;
                    cx.notify();
                }
            }) {
                tracing::debug!(?err, "profile usage scan completed after panel closed");
            }
        })
        .detach();
    }

    pub(super) fn create_profile_from_preset(
        &mut self,
        preset: GameRemapPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = Self::prefs(cx);
        let shown = irori_ui::gamepad::bindings::ButtonMap::from_prefs(&next)
            .display_kind(Self::actual_kind(cx));
        let pad = Self::active_game_pad(shown, cx);
        let key = pad.identity().profile_key();
        next.sdl_profiles
            .entry(key.clone())
            .or_insert_with(|| pad.sdl_profile());
        let id = next.create_game_profile_with_preset(preset.default_name(), &[key], preset);
        let name = next
            .game_profile(&id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| preset.default_name().to_owned());
        Self::save(next, cx);
        self.profile_usage_for = None;
        self.profile_usage_games.clear();
        self.profile_name_mode = None;
        self.stop_editing(cx);
        window.push_notification(
            Notification::success(t_args(
                "settings.controller_map.games.profile_created_toast",
                &[("profile", name.as_str())],
            )),
            cx,
        );
        cx.notify();
    }

    fn open_profile_editor(
        &mut self,
        mode: ProfileNameMode,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_editing(cx);
        self.profile_name_mode = Some(mode);
        self.profile_name_input.update(cx, |input, cx| {
            input.set_value(initial, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn open_profile_create(
        &mut self,
        clone_from: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_profile_editor(
            ProfileNameMode::Create { clone_from },
            String::new(),
            window,
            cx,
        );
    }

    pub(super) fn open_profile_rename(
        &mut self,
        profile_id: String,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_profile_editor(
            ProfileNameMode::Rename { profile_id },
            current_name,
            window,
            cx,
        );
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
        let this = cx.entity().downgrade();
        if game_ids.is_empty() {
            open_delete_modal(&name, 0, active_id, this, window, cx);
            return;
        }
        self.deleting_profile = true;
        let (b, scan_id) = (backend(cx).clone(), active_id.clone());
        let count_task = irori_ui::state::run_infallible(cx, async move {
            let b_scan = b.clone();
            b.spawn_blocking(move || {
                count_games_using_profile(&b_scan.settings, &game_ids, &scan_id)
            })
            .await
            .unwrap_or(0)
        });
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let count = count_task.await.unwrap_or(0);
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |panel, _| panel.deleting_profile = false);
                open_delete_modal(&name, count, active_id.clone(), this.clone(), window, cx);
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
            self.profile_usage_for = None;
            self.profile_usage_games.clear();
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

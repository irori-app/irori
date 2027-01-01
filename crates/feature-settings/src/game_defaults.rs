//! Reset action and body container for `Settings -> Game defaults`.

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Window};
use irori_settings_schema::{AppSettings, FirewallMode, GameSettings};
use irori_ui::backend;
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::t;

use crate::launch_programs::CapsuleBtnExt as _;
use crate::view::SettingsView;
use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};

/// Whether any setting owned by `Settings -> Game defaults` differs from
/// Irori's defaults (excluding save-sync and Ludusavi fields owned by
/// `Saves & backup`, and including per-store sandbox defaults and Windows
/// firewall mode).
pub(crate) fn game_defaults_customized(app: &AppSettings) -> bool {
    let default_game = GameSettings::default();
    let effective = GameSettings {
        auto_sync_saves: default_game.auto_sync_saves,
        ludusavi_auto_backup: default_game.ludusavi_auto_backup,
        ludusavi_interval: default_game.ludusavi_interval,
        ..app.game.clone()
    };
    effective != default_game
        || !app.store_sandbox.is_empty()
        || app.firewall_mode != FirewallMode::default()
}

/// Restore all settings owned by `Settings -> Game defaults` while preserving
/// `Saves & backup` preferences (`auto_sync_saves`, `ludusavi_auto_backup`,
/// `ludusavi_interval`).
pub(crate) fn reset_game_defaults(app: &mut AppSettings) {
    app.game = GameSettings {
        auto_sync_saves: app.game.auto_sync_saves,
        ludusavi_auto_backup: app.game.ludusavi_auto_backup,
        ludusavi_interval: app.game.ludusavi_interval,
        ..GameSettings::default()
    };
    app.store_sandbox.clear();
    app.firewall_mode = FirewallMode::default();
}

impl SettingsView {
    /// Populate the process-wide Linux HUD probe once off the UI thread so the
    /// Performance card and form know whether MangoHud is installed.
    pub(crate) fn probe_linux_hud_env(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cfg!(target_os = "linux")
            || irori_runtime::hud::hardware_linux::cached_linux_hud_env().is_some()
        {
            return;
        }
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let _ = b
                .spawn_blocking(irori_runtime::hud::hardware_linux::detect_linux_hud_env)
                .await;
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let _ = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(form) = this.defaults_form() {
                    form.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_game_defaults_header_action(&self, cx: &mut Context<Self>) -> AnyElement {
        CapsuleBtn::outline("game-defaults-reset", t("settings.game_defaults.reset"))
            .btn_icon(IconName::RotateCcw)
            .off(!game_defaults_customized(&backend(cx).settings.app()))
            .on_press(
                cx.listener(|this, _, window, cx| this.confirm_reset_game_defaults(window, cx)),
            )
            .into_any_element()
    }

    fn confirm_reset_game_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "game-defaults-reset",
                icon: IconName::RotateCcw,
                title: t("settings.game_defaults.reset.title"),
                description: t("settings.game_defaults.reset.description"),
                confirm_label: t("settings.game_defaults.reset.confirm"),
                danger: true,
            },
            |window, cx| {
                backend(cx).settings.update_app(reset_game_defaults);
                window.push_notification(
                    Notification::success(t("settings.game_defaults.reset.done")),
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(crate) fn render_game_defaults_body(&self, _cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .gap_3()
            .children(self.defaults_form().cloned())
            .children((self.defaults_tab == "wine").then(|| self.app_form().clone()))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;

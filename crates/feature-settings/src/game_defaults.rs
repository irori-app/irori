//! Actionable tab banners and reset action for `Settings -> Game defaults`.

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, Window, div,
};
use irori_core::settings::{AppSettings, FirewallMode, GameSettings};
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, PillTone, status_banner};
use irori_ui::i18n::{t, t_args};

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

    pub(crate) fn render_game_defaults_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let banner = (self.defaults_tab() == "wine" && !cfg!(windows))
            .then(|| self.render_wine_prefix_banner(cx))
            .flatten();
        v_flex()
            .w_full()
            .gap_3()
            .children(banner)
            .children(self.defaults_form().cloned())
            .into_any_element()
    }

    fn render_wine_prefix_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let app = backend(cx).settings.app();
        let shared_prefix = app.game.wine_prefix.trim();
        if shared_prefix.is_empty() {
            return None;
        }
        let msg = format!(
            "{}: {}",
            t("settings.game_defaults.wine.shared_title"),
            t_args(
                "settings.game_defaults.wine.shared_help",
                &[("folder", shared_prefix)],
            )
        );
        let reset_btn = CapsuleBtn::outline(
            "defaults-wine-reset-prefix",
            t("settings.game_defaults.wine.reset_prefix"),
        )
        .on_press(|_, window, cx| {
            backend(cx)
                .settings
                .update_app(|s| s.game.wine_prefix.clear());
            window.push_notification(
                Notification::success(t("settings.game_defaults.wine.reset_prefix_done")),
                cx,
            );
        });
        Some(
            div()
                .w_full()
                .debug_selector(|| "defaults-wine-shared-prefix".into())
                .child(status_banner(
                    "defaults-wine-shared-prefix".into(),
                    IconName::TriangleAlert,
                    PillTone::Warning,
                    msg.into(),
                    Some(reset_btn.into_any_element()),
                    cx,
                ))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::SandboxSettings;

    #[test]
    fn customized_ignores_saves_and_backup_fields() {
        let mut app = AppSettings::default();
        assert!(!game_defaults_customized(&app));

        app.game.auto_sync_saves = !app.game.auto_sync_saves;
        app.game.ludusavi_auto_backup = !app.game.ludusavi_auto_backup;
        app.game.ludusavi_interval = 30;
        assert!(!game_defaults_customized(&app));
    }

    #[test]
    fn customized_and_reset_cover_store_sandbox_and_firewall_mode() {
        let mut app = AppSettings::default();
        app.game.auto_sync_saves = true;
        app.game.ludusavi_auto_backup = true;
        app.game.ludusavi_interval = 60;
        let default_verbose = GameSettings::default().verbose_logs;
        app.game.verbose_logs = !default_verbose;
        app.store_sandbox.insert(
            "gog".into(),
            SandboxSettings {
                no_network: true,
                no_home: false,
            },
        );
        app.firewall_mode = FirewallMode::Temporary;

        assert!(game_defaults_customized(&app));

        reset_game_defaults(&mut app);

        assert!(!game_defaults_customized(&app));
        assert_eq!(app.game.verbose_logs, default_verbose);
        assert!(app.store_sandbox.is_empty());
        assert_eq!(app.firewall_mode, FirewallMode::default());
        assert!(app.game.auto_sync_saves);
        assert!(app.game.ludusavi_auto_backup);
        assert_eq!(app.game.ludusavi_interval, 60);
    }

    #[test]
    fn store_sandbox_or_firewall_alone_marks_customized() {
        let mut with_store = AppSettings::default();
        with_store
            .store_sandbox
            .insert("epic".into(), SandboxSettings::default());
        assert!(game_defaults_customized(&with_store));

        let with_fw = AppSettings {
            firewall_mode: FirewallMode::Temporary,
            ..AppSettings::default()
        };
        assert!(game_defaults_customized(&with_fw));
    }
}

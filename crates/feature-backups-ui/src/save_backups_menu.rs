//! Shared Heronite-style `Saves >` submenu, on-demand Ludusavi installation,
//! and direct "Go to save folder" action used across Recent, Library, and Game
//! Page menus.

use irori_services_backups::BackupsServiceExt as _;
use std::sync::Arc;

use futures::channel::oneshot;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{App, ParentElement as _, SharedString, Styled as _, Window, div, px, rems};
use irori_core::cmd_spec::CancellationToken;
use irori_core::{GameId, GameInfo};
use irori_services_backups::ludusavi::can_install;
use serde_json::Value;

use crate::save_backups::{
    offers_backups, open_folder, open_save_backups_sheet, report_backup, report_install,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run};

/// Optional store cloud-save sync callback provided by feature-game callers.
pub type SyncSavesCallback = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// Spawn a lightweight listener that pushes the "Installing Ludusavi…" toast
/// only if the background task actually triggers an on-demand download.
fn spawn_install_notice(window: &mut Window, cx: &mut App) -> impl FnOnce() + Send + use<> {
    let (tx, rx) = oneshot::channel::<()>();
    window
        .spawn(cx, async move |cx| {
            if rx.await.is_ok() {
                let _ = cx.update(|window, cx| {
                    window.push_notification(Notification::info(t("ui.backups.installing")), cx);
                });
            }
        })
        .detach();
    move || {
        let _ = tx.send(());
    }
}

/// Back up `id`'s saves now, installing Ludusavi automatically first when
/// missing, and notify the user of the outcome.
pub fn back_up_now(id: &GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let game = b
        .game(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let notify_install = spawn_install_notice(window, cx);
    let id = id.clone();
    let task = run(cx, async move {
        b.back_up_saves_or_install(&id, notify_install).await
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| report_backup(&game, result, window, cx));
        })
        .detach();
}

/// Locate `id`'s on-disk save folder (installing Ludusavi on demand if needed)
/// and open it in the system file manager.
pub fn open_save_folder(id: &GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let game = b
        .game(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let notify_install = spawn_install_notice(window, cx);
    let id = id.clone();
    let task = run(
        cx,
        async move { b.find_save_folder(&id, notify_install).await },
    );
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(Some(folder)) => open_folder(folder, window, cx),
                Ok(None) => window.push_notification(
                    Notification::warning(t_args(
                        "ui.backups.save_folder_not_found",
                        &[("title", &game)],
                    )),
                    cx,
                ),
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}")).title(t("ui.backups.open_failed")),
                    cx,
                ),
            });
        })
        .detach();
}

/// Sparse JSON override value to store for `iroriLudusaviAutoBackup`: clears
/// the per-game override (`None`) whenever `next` matches `global_default`.
pub(crate) fn auto_backup_override_value(global_default: bool, next: bool) -> Option<Value> {
    (next != global_default).then_some(Value::Bool(next))
}

/// Contextual caption shown below "Automatic backup" inside the `Saves >`
/// submenu.
pub(crate) fn auto_backup_subtitle(global_default: bool, effective_on: bool) -> SharedString {
    match (global_default, effective_on) {
        (false, false) => t("ui.backups.menu.auto_off_default"),
        (false, true) => t("ui.backups.menu.auto_on_game"),
        (true, true) => t("ui.backups.menu.auto_on_default"),
        (true, false) => t("ui.backups.menu.auto_off_game"),
    }
}

/// Toggle per-game automatic save backup (`iroriLudusaviAutoBackup`). When
/// turning ON while Ludusavi isn't installed yet, automatically installs
/// Ludusavi in the background so post-session backups work immediately.
pub fn toggle_auto_backup(id: &GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let game = b
        .game(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let global_default = b.settings.app().game.ludusavi_auto_backup;
    let current = b.settings.game(id).ludusavi_auto_backup;
    let next = !current;
    b.settings.set_game_value(
        id,
        "iroriLudusaviAutoBackup",
        auto_backup_override_value(global_default, next),
    );
    let toast_key = if next {
        "ui.backups.menu.auto_enabled_toast"
    } else {
        "ui.backups.menu.auto_disabled_toast"
    };
    window.push_notification(
        Notification::info(t_args(toast_key, &[("title", &game)])),
        cx,
    );
    if !next || !can_install() {
        return;
    }
    let notify_install = spawn_install_notice(window, cx);
    let task = run(cx, async move {
        let (_, installed_now) = b
            .ensure_ludusavi(CancellationToken::new(), notify_install)
            .await?;
        if installed_now {
            Ok(b.ludusavi_info().await)
        } else {
            Ok(None)
        }
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(Some(info)) => report_install(&Ok(info), window, cx),
                Ok(None) => {}
                Err(e) => report_install(&Err(e), window, cx),
            });
        })
        .detach();
}

/// Populate a `Saves >` submenu in the Heronite-inspired layout:
/// `Backup save`, `Go to save folder`, optional store cloud sync, optional
/// `Save backups…` sheet entry, and the inline `Automatic backup` switch card.
pub fn populate_saves_submenu(
    mut sub: PopupMenu,
    id: &GameId,
    game: &Arc<GameInfo>,
    include_sheet: bool,
    sync_action: Option<SyncSavesCallback>,
    cx: &App,
) -> PopupMenu {
    let supports_backups = offers_backups(game);
    if supports_backups {
        let i = id.clone();
        sub = sub.item(
            PopupMenuItem::new(t("ui.backups.menu.backup_save"))
                .icon(IconName::DatabaseBackup)
                .on_click(move |_, window, cx| back_up_now(&i, window, cx)),
        );
        if include_sheet {
            let i = id.clone();
            sub = sub.item(
                PopupMenuItem::new(t("ui.backups.menu.restore_manage"))
                    .icon(IconName::ArchiveRestore)
                    .on_click(move |_, window, cx| open_save_backups_sheet(i.clone(), window, cx)),
            );
        }
        let i = id.clone();
        sub = sub.item(
            PopupMenuItem::new(t("ui.backups.menu.open_save_folder"))
                .icon(IconName::FolderOpen)
                .on_click(move |_, window, cx| open_save_folder(&i, window, cx)),
        );
    }
    if let Some(sync_cb) = sync_action {
        sub = sub.item(
            PopupMenuItem::new(t("game.menu.sync_saves"))
                .icon(IconName::RefreshCw)
                .on_click(move |_, window, cx| sync_cb(window, cx)),
        );
    }
    if supports_backups {
        let b = backend(cx);
        let global_default = b.settings.app().game.ludusavi_auto_backup;
        let effective_on = b.settings.game(id).ludusavi_auto_backup;
        let subtitle = auto_backup_subtitle(global_default, effective_on);
        let icon_color = if effective_on {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        };
        let i = id.clone();
        sub = sub.separator().item(
            PopupMenuItem::element(move |_, cx| {
                let theme = cx.theme();
                let is_dark = theme.background.l < 0.5;
                let track_bg = if effective_on {
                    theme.primary
                } else {
                    theme.foreground.opacity(if is_dark { 0.22 } else { 0.26 })
                };
                let thumb = div()
                    .size(rems(0.82))
                    .rounded_full()
                    .bg(gpui_kit::white())
                    .shadow_xs();
                let track = h_flex()
                    .w(rems(1.92))
                    .h(rems(1.06))
                    .px(px(2.))
                    .flex_shrink_0()
                    .items_center()
                    .rounded_full()
                    .bg(track_bg)
                    .child(if effective_on {
                        h_flex().w_full().justify_end().child(thumb)
                    } else {
                        h_flex().w_full().justify_start().child(thumb)
                    });

                h_flex()
                    .w_full()
                    .min_w(rems(15.5))
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .py_1()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(theme.foreground)
                                    .child(t("ui.backups.menu.auto_backup")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(subtitle.clone()),
                            ),
                    )
                    .child(track)
            })
            .icon(Icon::new(IconName::Clock).text_color(icon_color))
            .on_click(move |_, window, cx| toggle_auto_backup(&i, window, cx)),
        );
    }
    sub
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_override_clears_when_matching_global_default() {
        assert_eq!(auto_backup_override_value(false, false), None);
        assert_eq!(
            auto_backup_override_value(false, true),
            Some(Value::Bool(true))
        );
        assert_eq!(auto_backup_override_value(true, true), None);
        assert_eq!(
            auto_backup_override_value(true, false),
            Some(Value::Bool(false))
        );
    }

    #[test]
    fn subtitle_reflects_global_and_per_game_states() {
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        assert_eq!(
            auto_backup_subtitle(false, false),
            t("ui.backups.menu.auto_off_default")
        );
        assert_eq!(
            auto_backup_subtitle(false, true),
            t("ui.backups.menu.auto_on_game")
        );
        assert_eq!(
            auto_backup_subtitle(true, true),
            t("ui.backups.menu.auto_on_default")
        );
        assert_eq!(
            auto_backup_subtitle(true, false),
            t("ui.backups.menu.auto_off_game")
        );
    }
}

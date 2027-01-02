//! General settings widgets: re-exports the shared achievement HUD panel
//! from `irori-ui-dialogs` and provides destructive-confirmation helpers.

use gpui_kit::assets::IconName;
use gpui_kit::{SharedString, Window};
use irori_ui::i18n::t;

pub(crate) use irori_ui_dialogs::achievement_toast_settings::AchievementDetailsPanel;

/// The confirmation names the service before removing locally saved access.
pub(crate) fn confirm_forget(
    id: &'static str,
    service: &'static str,
    action: SharedString,
    on_confirm: impl Fn(&mut Window, &mut gpui_kit::App) + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    crate::widgets::open_confirm_dialog(
        crate::widgets::ConfirmDialogSpec {
            id_prefix: id,
            icon: IconName::KeyRound,
            title: format!("{service} · {action}").into(),
            description: t("settings.pref.forget_access"),
            confirm_label: action,
            danger: true,
        },
        on_confirm,
        window,
        cx,
    );
}

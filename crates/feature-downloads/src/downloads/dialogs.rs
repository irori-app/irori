use gpui_kit::assets::IconName;
use gpui_kit::{App, Window};
use irori_ui::i18n::t;

pub(super) fn confirm_file_removal(
    key: &'static str,
    description: String,
    action: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    use irori_ui::settings_widgets::{ConfirmDialogSpec, open_confirm_dialog};
    open_confirm_dialog(
        ConfirmDialogSpec {
            id_prefix: "download-files",
            icon: IconName::Trash,
            title: if key == "manage.downloads.web.cancel_delete" {
                t("manage.downloads.removal.title")
            } else {
                t(key)
            },
            description: description.into(),
            confirm_label: if key == "manage.downloads.web.cancel_delete" {
                t("manage.downloads.removal.delete")
            } else {
                t(key)
            },
            danger: true,
        },
        action,
        window,
        cx,
    );
}

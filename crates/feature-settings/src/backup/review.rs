//! Confirm the selected portions of one specific backup before applying them.

use super::{BackupPanel, file_name};
use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};
use gpui_kit::{Context, Window, assets::IconName};
use irori_ui::i18n::t;

impl BackupPanel {
    pub(super) fn request_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, backup)) = &self.chosen else {
            return;
        };
        let parts = self.restore_parts;
        let art = self.restore_art && self.has_art;
        let prefixes = !cfg!(windows) && self.restore_wine_prefixes && backup.has_wine_prefixes();
        if self.restoring || self.paths.checks.is_none() || !(parts.any() || art || prefixes) {
            return;
        }
        let settings = parts.settings || parts.game_settings;
        let (title, note) = match (settings, prefixes) {
            (true, true) => (
                t("settings.backup.restore_confirm_all_title"),
                t("settings.backup.restore_confirm_all_description"),
            ),
            (false, true) => (
                t("settings.backup.restore_confirm_prefixes_title"),
                t("settings.backup.restore_confirm_prefixes_description"),
            ),
            (true, false) => (
                t("settings.backup.restore_confirm_title"),
                t("settings.backup.restore_confirm_description"),
            ),
            (false, false) => (
                t("settings.backup.restore_title"),
                t("settings.backup.restore_note"),
            ),
        };
        let labels = super::library_tab::included_summary(parts, art, prefixes);
        let description = format!("{}\n{labels}\n\n{note}", file_name(path)).into();
        let file = path.clone();
        let panel = cx.weak_entity();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "backup-restore-overwrite",
                icon: IconName::TriangleAlert,
                title,
                description,
                confirm_label: if settings || prefixes {
                    t("settings.backup.restore_confirm_action")
                } else {
                    t("settings.backup.restore")
                },
                danger: settings || prefixes,
            },
            move |window, cx| {
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |this, cx| {
                        if this.restore_dialog_open
                            && this.chosen.as_ref().is_some_and(|(path, _)| path == &file)
                            && this.paths.checks.is_some()
                            && this.restore_parts == parts
                            && this.restore_art == art
                            && this.restore_wine_prefixes == prefixes
                        {
                            this.restore(window, cx);
                        }
                    })
                }
            },
            window,
            cx,
        );
    }
}

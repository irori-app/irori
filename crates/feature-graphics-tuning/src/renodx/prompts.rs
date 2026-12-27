//! Explicit installation, file selection and removal prompts.
use super::RenodxPanel;
use crate::graphics_mods::{confirm_panel_action, confirm_spec, pick_single_file};
use gpui_kit::{Context, Window, assets::IconName};
use irori_services_media_tuning::RenodxChoice;
use irori_ui::i18n::{t, t_args};

impl RenodxPanel {
    pub(super) fn ask_install(
        &mut self,
        choice: RenodxChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let anticheat = self
            .state
            .status()
            .map(|s| s.anticheat.join(", "))
            .unwrap_or_default();
        let title = self.title(cx);
        let spec = if anticheat.is_empty() || self.is_installed() {
            let name = match &choice {
                RenodxChoice::File(path) => path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                RenodxChoice::Mod(id) => self
                    .state
                    .status()
                    .and_then(|s| s.catalog.as_ref())
                    .and_then(|catalog| catalog.get(id))
                    .map(|m| m.label())
                    .unwrap_or_else(|| id.clone()),
            };
            confirm_spec(
                "renodx-confirm-install",
                IconName::Download,
                t_args("settings.renodx.anticheat.title", &[("title", &title)]),
                t_args("settings.renodx.install_note", &[("name", &name)]),
                t("settings.renodx.install_hdr"),
                false,
            )
        } else {
            confirm_spec(
                "renodx-anticheat",
                IconName::TriangleAlert,
                t_args("settings.renodx.anticheat.title", &[("title", &title)]),
                t_args(
                    "settings.renodx.anticheat.description",
                    &[("title", &title), ("anticheat", &anticheat)],
                ),
                t("settings.renodx.anticheat.confirm"),
                true,
            )
        };
        confirm_panel_action(spec, window, cx, move |this, w, cx| {
            this.install(choice.clone(), w, cx)
        });
    }

    pub(super) fn install_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.picked.clone() {
            self.ask_install(RenodxChoice::Mod(id), window, cx);
        }
    }

    pub(super) fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_single_file(
            t("settings.renodx.choose_prompt"),
            window,
            cx,
            |this, file, w, cx| {
                this.ask_install(RenodxChoice::File(file), w, cx);
            },
        );
    }

    pub(super) fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let spec = confirm_spec(
            "renodx-remove",
            IconName::Trash,
            t_args("settings.renodx.remove.title", &[("title", &title)]),
            t("settings.renodx.remove.description"),
            t("settings.renodx.remove.confirm"),
            true,
        );
        confirm_panel_action(spec, window, cx, Self::remove);
    }
}

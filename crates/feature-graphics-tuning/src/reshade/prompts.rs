//! Explicit installation, file selection and removal prompts.
use super::ReshadePanel;
use crate::graphics_mods::{confirm_panel_action, confirm_spec, pick_single_file};
use gpui_kit::{Context, Window, assets::IconName};
use irori_ui::i18n::{t, t_args};
use std::path::PathBuf;

impl ReshadePanel {
    pub(super) fn ask_install(
        &mut self,
        chosen: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let anticheat = self
            .status()
            .map(|s| s.anticheat.join(", "))
            .unwrap_or_default();
        let title = self.title(cx);
        let spec = if anticheat.is_empty() || self.is_installed() {
            let exe = chosen
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .or_else(|| self.status().and_then(|s| s.target_exe.clone()))
                .unwrap_or_else(|| t("settings.reshade.target_auto").to_string());
            confirm_spec(
                "reshade-confirm-install",
                IconName::Download,
                t_args("settings.reshade.anticheat.title", &[("title", &title)]),
                t_args("settings.reshade.install_note", &[("exe", &exe)]),
                t("settings.reshade.install_button"),
                false,
            )
        } else {
            confirm_spec(
                "reshade-anticheat",
                IconName::TriangleAlert,
                t_args("settings.reshade.anticheat.title", &[("title", &title)]),
                t_args(
                    "settings.reshade.anticheat.description",
                    &[("title", &title), ("anticheat", &anticheat)],
                ),
                t("settings.reshade.anticheat.confirm"),
                true,
            )
        };
        confirm_panel_action(spec, window, cx, move |this, w, cx| {
            this.install(chosen.clone(), false, w, cx)
        });
    }

    pub(super) fn ask_adopt(
        &mut self,
        chosen: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.title(cx);
        let spec = confirm_spec(
            "reshade-adopt",
            IconName::Sparkles,
            t_args("settings.reshade.adopt.title", &[("title", &title)]),
            t("settings.reshade.adopt.description"),
            t("settings.reshade.adopt.confirm"),
            false,
        );
        confirm_panel_action(spec, window, cx, move |this, w, cx| {
            this.install(chosen.clone(), true, w, cx)
        });
    }

    pub(super) fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_single_file(
            t("settings.reshade.choose_prompt"),
            window,
            cx,
            |this, exe, w, cx| {
                this.ask_install(Some(exe), w, cx);
            },
        );
    }

    pub(super) fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let desc = if self.status().is_some_and(|s| s.renodx.is_some()) {
            t("settings.reshade.remove.description_renodx")
        } else {
            t("settings.reshade.remove.description")
        };
        let spec = confirm_spec(
            "reshade-remove",
            IconName::Trash,
            t_args("settings.reshade.remove.title", &[("title", &title)]),
            desc,
            t("settings.reshade.remove.confirm"),
            true,
        );
        confirm_panel_action(spec, window, cx, Self::remove);
    }
}

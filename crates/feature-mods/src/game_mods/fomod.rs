//! A FOMOD installer's steps as a dialog: each step's groups of options as
//! radio buttons or check boxes, with the focused option's picture and
//! description beside them, and Back, Next and Install.

use std::rc::Rc;

use gpui_kit::{App, Window};
use irori_services_mods::FomodPrompt;
use irori_ui::components::fomod::{FomodCallbacks, FomodLabels, open_fomod_dialog_any};
use irori_ui::i18n::{t, t_args};

use super::helpers::{notify_error, notify_success};

/// Ask the installer's questions, then install.
pub(crate) fn open_fomod_dialog(prompt: FomodPrompt, window: &mut Window, cx: &mut App) {
    open_fomod_dialog_any(
        "fomod",
        Box::new(prompt),
        FomodLabels {
            back: t("game.mods.fomod_back"),
            next: t("game.mods.fomod_next"),
            install: t("game.mods.install"),
            no_description: t("game.mods.fomod_no_description"),
            pick_one: t("game.mods.fomod_pick_one"),
            pick_one_or_none: t("game.mods.fomod_pick_one_or_none"),
            pick_some: t("game.mods.fomod_pick_some"),
            all: t("game.mods.fomod_all"),
            pick_any: t("game.mods.fomod_pick_any"),
            recommended: t("game.mods.fomod_recommended"),
            required: t("game.mods.fomod_required"),
            not_usable: t("game.mods.fomod_not_usable"),
            step_badge: Rc::new(|s, n| {
                t_args(
                    "game.mods.fomod_step",
                    &[("step", &s.to_string()), ("total", &n.to_string())],
                )
            }),
        },
        FomodCallbacks {
            on_installed: Rc::new(|n, w, cx| {
                notify_success(t_args("game.mods.installed", &[("name", &n)]), w, cx)
            }),
            on_error: Rc::new(|e, w, cx| notify_error(t("game.mods.install_failed"), &e, w, cx)),
        },
        window,
        cx,
    );
}

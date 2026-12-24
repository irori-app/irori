//! A FOMOD installer's steps as a dialog: each step's groups of options as
//! radio buttons or check boxes, with the focused option's picture and
//! description beside them, and Back, Next and Install.

use std::rc::Rc;

use gpui_kit::{App, Window};
use irori_services_mods::FomodPrompt;
use irori_ui::hooks::{FomodCallbacks, FomodClosedFn, FomodDoneFn, FomodLabels};

use crate::fomod_dialog::open_fomod_dialog as open_shared;
use irori_ui::i18n::{t, t_args};

use super::helpers::{notify_error, notify_success};

/// Ask the installer's questions, then install.
pub(crate) fn open_fomod_dialog(prompt: FomodPrompt, window: &mut Window, cx: &mut App) {
    open_fomod_dialog_with_hooks(prompt, None, None, window, cx);
}

/// Ask the installer's questions, invoking optional batch callbacks on install
/// and once the wizard closes.
pub(crate) fn open_fomod_dialog_with_hooks(
    prompt: FomodPrompt,
    after_installed: Option<FomodDoneFn>,
    on_closed: Option<FomodClosedFn>,
    window: &mut Window,
    cx: &mut App,
) {
    let labels = FomodLabels {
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
        step_badge: Rc::new(|step, total| {
            t_args(
                "game.mods.fomod_step",
                &[("step", &step.to_string()), ("total", &total.to_string())],
            )
        }),
    };
    let callbacks = FomodCallbacks {
        on_installed: Rc::new(move |name, window, cx| {
            if let Some(hook) = &after_installed {
                hook(name, window, cx);
            } else {
                notify_success(
                    t_args("game.mods.installed", &[("name", &name)]),
                    window,
                    cx,
                );
            }
        }),
        on_error: Rc::new(|err, window, cx| {
            notify_error(t("game.mods.install_failed"), &err, window, cx);
        }),
        on_closed,
    };
    open_shared("fomod", prompt, labels, callbacks, window, cx);
}

//! Interactive FOMOD installer dialog launched when a local archive installed
//! from `Game Settings > Mods` contains a FOMOD wizard.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Window};
use irori_services_mods::FomodPrompt;
use irori_ui::components::fomod::{FomodCallbacks, FomodLabels, open_fomod_dialog_any};
use irori_ui::i18n::{t, t_args};

/// Open the multi-step FOMOD installer wizard in a centered dialog.
pub(super) fn open_fomod_dialog(prompt: FomodPrompt, window: &mut Window, cx: &mut App) {
    let labels = FomodLabels {
        back: t("settings.mods_quick.fomod_back"),
        next: t("settings.mods_quick.fomod_next"),
        install: t("settings.mods_quick.fomod_install"),
        no_description: t("settings.mods_quick.fomod_no_description"),
        pick_one: t("settings.mods_quick.fomod_pick_one"),
        pick_one_or_none: t("settings.mods_quick.fomod_pick_one_or_none"),
        pick_some: t("settings.mods_quick.fomod_pick_some"),
        all: t("settings.mods_quick.fomod_all"),
        pick_any: t("settings.mods_quick.fomod_pick_any"),
        recommended: t("settings.mods_quick.fomod_recommended"),
        required: t("settings.mods_quick.fomod_required"),
        not_usable: t("settings.mods_quick.fomod_not_usable"),
        step_badge: Rc::new(|step, total| {
            t_args(
                "settings.mods_quick.fomod_step",
                &[("step", &step.to_string()), ("total", &total.to_string())],
            )
        }),
    };
    let callbacks = FomodCallbacks {
        on_installed: Rc::new(|name, window, cx| {
            window.push_notification(
                Notification::success(t_args(
                    "settings.mods_quick.installed",
                    &[("name", name.as_str())],
                )),
                cx,
            );
        }),
        on_error: Rc::new(|err, window, cx| {
            window.push_notification(Notification::error(format!("{err:#}")), cx);
        }),
    };
    open_fomod_dialog_any("mq-fomod", Box::new(prompt), labels, callbacks, window, cx);
}

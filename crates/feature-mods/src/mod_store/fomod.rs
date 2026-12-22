//! Interactive FOMOD installer dialog inside `Stores > Mods`, allowing mods
//! with FOMOD configuration wizards (from Nexus downloads or local archives)
//! to complete installation without leaving the Mod Store.

use std::rc::Rc;

use gpui_kit::{App, WeakEntity, Window};
use irori_services::FomodPrompt;
use irori_ui::components::fomod::{FomodCallbacks, FomodLabels, open_fomod_dialog as open_shared};
use irori_ui::i18n::{t, t_args};

use crate::common::notify_success;

use super::{ModStoreSection, ui};

/// Open the multi-step FOMOD installer wizard in a centered dialog.
pub(super) fn open_fomod_dialog(
    prompt: FomodPrompt,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) {
    let labels = FomodLabels {
        back: t("manage.mod_store.fomod.back"),
        next: t("manage.mod_store.fomod.next"),
        install: t("manage.mod_store.fomod.install"),
        no_description: t("manage.mod_store.fomod.no_description"),
        pick_one: t("manage.mod_store.fomod.pick_one"),
        pick_one_or_none: t("manage.mod_store.fomod.pick_one_or_none"),
        pick_some: t("manage.mod_store.fomod.pick_some"),
        all: t("manage.mod_store.fomod.all"),
        pick_any: t("manage.mod_store.fomod.pick_any"),
        recommended: t("manage.mod_store.fomod.recommended"),
        required: t("manage.mod_store.fomod.required"),
        not_usable: t("manage.mod_store.fomod.not_usable"),
        step_badge: Rc::new(|step, total| {
            t_args(
                "manage.mod_store.fomod.step",
                &[("step", &step.to_string()), ("total", &total.to_string())],
            )
        }),
    };
    let callbacks = FomodCallbacks {
        on_installed: Rc::new(move |name, window, cx| {
            notify_success(
                t_args("manage.mod_store.installed_one", &[("name", name.as_str())]),
                window,
                cx,
            );
            let _ = section.update(cx, |s, cx| {
                s.waiting_nxm = None;
                s.load_installed(window, cx);
                s.load_configs(window, cx);
                cx.notify();
            });
        }),
        on_error: Rc::new(|err, window, cx| ui::push_error_toast(&err, window, cx)),
    };
    open_shared("ms-fomod", prompt, labels, callbacks, window, cx);
}

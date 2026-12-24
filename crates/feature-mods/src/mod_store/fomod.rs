//! Interactive FOMOD installer dialog inside `Stores > Mods`, allowing mods
//! with FOMOD configuration wizards (from Nexus downloads or local archives)
//! to complete installation without leaving the Mod Store.

use std::rc::Rc;

use gpui_kit::{App, WeakEntity, Window};
use irori_services_mods::FomodPrompt;
use irori_ui::hooks::{FomodCallbacks, FomodLabels};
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
    let section_closed = section.clone();
    let callbacks = FomodCallbacks {
        on_installed: Rc::new(move |name, window, cx| {
            let mut in_bulk = false;
            if let Err(e) = section.update(cx, |s, cx| {
                s.waiting_nxm = None;
                if s.bulk.is_some() {
                    in_bulk = true;
                    s.bulk_fomod_installed();
                } else {
                    s.load_installed(window, cx);
                    s.load_configs(window, cx);
                }
                cx.notify();
            }) {
                tracing::debug!("mod store closed before FOMOD install callback: {e:#}");
            }
            if !in_bulk {
                notify_success(
                    t_args("manage.mod_store.installed_one", &[("name", name.as_str())]),
                    window,
                    cx,
                );
            }
        }),
        on_error: Rc::new(|err, window, cx| ui::push_error_toast(&err, window, cx)),
        on_closed: Some(Rc::new(move |window, cx| {
            if let Err(e) = section_closed.update(cx, |s, cx| {
                s.bulk_fomod_closed(window, cx);
            }) {
                tracing::debug!("mod store closed before FOMOD close callback: {e:#}");
            }
        })),
    };
    crate::fomod_dialog::open_fomod_dialog("ms-fomod", prompt, labels, callbacks, window, cx);
}

//! Type-erased FOMOD dialog hook decoupling `irori-ui` from `irori-feature-mods`.

use std::{any::Any, rc::Rc, sync::Arc};

use gpui_kit::{App, SharedString, Window};

use super::Hooks;

pub type FomodStepLabelFn = Rc<dyn Fn(usize, usize) -> SharedString>;
pub type FomodDoneFn = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type FomodErrFn = Rc<dyn Fn(anyhow::Error, &mut Window, &mut App)>;
pub type FomodClosedFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct FomodLabels {
    pub back: SharedString,
    pub next: SharedString,
    pub install: SharedString,
    pub no_description: SharedString,
    pub pick_one: SharedString,
    pub pick_one_or_none: SharedString,
    pub pick_some: SharedString,
    pub all: SharedString,
    pub pick_any: SharedString,
    pub recommended: SharedString,
    pub required: SharedString,
    pub not_usable: SharedString,
    pub step_badge: FomodStepLabelFn,
}

pub struct FomodCallbacks {
    pub on_installed: FomodDoneFn,
    pub on_error: FomodErrFn,
    pub on_closed: Option<FomodClosedFn>,
}

pub(crate) type OpenFomodDialogFn = Arc<
    dyn Fn(&'static str, Box<dyn Any + Send>, FomodLabels, FomodCallbacks, &mut Window, &mut App)
        + Send
        + Sync,
>;

pub fn open_fomod_dialog_any(
    id_prefix: &'static str,
    prompt: Box<dyn Any + Send>,
    labels: FomodLabels,
    callbacks: FomodCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_fomod_dialog.clone())
    else {
        tracing::warn!("FOMOD dialog hook is not installed");
        return;
    };
    f(id_prefix, prompt, labels, callbacks, window, cx);
}

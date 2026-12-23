//! Type-erased FOMOD installer dialog hook decoupling `irori-ui` from
//! `irori-services-mods` and `irori-feature-mods`.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, SharedString, Window};

use super::Hooks;

/// Formatter returning the localized step badge (e.g. `"Step 1 of 3"`).
pub type FomodStepLabelFn = Rc<dyn Fn(usize, usize) -> SharedString>;
/// Callback invoked after FOMOD installation finishes and the dialog closes.
pub type FomodDoneFn = Rc<dyn Fn(String, &mut Window, &mut App)>;
/// Callback invoked when FOMOD installation fails.
pub type FomodErrFn = Rc<dyn Fn(anyhow::Error, &mut Window, &mut App)>;

/// Caller-supplied localized labels for the FOMOD wizard so each feature crate
/// retains its own translation catalog without cross-crate key churn.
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

/// Completion callbacks for the FOMOD wizard.
pub struct FomodCallbacks {
    pub on_installed: FomodDoneFn,
    pub on_error: FomodErrFn,
}

/// Shell-installed opener accepting a boxed `irori_services_mods::FomodPrompt`.
pub type OpenFomodDialogFn = Arc<
    dyn Fn(&'static str, Box<dyn Any + Send>, FomodLabels, FomodCallbacks, &mut Window, &mut App)
        + Send
        + Sync,
>;

/// Open the multi-step FOMOD installer wizard via the shell-installed hook.
pub fn open_fomod_dialog_any(
    id_prefix: &'static str,
    prompt: Box<dyn Any + Send>,
    labels: FomodLabels,
    callbacks: FomodCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_fomod_dialog.clone())
    {
        f(id_prefix, prompt, labels, callbacks, window, cx);
    } else {
        tracing::warn!("FOMOD dialog hook is not installed");
    }
}

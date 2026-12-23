//! Re-exports for FOMOD installer dialog types and hook entrypoint backed by
//! `irori-feature-mods` via [`crate::hooks::fomod`].

pub use crate::hooks::fomod::{
    FomodCallbacks, FomodDoneFn, FomodErrFn, FomodLabels, FomodStepLabelFn, open_fomod_dialog_any,
};

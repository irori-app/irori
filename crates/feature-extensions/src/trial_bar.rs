//! Persistent `TrialBar` surface for Quick Peek and `TrialSession` pack trials.

use gpui_kit::{AnyView, App, Window};
use irori_ui::hooks::PackApplyCallbacks;

/// Build the persistent `TrialBar` view when a pack trial session is active.
pub fn trial_bar_view(
    _pack_apply: PackApplyCallbacks,
    _window: &mut Window,
    _cx: &mut App,
) -> Option<AnyView> {
    None
}

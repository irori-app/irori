//! Windows on-screen touch keyboard integration (`InputPane` + `ITipInvocation`).
//!
//! Opens the Windows touch keyboard strictly when a touch tap lands on an
//! editable text input (never for physical mouse clicks or physical keyboard
//! focus changes), and dismisses it when text-input focus is lost if it was
//! opened by touch.

use std::cell::{Cell, RefCell};

use gpui::TextInputStateChange;
use windows::{
    UI::ViewManagement::InputPane,
    Win32::{
        Foundation::HWND,
        System::{
            Com::{CLSCTX_INPROC_HANDLER, CLSCTX_LOCAL_SERVER, CoCreateInstance},
            WinRT::IInputPaneInterop,
        },
        UI::WindowsAndMessaging::GetDesktopWindow,
    },
    core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl},
};

/// `CLSID_UIHostNoLaunch` (`{4CE576FA-83DC-4F88-951C-9D0782B4E376}`): COM class
/// implemented by TabTip (`TextInputHost`) to toggle the Windows touch keyboard
/// on desktop mode when `InputPane::TryShow` returns `false`.
const CLSID_UI_HOST_NO_LAUNCH: GUID = GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);

/// Undocumented-but-standard Windows shell COM interface `ITipInvocation`
/// (`{37C994E7-432B-4834-A2F7-DCE1F13B834B}`) used as a desktop fallback when
/// `InputPane::TryShow` declines to show the touch keyboard.
#[windows_core::interface("37c994e7-432b-4834-a2f7-dce1f13b834b")]
unsafe trait ITipInvocation: IUnknown {
    fn toggle(&self, hwnd: HWND) -> HRESULT;
}

/// Action to take after attempting `InputPane::TryShow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShowAction {
    /// `InputPane::TryShow` succeeded, the pane is already visible, or fallback
    /// toggle would risk inverting an already-opened keyboard whose visibility
    /// cannot be queried.
    AlreadyHandled,
    /// Invoke `ITipInvocation::Toggle` to show the touch keyboard.
    FallbackToggle,
}

/// Action to take after attempting `InputPane::TryHide`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HideAction {
    /// Do not call `ITipInvocation::Toggle` (keyboard is already hidden or its
    /// visibility is unknown, so toggling could accidentally open it).
    Noop,
    /// `InputPane::TryHide` succeeded.
    AlreadyHandled,
    /// `InputPane` reports the keyboard is still visible; invoke
    /// `ITipInvocation::Toggle` to hide it.
    FallbackToggle,
}

/// Decides whether `show_soft_keyboard` needs the `ITipInvocation::Toggle`
/// desktop fallback based on `InputPane::TryShow` and observed visibility.
pub(crate) fn decide_show_action(
    try_show: Option<bool>,
    visible: Option<bool>,
    opened_by_us: bool,
) -> ShowAction {
    if try_show == Some(true) || visible == Some(true) {
        return ShowAction::AlreadyHandled;
    }
    match visible {
        Some(false) => ShowAction::FallbackToggle,
        None if !opened_by_us => ShowAction::FallbackToggle,
        None => ShowAction::AlreadyHandled,
        Some(true) => ShowAction::AlreadyHandled,
    }
}

/// Decides whether `hide_soft_keyboard` may safely invoke
/// `ITipInvocation::Toggle` without risking opening a closed keyboard.
pub(crate) fn decide_hide_action(try_hide: Option<bool>, visible: Option<bool>) -> HideAction {
    if try_hide == Some(true) {
        return HideAction::AlreadyHandled;
    }
    if visible == Some(true) {
        return HideAction::FallbackToggle;
    }
    HideAction::Noop
}

/// Platform-independent gating state for touch-triggered soft keyboard
/// visibility.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TouchKeyboardPolicy {
    opened_by_touch: bool,
}

impl TouchKeyboardPolicy {
    /// Returns `true` only when a touch tap (not a pan/cancel/multi-touch)
    /// finished while an editable text input is active.
    #[inline]
    pub(crate) fn should_show_on_touch_tap(&self, is_tap: bool, accepts_text_input: bool) -> bool {
        is_tap && accepts_text_input
    }

    /// Records that the soft keyboard was requested for this window.
    #[inline]
    pub(crate) fn record_shown(&mut self, shown: bool) {
        if shown {
            self.opened_by_touch = true;
        }
    }

    /// Records that the soft keyboard was hidden for this window.
    #[inline]
    pub(crate) fn record_hidden(&mut self) {
        self.opened_by_touch = false;
    }

    /// Returns `true` if a `TextInputStateChange` should dismiss the soft
    /// keyboard.
    ///
    /// `FocusGained`, `SelectionChanged`, and `ContentChanged` never open or
    /// close the keyboard (so physical mouse clicks and keyboard focus changes
    /// never summon the OSK). `FocusLost` dismisses it only when it was opened
    /// by touch / an explicit soft-keyboard request.
    pub(crate) fn on_text_input_state_changed(&mut self, change: TextInputStateChange) -> bool {
        match change {
            TextInputStateChange::FocusLost if self.opened_by_touch => {
                self.opened_by_touch = false;
                true
            }
            TextInputStateChange::FocusGained
            | TextInputStateChange::FocusLost
            | TextInputStateChange::SelectionChanged
            | TextInputStateChange::ContentChanged => false,
        }
    }

    #[inline]
    pub(crate) fn is_opened_by_touch(&self) -> bool {
        self.opened_by_touch
    }
}

/// Per-window controller for the Windows on-screen touch keyboard.
#[derive(Default)]
pub(crate) struct TouchKeyboard {
    policy: Cell<TouchKeyboardPolicy>,
    cached_pane: RefCell<Option<InputPane>>,
}

impl TouchKeyboard {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Drops any cached `InputPane` COM object (called on `WM_DESTROY`).
    pub(crate) fn clear_cache(&self) {
        self.cached_pane.borrow_mut().take();
    }

    /// Shows the touch keyboard when a touch tap lands on an editable input.
    pub(crate) fn show_for_touch_tap(&self, hwnd: HWND, is_tap: bool, accepts_text_input: bool) {
        if !self
            .policy
            .get()
            .should_show_on_touch_tap(is_tap, accepts_text_input)
        {
            return;
        }
        self.show(hwnd);
    }

    /// Requests that Windows show the touch keyboard for `hwnd`.
    pub(crate) fn show(&self, hwnd: HWND) -> bool {
        let mut policy = self.policy.get();
        let (try_show, visible) = self.try_show_input_pane(hwnd);
        let shown = match decide_show_action(try_show, visible, policy.is_opened_by_touch()) {
            ShowAction::AlreadyHandled => try_show == Some(true) || visible == Some(true),
            ShowAction::FallbackToggle => toggle_tip_invocation(hwnd),
        };
        policy.record_shown(shown);
        self.policy.set(policy);
        shown
    }

    /// Requests that Windows hide the touch keyboard for `hwnd`.
    pub(crate) fn hide(&self, hwnd: HWND) {
        let (try_hide, visible) = self.try_hide_input_pane(hwnd);
        if decide_hide_action(try_hide, visible) == HideAction::FallbackToggle {
            let _ = toggle_tip_invocation(hwnd);
        }
        let mut policy = self.policy.get();
        policy.record_hidden();
        self.policy.set(policy);
    }

    /// Responds to GPUI text-input focus transitions.
    pub(crate) fn on_text_input_state_changed(&self, hwnd: HWND, change: TextInputStateChange) {
        let mut policy = self.policy.get();
        let should_hide = policy.on_text_input_state_changed(change);
        self.policy.set(policy);
        if should_hide {
            self.hide(hwnd);
        }
    }

    fn input_pane(&self, hwnd: HWND) -> Option<InputPane> {
        if let Some(pane) = self.cached_pane.borrow().as_ref() {
            return Some(pane.clone());
        }
        let interop: IInputPaneInterop =
            windows_core::factory::<InputPane, IInputPaneInterop>().ok()?;
        let pane: InputPane = unsafe { interop.GetForWindow(hwnd).ok()? };
        *self.cached_pane.borrow_mut() = Some(pane.clone());
        Some(pane)
    }

    fn try_show_input_pane(&self, hwnd: HWND) -> (Option<bool>, Option<bool>) {
        let Some(pane) = self.input_pane(hwnd) else {
            return (None, None);
        };
        match pane.TryShow() {
            Ok(true) => (Some(true), Some(true)),
            Ok(false) => (Some(false), query_input_pane_visibility(&pane)),
            Err(err) => {
                log::debug!("InputPane::TryShow failed, invalidating cache: {err}");
                let visible = query_input_pane_visibility(&pane);
                self.clear_cache();
                (None, visible)
            }
        }
    }

    fn try_hide_input_pane(&self, hwnd: HWND) -> (Option<bool>, Option<bool>) {
        let Some(pane) = self.input_pane(hwnd) else {
            return (None, None);
        };
        match pane.TryHide() {
            Ok(true) => (Some(true), Some(false)),
            Ok(false) => (Some(false), query_input_pane_visibility(&pane)),
            Err(err) => {
                log::debug!("InputPane::TryHide failed, invalidating cache: {err}");
                let visible = query_input_pane_visibility(&pane);
                self.clear_cache();
                (None, visible)
            }
        }
    }
}

fn query_input_pane_visibility(pane: &InputPane) -> Option<bool> {
    if let Ok(true) = pane.Visible() {
        return Some(true);
    }
    if let Ok(rect) = pane.OccludedRect() {
        if rect.Width > 0.0 && rect.Height > 0.0 {
            return Some(true);
        }
        return Some(false);
    }
    pane.Visible().ok()
}

fn toggle_tip_invocation(fallback_hwnd: HWND) -> bool {
    let tip: windows_core::Result<ITipInvocation> = unsafe {
        CoCreateInstance(
            &CLSID_UI_HOST_NO_LAUNCH,
            None,
            CLSCTX_INPROC_HANDLER | CLSCTX_LOCAL_SERVER,
        )
    };
    let Ok(tip) = tip else {
        return false;
    };
    let desktop = unsafe { GetDesktopWindow() };
    let target = if desktop.is_invalid() {
        fallback_hwnd
    } else {
        desktop
    };
    let hr = unsafe { tip.toggle(target) };
    if hr.is_err() {
        log::debug!("ITipInvocation::Toggle failed: {hr:?}");
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use gpui::TextInputStateChange;

    use super::{
        HideAction, ShowAction, TouchKeyboardPolicy, decide_hide_action, decide_show_action,
    };

    #[test]
    fn show_decision_prefers_input_pane_and_avoids_double_toggling_visible_keyboard() {
        assert_eq!(
            decide_show_action(Some(true), Some(true), false),
            ShowAction::AlreadyHandled
        );
        // Already visible: never call ITipInvocation::Toggle (would hide it).
        assert_eq!(
            decide_show_action(Some(false), Some(true), false),
            ShowAction::AlreadyHandled
        );
        assert_eq!(
            decide_show_action(None, Some(true), true),
            ShowAction::AlreadyHandled
        );
        // Known hidden: safe to invoke ITipInvocation::Toggle, even on re-tap after manual dismiss.
        assert_eq!(
            decide_show_action(Some(false), Some(false), false),
            ShowAction::FallbackToggle
        );
        assert_eq!(
            decide_show_action(Some(false), Some(false), true),
            ShowAction::FallbackToggle
        );
        // Visibility unknown (InputPane unavailable): toggle only if not already opened by us.
        assert_eq!(
            decide_show_action(None, None, false),
            ShowAction::FallbackToggle
        );
        assert_eq!(
            decide_show_action(None, None, true),
            ShowAction::AlreadyHandled
        );
    }

    #[test]
    fn hide_decision_never_toggles_when_visibility_is_false_or_unknown() {
        assert_eq!(
            decide_hide_action(Some(true), Some(false)),
            HideAction::AlreadyHandled
        );
        assert_eq!(
            decide_hide_action(Some(false), Some(true)),
            HideAction::FallbackToggle
        );
        assert_eq!(
            decide_hide_action(None, Some(true)),
            HideAction::FallbackToggle
        );
        // Already closed or unknown: never call Toggle (would pop OSK back open).
        assert_eq!(
            decide_hide_action(Some(false), Some(false)),
            HideAction::Noop
        );
        assert_eq!(decide_hide_action(Some(false), None), HideAction::Noop);
        assert_eq!(decide_hide_action(None, None), HideAction::Noop);
    }

    #[test]
    fn policy_gates_osk_strictly_on_touch_taps_over_editable_inputs() {
        let mut policy = TouchKeyboardPolicy::default();

        // Physical mouse click or keyboard Tab triggers FocusGained without a touch tap:
        // must never mark opened_by_touch or hide anything.
        assert!(!policy.on_text_input_state_changed(TextInputStateChange::FocusGained));
        assert!(!policy.is_opened_by_touch());
        assert!(!policy.on_text_input_state_changed(TextInputStateChange::SelectionChanged));
        assert!(!policy.on_text_input_state_changed(TextInputStateChange::ContentChanged));
        assert!(!policy.on_text_input_state_changed(TextInputStateChange::FocusLost));

        // Touch pan over a focused editable input must not open OSK.
        assert!(!policy.should_show_on_touch_tap(false, true));
        // Touch tap on a non-editable element must not open OSK.
        assert!(!policy.should_show_on_touch_tap(true, false));

        // Touch tap on an editable input opens OSK.
        assert!(policy.should_show_on_touch_tap(true, true));
        policy.record_shown(true);
        assert!(policy.is_opened_by_touch());

        // Caret/content updates while typing do not dismiss OSK.
        assert!(!policy.on_text_input_state_changed(TextInputStateChange::SelectionChanged));
        assert!(!policy.on_text_input_state_changed(TextInputStateChange::ContentChanged));
        assert!(policy.is_opened_by_touch());

        // Losing text input focus dismisses OSK once and clears the flag.
        assert!(policy.on_text_input_state_changed(TextInputStateChange::FocusLost));
        assert!(!policy.is_opened_by_touch());
        assert!(!policy.on_text_input_state_changed(TextInputStateChange::FocusLost));
    }
}

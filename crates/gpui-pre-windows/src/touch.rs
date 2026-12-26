//! Windows touchscreen (`WM_POINTER*` / `PT_TOUCH`) input translation.
//!
//! Translates client-area `PT_TOUCH` messages into GPUI `TouchEvent`s so
//! `gpui-pre`'s portable `TouchGestureRecognizer` drives kinetic/inertial
//! scrolling, tap-to-click synthesis, long press, and `InputModality::Touch`.
//! Non-touch pointers (`PT_MOUSE`, `PT_TOUCHPAD`, `PT_PEN`) are left untouched
//! so physical mice and DirectManipulation precision touchpads keep their
//! existing behavior.

use gpui::{Pixels, Point, TouchEvent, TouchId, TouchPhase, point, px};
use smallvec::SmallVec;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Input::Pointer::{
            GetPointerInfo, GetPointerTouchInfo, GetPointerType, POINTER_FLAG_CANCELED,
            POINTER_FLAG_INCONTACT, POINTER_INFO, POINTER_TOUCH_INFO,
        },
        WindowsAndMessaging::{POINTER_INPUT_TYPE, PT_TOUCH, TOUCH_MASK_PRESSURE},
    },
};

use crate::HiLoWord as _;

/// Matches `gpui::GestureTuning::default().touch_slop` (`8.0` logical px).
pub(crate) const TOUCH_TAP_SLOP_PX: f32 = 8.0;

/// Upper bound of Win32 `POINTER_TOUCH_INFO::pressure` (`0..=1024`).
pub(crate) const MAX_TOUCH_PRESSURE: u32 = 1024;

/// Returns `true` strictly for touchscreen contacts (`PT_TOUCH`).
///
/// Physical mice (`PT_MOUSE`), precision touchpads (`PT_TOUCHPAD`, handled by
/// `DirectManipulationHandler`), and pens (`PT_PEN`) return `false`.
#[inline]
pub(crate) fn is_touch_pointer_type(pointer_type: POINTER_INPUT_TYPE) -> bool {
    pointer_type == PT_TOUCH
}

/// Converts client-area physical pixels into logical GPUI pixels.
///
/// Guards against non-positive or non-finite scale factors by falling back to `1.0`.
#[inline]
pub(crate) fn physical_client_to_logical(x: i32, y: i32, scale_factor: f32) -> Point<Pixels> {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    point(px(x as f32 / scale), px(y as f32 / scale))
}

/// Normalizes a Win32 `POINTER_TOUCH_INFO` pressure value (`0..=1024`) into
/// GPUI's `0.0..=1.0` force range when `TOUCH_MASK_PRESSURE` is set.
#[inline]
pub(crate) fn normalize_touch_pressure(touch_mask: u32, raw_pressure: u32) -> Option<f32> {
    if (touch_mask & TOUCH_MASK_PRESSURE) == 0 {
        return None;
    }
    Some(raw_pressure.min(MAX_TOUCH_PRESSURE) as f32 / MAX_TOUCH_PRESSURE as f32)
}

#[derive(Clone, Copy, Debug)]
struct ActiveTouchPointer {
    pointer_id: u32,
    touch_id: TouchId,
    start_position: Point<Pixels>,
    last_position: Point<Pixels>,
    exceeded_slop: bool,
    multi_touch: bool,
}

/// Result of ending a tracked touch contact on `WM_POINTERUP`.
#[derive(Clone, Debug)]
pub(crate) struct TouchUpOutcome {
    pub(crate) event: TouchEvent,
    /// `true` only when a single-finger, uncancelled contact stayed within
    /// `TOUCH_TAP_SLOP_PX` from down through release (i.e. a tap, not a pan).
    pub(crate) is_tap: bool,
}

/// Per-window tracker for active `PT_TOUCH` contacts.
///
/// Assigns monotonically increasing [`TouchId`]s so identifiers are never
/// reused even when Windows wraps 16-bit pointer IDs, and distinguishes taps
/// from pans/multi-touch/cancellations for on-screen keyboard gating.
#[derive(Debug, Default)]
pub(crate) struct TouchState {
    next_touch_id: u64,
    active: SmallVec<[ActiveTouchPointer; 4]>,
}

impl TouchState {
    pub(crate) fn new() -> Self {
        Self {
            next_touch_id: 1,
            active: SmallVec::new(),
        }
    }

    #[inline]
    pub(crate) fn is_active(&self, pointer_id: u32) -> bool {
        self.active.iter().any(|p| p.pointer_id == pointer_id)
    }

    fn alloc_touch_id(&mut self) -> TouchId {
        let id = self.next_touch_id.max(1);
        self.next_touch_id = id.wrapping_add(1).max(1);
        TouchId(id)
    }

    pub(crate) fn on_pointer_down(
        &mut self,
        pointer_id: u32,
        position: Point<Pixels>,
        force: Option<f32>,
    ) -> TouchEvent {
        // Drop any stale entry with the same Win32 pointer_id before inserting.
        self.active.retain(|p| p.pointer_id != pointer_id);

        let is_multi_touch = !self.active.is_empty();
        if is_multi_touch {
            for pointer in &mut self.active {
                pointer.multi_touch = true;
            }
        }

        let touch_id = self.alloc_touch_id();
        self.active.push(ActiveTouchPointer {
            pointer_id,
            touch_id,
            start_position: position,
            last_position: position,
            exceeded_slop: false,
            multi_touch: is_multi_touch,
        });

        TouchEvent {
            id: touch_id,
            phase: TouchPhase::Started,
            position,
            predicted_position: None,
            force,
        }
    }

    pub(crate) fn on_pointer_update(
        &mut self,
        pointer_id: u32,
        position: Point<Pixels>,
        force: Option<f32>,
        in_contact: bool,
        canceled: bool,
    ) -> Option<TouchEvent> {
        let index = self
            .active
            .iter()
            .position(|p| p.pointer_id == pointer_id)?;

        if canceled {
            let removed = self.active.swap_remove(index);
            return Some(TouchEvent {
                id: removed.touch_id,
                phase: TouchPhase::Cancelled,
                position,
                predicted_position: None,
                force,
            });
        }

        if !in_contact {
            return None;
        }

        let pointer = &mut self.active[index];
        pointer.last_position = position;
        if !pointer.exceeded_slop && exceeds_tap_slop(pointer.start_position, position) {
            pointer.exceeded_slop = true;
        }

        Some(TouchEvent {
            id: pointer.touch_id,
            phase: TouchPhase::Moved,
            position,
            predicted_position: None,
            force,
        })
    }

    pub(crate) fn on_pointer_up(
        &mut self,
        pointer_id: u32,
        position: Point<Pixels>,
        force: Option<f32>,
        canceled: bool,
    ) -> Option<TouchUpOutcome> {
        let index = self
            .active
            .iter()
            .position(|p| p.pointer_id == pointer_id)?;
        let pointer = self.active.swap_remove(index);

        if canceled {
            return Some(TouchUpOutcome {
                event: TouchEvent {
                    id: pointer.touch_id,
                    phase: TouchPhase::Cancelled,
                    position,
                    predicted_position: None,
                    force,
                },
                is_tap: false,
            });
        }

        let moved_far = pointer.exceeded_slop || exceeds_tap_slop(pointer.start_position, position);
        let is_tap = !moved_far && !pointer.multi_touch;

        Some(TouchUpOutcome {
            event: TouchEvent {
                id: pointer.touch_id,
                phase: TouchPhase::Ended,
                position,
                predicted_position: None,
                force,
            },
            is_tap,
        })
    }

    pub(crate) fn on_pointer_capture_changed(
        &mut self,
        pointer_id: u32,
        position: Option<Point<Pixels>>,
    ) -> Option<TouchEvent> {
        let index = self
            .active
            .iter()
            .position(|p| p.pointer_id == pointer_id)?;
        let pointer = self.active.swap_remove(index);
        Some(TouchEvent {
            id: pointer.touch_id,
            phase: TouchPhase::Cancelled,
            position: position.unwrap_or(pointer.last_position),
            predicted_position: None,
            force: None,
        })
    }

    pub(crate) fn cancel_all(&mut self) -> SmallVec<[TouchEvent; 4]> {
        self.active
            .drain(..)
            .map(|pointer| TouchEvent {
                id: pointer.touch_id,
                phase: TouchPhase::Cancelled,
                position: pointer.last_position,
                predicted_position: None,
                force: None,
            })
            .collect()
    }
}

#[inline]
fn exceeds_tap_slop(start: Point<Pixels>, current: Point<Pixels>) -> bool {
    let dx = f64::from(current.x - start.x);
    let dy = f64::from(current.y - start.y);
    (dx * dx + dy * dy).sqrt() > f64::from(TOUCH_TAP_SLOP_PX)
}

/// Extracted Win32 pointer sample for a `PT_TOUCH` message.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PointerSample {
    pub(crate) position: Point<Pixels>,
    pub(crate) force: Option<f32>,
    pub(crate) in_contact: bool,
    pub(crate) canceled: bool,
}

/// Queries the Win32 `POINTER_INPUT_TYPE` for `pointer_id`.
pub(crate) fn query_pointer_type(pointer_id: u32) -> Option<POINTER_INPUT_TYPE> {
    let mut pointer_type = POINTER_INPUT_TYPE::default();
    unsafe { GetPointerType(pointer_id, &mut pointer_type).ok()? };
    Some(pointer_type)
}

/// Queries touch contact geometry, contact/cancel flags, and optional pressure
/// for a `PT_TOUCH` message, falling back cleanly from `GetPointerTouchInfo` to
/// `GetPointerInfo` and finally `lparam` screen coordinates.
pub(crate) fn query_touch_sample(
    hwnd: HWND,
    pointer_id: u32,
    lparam: LPARAM,
    scale_factor: f32,
) -> PointerSample {
    let mut touch_info = POINTER_TOUCH_INFO::default();
    if unsafe { GetPointerTouchInfo(pointer_id, &mut touch_info).is_ok() } {
        let info = touch_info.pointerInfo;
        let position = screen_point_to_logical(hwnd, info.ptPixelLocation, scale_factor);
        let force = normalize_touch_pressure(touch_info.touchMask, touch_info.pressure);
        let flags = info.pointerFlags;
        return PointerSample {
            position,
            force,
            in_contact: flags.contains(POINTER_FLAG_INCONTACT),
            canceled: flags.contains(POINTER_FLAG_CANCELED),
        };
    }

    let mut pointer_info = POINTER_INFO::default();
    if unsafe { GetPointerInfo(pointer_id, &mut pointer_info).is_ok() } {
        let position = screen_point_to_logical(hwnd, pointer_info.ptPixelLocation, scale_factor);
        let flags = pointer_info.pointerFlags;
        return PointerSample {
            position,
            force: None,
            in_contact: flags.contains(POINTER_FLAG_INCONTACT),
            canceled: flags.contains(POINTER_FLAG_CANCELED),
        };
    }

    let screen_pt = POINT {
        x: i32::from(lparam.signed_loword()),
        y: i32::from(lparam.signed_hiword()),
    };
    PointerSample {
        position: screen_point_to_logical(hwnd, screen_pt, scale_factor),
        force: None,
        in_contact: true,
        canceled: false,
    }
}

fn screen_point_to_logical(hwnd: HWND, mut pt: POINT, scale_factor: f32) -> Point<Pixels> {
    let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
    physical_client_to_logical(pt.x, pt.y, scale_factor)
}

#[cfg(test)]
mod tests {
    use gpui::{TouchPhase, point, px};
    use windows::Win32::UI::WindowsAndMessaging::{
        PT_MOUSE, PT_PEN, PT_POINTER, PT_TOUCH, PT_TOUCHPAD, TOUCH_MASK_PRESSURE,
    };

    use super::{
        TouchState, is_touch_pointer_type, normalize_touch_pressure, physical_client_to_logical,
    };

    #[test]
    fn filters_strictly_to_pt_touch() {
        assert!(is_touch_pointer_type(PT_TOUCH));
        assert!(!is_touch_pointer_type(PT_MOUSE));
        assert!(!is_touch_pointer_type(PT_TOUCHPAD));
        assert!(!is_touch_pointer_type(PT_PEN));
        assert!(!is_touch_pointer_type(PT_POINTER));
    }

    #[test]
    fn converts_physical_client_coordinates_to_logical_pixels() {
        assert_eq!(
            physical_client_to_logical(200, 100, 1.0),
            point(px(200.0), px(100.0))
        );
        assert_eq!(
            physical_client_to_logical(250, 125, 1.25),
            point(px(200.0), px(100.0))
        );
        assert_eq!(
            physical_client_to_logical(300, 150, 1.5),
            point(px(200.0), px(100.0))
        );
        assert_eq!(
            physical_client_to_logical(400, 200, 2.0),
            point(px(200.0), px(100.0))
        );
        assert_eq!(
            physical_client_to_logical(-20, 40, 2.0),
            point(px(-10.0), px(20.0))
        );
        // Invalid scale factors fall back to 1.0 instead of producing NaN/Inf.
        assert_eq!(
            physical_client_to_logical(64, 32, 0.0),
            point(px(64.0), px(32.0))
        );
        assert_eq!(
            physical_client_to_logical(64, 32, -2.0),
            point(px(64.0), px(32.0))
        );
        assert_eq!(
            physical_client_to_logical(64, 32, f32::NAN),
            point(px(64.0), px(32.0))
        );
    }

    #[test]
    fn normalizes_pressure_only_when_mask_present_and_clamps_to_unit_range() {
        assert_eq!(normalize_touch_pressure(0, 512), None);
        assert_eq!(normalize_touch_pressure(TOUCH_MASK_PRESSURE, 0), Some(0.0));
        assert_eq!(
            normalize_touch_pressure(TOUCH_MASK_PRESSURE, 512),
            Some(0.5)
        );
        assert_eq!(
            normalize_touch_pressure(TOUCH_MASK_PRESSURE, 1024),
            Some(1.0)
        );
        assert_eq!(
            normalize_touch_pressure(TOUCH_MASK_PRESSURE, 2048),
            Some(1.0)
        );
    }

    #[test]
    fn tap_within_slop_resolves_as_tap_and_never_reuses_touch_ids() {
        let mut state = TouchState::new();
        let down1 = state.on_pointer_down(7, point(px(100.0), px(200.0)), Some(0.4));
        assert_eq!(down1.phase, TouchPhase::Started);
        assert_eq!(down1.force, Some(0.4));
        assert!(state.is_active(7));

        let mv = state
            .on_pointer_update(7, point(px(103.0), px(204.0)), Some(0.5), true, false)
            .expect("active in-contact update emits Moved");
        assert_eq!(mv.id, down1.id);
        assert_eq!(mv.phase, TouchPhase::Moved);

        let up1 = state
            .on_pointer_up(7, point(px(104.0), px(205.0)), Some(0.0), false)
            .expect("active pointer emits Ended");
        assert_eq!(up1.event.id, down1.id);
        assert_eq!(up1.event.phase, TouchPhase::Ended);
        assert!(up1.is_tap);
        assert!(!state.is_active(7));

        // Even if Windows reuses pointer_id 7 on the next touch, TouchId must be distinct.
        let down2 = state.on_pointer_down(7, point(px(100.0), px(200.0)), None);
        assert_ne!(down2.id, down1.id);
    }

    #[test]
    fn pan_beyond_slop_is_not_a_tap_even_if_finger_returns_to_origin() {
        let mut state = TouchState::new();
        let _ = state.on_pointer_down(11, point(px(50.0), px(50.0)), None);
        let mv = state
            .on_pointer_update(11, point(px(50.0), px(80.0)), None, true, false)
            .expect("pan move");
        assert_eq!(mv.phase, TouchPhase::Moved);

        // Moving back to start before lifting still must not count as a tap.
        let _ = state
            .on_pointer_update(11, point(px(50.0), px(50.0)), None, true, false)
            .expect("return move");
        let up = state
            .on_pointer_up(11, point(px(50.0), px(50.0)), None, false)
            .expect("pan end");
        assert_eq!(up.event.phase, TouchPhase::Ended);
        assert!(!up.is_tap);
    }

    #[test]
    fn jump_on_release_beyond_slop_is_not_a_tap() {
        let mut state = TouchState::new();
        let _ = state.on_pointer_down(12, point(px(10.0), px(10.0)), None);
        let up = state
            .on_pointer_up(12, point(px(40.0), px(10.0)), None, false)
            .expect("release");
        assert_eq!(up.event.phase, TouchPhase::Ended);
        assert!(!up.is_tap);
    }

    #[test]
    fn canceled_and_capture_changed_emit_cancelled_and_never_tap() {
        let mut state = TouchState::new();
        let down1 = state.on_pointer_down(20, point(px(10.0), px(20.0)), None);
        let cancel1 = state
            .on_pointer_update(20, point(px(11.0), px(21.0)), None, true, true)
            .expect("canceled update");
        assert_eq!(cancel1.id, down1.id);
        assert_eq!(cancel1.phase, TouchPhase::Cancelled);
        assert!(!state.is_active(20));

        let down2 = state.on_pointer_down(21, point(px(30.0), px(40.0)), None);
        let cancel2 = state
            .on_pointer_up(21, point(px(30.0), px(40.0)), None, true)
            .expect("canceled up");
        assert_eq!(cancel2.event.id, down2.id);
        assert_eq!(cancel2.event.phase, TouchPhase::Cancelled);
        assert!(!cancel2.is_tap);

        let down3 = state.on_pointer_down(22, point(px(60.0), px(70.0)), None);
        let _ = state.on_pointer_update(22, point(px(62.0), px(75.0)), None, true, false);
        let cap = state
            .on_pointer_capture_changed(22, None)
            .expect("capture changed");
        assert_eq!(cap.id, down3.id);
        assert_eq!(cap.phase, TouchPhase::Cancelled);
        assert_eq!(cap.position, point(px(62.0), px(75.0)));
        assert!(!state.is_active(22));
    }

    #[test]
    fn hover_and_untracked_updates_are_ignored_and_multi_touch_suppresses_tap() {
        let mut state = TouchState::new();
        assert!(
            state
                .on_pointer_update(99, point(px(1.0), px(1.0)), None, true, false)
                .is_none()
        );
        assert!(
            state
                .on_pointer_up(99, point(px(1.0), px(1.0)), None, false)
                .is_none()
        );

        let _ = state.on_pointer_down(1, point(px(10.0), px(10.0)), None);
        // Hovering update (in_contact = false) does not emit Moved.
        assert!(
            state
                .on_pointer_update(1, point(px(12.0), px(12.0)), None, false, false)
                .is_none()
        );
        // Second simultaneous finger marks both contacts as multi-touch (non-tap).
        let _ = state.on_pointer_down(2, point(px(80.0), px(10.0)), None);
        let up1 = state
            .on_pointer_up(1, point(px(10.0), px(10.0)), None, false)
            .expect("finger 1 up");
        let up2 = state
            .on_pointer_up(2, point(px(80.0), px(10.0)), None, false)
            .expect("finger 2 up");
        assert!(!up1.is_tap);
        assert!(!up2.is_tap);
    }

    #[test]
    fn cancel_all_drains_every_active_touch() {
        let mut state = TouchState::new();
        let d1 = state.on_pointer_down(3, point(px(5.0), px(6.0)), None);
        let d2 = state.on_pointer_down(4, point(px(15.0), px(16.0)), None);
        let cancelled = state.cancel_all();
        assert_eq!(cancelled.len(), 2);
        assert_eq!(cancelled[0].id, d1.id);
        assert_eq!(cancelled[0].phase, TouchPhase::Cancelled);
        assert_eq!(cancelled[1].id, d2.id);
        assert_eq!(cancelled[1].phase, TouchPhase::Cancelled);
        assert!(!state.is_active(3));
        assert!(!state.is_active(4));
    }
}

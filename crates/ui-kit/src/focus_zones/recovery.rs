//! Reacquire a missing controller stop after a list or panel has been rebuilt.

use super::{App, Window, WindowZones, ZoneSlot, remember_focus, slot_of};

pub(super) fn restore(
    current: Option<ZoneSlot>,
    zones: &WindowZones,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(slot) = zones.last_slot else {
        return false;
    };
    let index = slot.index();
    let Some(container) = zones.containers[index].as_ref() else {
        return false;
    };
    // Do not steal focus from another zone, a text field or a specific child.
    if current.is_some() && !container.is_focused(window) {
        return false;
    }
    let Some(last) = zones.last_focused[index].as_ref() else {
        return false;
    };
    let target = if window.tab_stop_bounds().any(|(h, _)| h == last)
        && slot_of(last, &zones.containers, window) == Some(slot)
    {
        last.clone()
    } else {
        let Some(point) = zones.last_point[index] else {
            return false;
        };
        let nearest = window
            .tab_stop_bounds()
            .filter(|(h, _)| slot_of(h, &zones.containers, window) == Some(slot))
            .min_by_key(|(_, b)| {
                let dy = (point.y - point.y.clamp(b.top(), b.bottom())).abs();
                let dx = (point.x - point.x.clamp(b.left(), b.right())).abs();
                (dy, dx, (point.x - b.center().x).abs())
            });
        let Some((handle, _)) = nearest else {
            return false;
        };
        handle.clone()
    };
    target.focus(window, cx);
    remember_focus(slot, zones, zones.vertical_x, window, cx);
    true
}

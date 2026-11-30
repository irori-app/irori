//! Desktop directional focus zones and 2D grid movement for controller
//! navigation outside Big Picture.
//!
//! Ordinary desktop screens are arranged in up to three horizontal columns:
//! the main [`ZoneSlot::Sidebar`], an optional [`ZoneSlot::SubNav`] (such as
//! Settings' category list), and the active [`ZoneSlot::Content`] area.
//! Views register their container [`FocusHandle`] during render; when a
//! controller direction is not consumed by the focused widget itself:
//!
//! - `Up` / `Down` step focus strictly inside the current zone and stop at its
//!   top or bottom edge instead of spilling into another column.
//! - `Left` / `Right` remember the zone's last focused control and move to the
//!   adjacent column, restoring where the user left off when they return.
//! - `LB` / `RB` dispatch [`PrevTab`] / [`NextTab`] when the current screen
//!   offers horizontal tabs.

use std::collections::HashMap;

use gpui_kit::{AnyWindowHandle, App, FocusHandle, Global, InteractiveElement, Window, actions};

actions!(
    irori_focus_zones,
    [
        /// Switch to the previous horizontal tab on the active screen (`LB`).
        PrevTab,
        /// Switch to the next horizontal tab on the active screen (`RB`).
        NextTab,
    ]
);

/// Horizontal column slots ordered from left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ZoneSlot {
    Sidebar,
    SubNav,
    Content,
}

impl ZoneSlot {
    const ORDERED: [ZoneSlot; 3] = [ZoneSlot::Sidebar, ZoneSlot::SubNav, ZoneSlot::Content];

    fn index(self) -> usize {
        match self {
            ZoneSlot::Sidebar => 0,
            ZoneSlot::SubNav => 1,
            ZoneSlot::Content => 2,
        }
    }
}

/// Cardinal movement direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Default)]
struct WindowZones {
    containers: [Option<FocusHandle>; 3],
    last_focused: [Option<FocusHandle>; 3],
}

#[derive(Default)]
struct FocusZonesGlobal {
    windows: HashMap<AnyWindowHandle, WindowZones>,
}

impl Global for FocusZonesGlobal {}

pub(crate) fn install(cx: &mut App) {
    if !cx.has_global::<FocusZonesGlobal>() {
        cx.set_global(FocusZonesGlobal::default());
    }
}

fn ensure_global(cx: &mut App) -> &mut FocusZonesGlobal {
    if !cx.has_global::<FocusZonesGlobal>() {
        cx.set_global(FocusZonesGlobal::default());
    }
    cx.global_mut::<FocusZonesGlobal>()
}

/// Clear [`ZoneSlot::SubNav`] at the start of a shell render pass so routes
/// without a sub-sidebar never keep stale handles from Settings.
pub fn clear_sub_nav(window: &Window, cx: &mut App) {
    let win = window.window_handle();
    if let Some(zones) = ensure_global(cx).windows.get_mut(&win) {
        zones.containers[ZoneSlot::SubNav.index()] = None;
    }
}

/// Register the container [`FocusHandle`] for `slot` in `window`.
pub fn register_zone(slot: ZoneSlot, handle: &FocusHandle, window: &Window, cx: &mut App) {
    let win = window.window_handle();
    let entry = ensure_global(cx).windows.entry(win).or_default();
    entry.containers[slot.index()] = Some(handle.clone());
}

/// Remove a window's zone state when closed.
pub fn unregister_window(window: &Window, cx: &mut App) {
    let win = window.window_handle();
    if cx.has_global::<FocusZonesGlobal>() {
        cx.global_mut::<FocusZonesGlobal>().windows.remove(&win);
    }
}

/// Pure 2D grid step helper for card grids (`cols >= 1`).
///
/// Returns `None` when pressing past an outer edge (including `Left` at
/// column 0, allowing zone routing to jump to the sidebar/sub-nav). Pressing
/// `Down` from the penultimate row onto a shorter final row snaps to the last
/// card so every item stays reachable with `Down`.
pub fn grid_step(index: usize, len: usize, cols: usize, dir: Direction) -> Option<usize> {
    if len == 0 || index >= len {
        return None;
    }
    let cols = cols.max(1);
    let col = index % cols;
    match dir {
        Direction::Left => (col > 0).then(|| index - 1),
        Direction::Right => (col + 1 < cols && index + 1 < len).then(|| index + 1),
        Direction::Up => (index >= cols).then(|| index - cols),
        Direction::Down => {
            if index + cols < len {
                Some(index + cols)
            } else {
                let row = index / cols;
                let last_row = (len - 1) / cols;
                (row < last_row).then(|| len - 1)
            }
        }
    }
}

/// Focus the first tab-stoppable descendant inside `container`.
/// Returns whether focus actually landed inside `container`.
fn focus_first_in_zone(container: &FocusHandle, window: &mut Window, cx: &mut App) -> bool {
    window.focus(container, cx);
    window.focus_next(cx);
    container.contains_focused(window, cx)
}

/// Enter `target`, restoring `saved` if it is still mounted inside `target`,
/// otherwise focusing the first focusable control in `target`.
fn enter_zone(
    target: &FocusHandle,
    saved: Option<&FocusHandle>,
    previous: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if let Some(saved) = saved {
        window.focus(saved, cx);
        if target.contains_focused(window, cx) {
            return true;
        }
    }
    if focus_first_in_zone(target, window, cx) {
        return true;
    }
    if let Some(prev) = previous {
        window.focus(prev, cx);
    }
    false
}

/// Step focus forward or backward strictly inside `container`, stopping at its
/// edge instead of crossing into another zone or wrapping.
fn step_within_zone(
    container: &FocusHandle,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let previous = window.focused(cx);
    if forward {
        window.focus_next(cx);
    } else {
        window.focus_prev(cx);
    }
    let after = window.focused(cx);
    let stayed_inside = container.contains_focused(window, cx);
    if stayed_inside && after.as_ref() != previous.as_ref() {
        return true;
    }
    if let Some(prev) = previous {
        window.focus(&prev, cx);
    }
    false
}

/// Route an unhandled cardinal direction through the active window's focus
/// zones. Returns `true` if zones are registered for this window (whether focus
/// moved or intentionally stopped at a zone edge), or `false` when no zones are
/// registered so standalone/test windows can fall back to standard Tab order.
pub fn route_direction(dir: Direction, window: &mut Window, cx: &mut App) -> bool {
    let win = window.window_handle();
    let Some((containers, last_focused)) = cx
        .try_global::<FocusZonesGlobal>()
        .and_then(|g| g.windows.get(&win))
        .map(|z| (z.containers.clone(), z.last_focused.clone()))
    else {
        return false;
    };
    if containers.iter().all(Option::is_none) {
        return false;
    }

    // Check most specific slots first (Content / SubNav before Sidebar).
    let active_slot = [ZoneSlot::Content, ZoneSlot::SubNav, ZoneSlot::Sidebar]
        .into_iter()
        .find(|slot| {
            containers[slot.index()]
                .as_ref()
                .is_some_and(|h| h.contains_focused(window, cx))
        });

    let Some(current_slot) = active_slot else {
        // Nothing focused in any zone yet: enter Content first, else Sidebar.
        for preferred in [ZoneSlot::Content, ZoneSlot::SubNav, ZoneSlot::Sidebar] {
            if let Some(target) = containers[preferred.index()].as_ref()
                && enter_zone(
                    target,
                    last_focused[preferred.index()].as_ref(),
                    None,
                    window,
                    cx,
                )
            {
                return true;
            }
        }
        return true;
    };

    let current_container = match containers[current_slot.index()].as_ref() {
        Some(h) => h,
        None => return false,
    };

    match dir {
        Direction::Up => {
            step_within_zone(current_container, false, window, cx);
            if let Some(now) = window.focused(cx)
                && current_container.contains_focused(window, cx)
            {
                let entry = ensure_global(cx).windows.entry(win).or_default();
                entry.last_focused[current_slot.index()] = Some(now);
            }
            true
        }
        Direction::Down => {
            step_within_zone(current_container, true, window, cx);
            if let Some(now) = window.focused(cx)
                && current_container.contains_focused(window, cx)
            {
                let entry = ensure_global(cx).windows.entry(win).or_default();
                entry.last_focused[current_slot.index()] = Some(now);
            }
            true
        }
        Direction::Left | Direction::Right => {
            let previous = window.focused(cx);
            if let Some(prev) = previous.clone()
                && current_container.contains_focused(window, cx)
            {
                let entry = ensure_global(cx).windows.entry(win).or_default();
                entry.last_focused[current_slot.index()] = Some(prev);
            }
            let candidates: Vec<ZoneSlot> = match dir {
                Direction::Left => ZoneSlot::ORDERED[..current_slot.index()]
                    .iter()
                    .rev()
                    .copied()
                    .collect(),
                Direction::Right => ZoneSlot::ORDERED[current_slot.index() + 1..].to_vec(),
                Direction::Up | Direction::Down => Vec::new(),
            };
            for next_slot in candidates {
                if let Some(target) = containers[next_slot.index()].as_ref()
                    && enter_zone(
                        target,
                        last_focused[next_slot.index()].as_ref(),
                        previous.as_ref(),
                        window,
                        cx,
                    )
                {
                    if let Some(now) = window.focused(cx)
                        && target.contains_focused(window, cx)
                    {
                        let entry = ensure_global(cx).windows.entry(win).or_default();
                        entry.last_focused[next_slot.index()] = Some(now);
                    }
                    return true;
                }
            }
            // No adjacent zone in that direction: stop cleanly at the boundary.
            true
        }
    }
}

/// Sync a pool of per-item [`FocusHandle`]s for a 2D card grid so cards keep
/// stable handles across renders and support arrow-key 2D movement.
/// Set `tab_stop = true` for whole clickable cards, or `false` for cards whose
/// inner buttons hold focus.
pub fn sync_focus_handles(
    handles: &mut Vec<FocusHandle>,
    count: usize,
    tab_stop: bool,
    cx: &mut App,
) {
    if handles.len() < count {
        handles.resize_with(count, || cx.focus_handle().tab_stop(tab_stop));
    } else if handles.len() > count {
        handles.truncate(count);
    }
}

/// Handle a key-down arrow event inside a 2D card grid backed by `handles`.
/// Returns `true` when focus moved inside the grid (caller stops propagation);
/// returns `false` at outer boundaries (e.g. `Left` on column 0) so zone
/// routing can jump to an adjacent column.
///
/// When `focus_first_child` is `true`, focuses the first tab-stoppable control
/// inside the target card (for cards containing action buttons).
pub fn handle_grid_arrow(
    key: &str,
    handles: &[FocusHandle],
    cols: usize,
    focus_first_child: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let dir = match key {
        "up" => Direction::Up,
        "down" => Direction::Down,
        "left" => Direction::Left,
        "right" => Direction::Right,
        _ => return false,
    };
    let Some(current) = handles.iter().position(|h| h.contains_focused(window, cx)) else {
        return false;
    };
    let Some(next) = grid_step(current, handles.len(), cols, dir) else {
        return false;
    };
    if let Some(target) = handles.get(next) {
        if focus_first_child {
            focus_first_in_zone(target, window, cx);
        } else {
            target.focus(window, cx);
        }
        return true;
    }
    false
}

/// Make an interactive card element focusable inside a 2D card grid while
/// preserving Irori's focus-visible ring.
pub fn grid_card_focus<E: InteractiveElement>(el: E, handle: &FocusHandle) -> E {
    el.track_focus(handle)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Context, IntoElement, ParentElement as _, Render, TestAppContext, div};

    use super::*;

    #[test]
    fn grid_step_navigates_in_2d_and_stops_at_outer_edges() {
        // 3 columns, 7 items:
        // [0, 1, 2]
        // [3, 4, 5]
        // [6]
        assert_eq!(grid_step(0, 7, 3, Direction::Left), None);
        assert_eq!(grid_step(0, 7, 3, Direction::Up), None);
        assert_eq!(grid_step(0, 7, 3, Direction::Right), Some(1));
        assert_eq!(grid_step(0, 7, 3, Direction::Down), Some(3));
        assert_eq!(grid_step(2, 7, 3, Direction::Right), None);
        assert_eq!(grid_step(3, 7, 3, Direction::Left), None);
        assert_eq!(grid_step(4, 7, 3, Direction::Left), Some(3));
        assert_eq!(grid_step(4, 7, 3, Direction::Up), Some(1));
        // Short final row snaps to the last item when pressing Down.
        assert_eq!(grid_step(5, 7, 3, Direction::Down), Some(6));
        assert_eq!(grid_step(6, 7, 3, Direction::Down), None);
        assert_eq!(grid_step(6, 7, 3, Direction::Right), None);
        assert_eq!(grid_step(6, 7, 3, Direction::Up), Some(3));
    }

    struct ThreeZones {
        sidebar_zone: FocusHandle,
        s1: FocusHandle,
        s2: FocusHandle,
        sub_zone: FocusHandle,
        m1: FocusHandle,
        m2: FocusHandle,
        content_zone: FocusHandle,
        c1: FocusHandle,
        c2: FocusHandle,
    }

    impl Render for ThreeZones {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            register_zone(ZoneSlot::Sidebar, &self.sidebar_zone, window, cx);
            register_zone(ZoneSlot::SubNav, &self.sub_zone, window, cx);
            register_zone(ZoneSlot::Content, &self.content_zone, window, cx);
            div()
                .child(
                    div()
                        .id("sidebar")
                        .track_focus(&self.sidebar_zone)
                        .child(div().id("s1").track_focus(&self.s1).child("S1"))
                        .child(div().id("s2").track_focus(&self.s2).child("S2")),
                )
                .child(
                    div()
                        .id("sub")
                        .track_focus(&self.sub_zone)
                        .child(div().id("m1").track_focus(&self.m1).child("M1"))
                        .child(div().id("m2").track_focus(&self.m2).child("M2")),
                )
                .child(
                    div()
                        .id("content")
                        .track_focus(&self.content_zone)
                        .child(div().id("c1").track_focus(&self.c1).child("C1"))
                        .child(div().id("c2").track_focus(&self.c2).child("C2")),
                )
        }
    }

    #[gpui_kit::test]
    fn zones_stop_at_vertical_edges_and_remember_last_focus_across_columns(
        cx: &mut TestAppContext,
    ) {
        let window = cx.add_window(|_, cx| ThreeZones {
            sidebar_zone: cx.focus_handle(),
            s1: cx.focus_handle().tab_stop(true),
            s2: cx.focus_handle().tab_stop(true),
            sub_zone: cx.focus_handle(),
            m1: cx.focus_handle().tab_stop(true),
            m2: cx.focus_handle().tab_stop(true),
            content_zone: cx.focus_handle(),
            c1: cx.focus_handle().tab_stop(true),
            c2: cx.focus_handle().tab_stop(true),
        });
        cx.run_until_parked();

        // Start on S1, move Down to S2, then another Down must STOP on S2 (not spill to M1).
        window
            .update(cx, |v, window, cx| {
                v.s1.focus(window, cx);
                assert!(route_direction(Direction::Down, window, cx));
                assert!(v.s2.is_focused(window));
                assert!(route_direction(Direction::Down, window, cx));
                assert!(v.s2.is_focused(window), "Down at bottom stops in Sidebar");
                assert!(route_direction(Direction::Left, window, cx));
                assert!(v.s2.is_focused(window), "Left at leftmost zone stops");

                // Move Right into SubNav (lands on M1), move Down to M2.
                assert!(route_direction(Direction::Right, window, cx));
                assert!(v.m1.is_focused(window));
                assert!(route_direction(Direction::Down, window, cx));
                assert!(v.m2.is_focused(window));

                // Move Right into Content (lands on C1), move Left back to SubNav -> remembers M2!
                assert!(route_direction(Direction::Right, window, cx));
                assert!(v.c1.is_focused(window));
                assert!(route_direction(Direction::Left, window, cx));
                assert!(v.m2.is_focused(window), "SubNav restores last focused M2");

                // Move Left back to Sidebar -> remembers S2!
                assert!(route_direction(Direction::Left, window, cx));
                assert!(v.s2.is_focused(window), "Sidebar restores last focused S2");
            })
            .unwrap();
    }
}

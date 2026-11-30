//! Desktop directional focus zones, horizontal rows, and 2D card grid helpers
//! for controller navigation outside Big Picture.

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
#[repr(usize)]
pub enum ZoneSlot {
    Sidebar = 0,
    SubNav = 1,
    Content = 2,
}

impl ZoneSlot {
    const ORDERED: [ZoneSlot; 3] = [ZoneSlot::Sidebar, ZoneSlot::SubNav, ZoneSlot::Content];
    fn index(self) -> usize {
        self as usize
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

#[derive(Clone, Default)]
struct WindowZones {
    containers: [Option<FocusHandle>; 3],
    default_focus: [Option<FocusHandle>; 3],
    last_focused: [Option<FocusHandle>; 3],
}

#[derive(Default)]
struct FocusZonesGlobal {
    windows: HashMap<AnyWindowHandle, WindowZones>,
}

impl Global for FocusZonesGlobal {}

pub(crate) fn install(cx: &mut App) {
    ensure_global(cx);
}

fn ensure_global(cx: &mut App) -> &mut FocusZonesGlobal {
    if !cx.has_global::<FocusZonesGlobal>() {
        cx.set_global(FocusZonesGlobal::default());
    }
    cx.global_mut::<FocusZonesGlobal>()
}

/// Clear [`ZoneSlot::SubNav`] and default entry handles at the start of a shell render.
pub fn clear_sub_nav(window: &Window, cx: &mut App) {
    if let Some(z) = ensure_global(cx).windows.get_mut(&window.window_handle()) {
        z.containers[ZoneSlot::SubNav.index()] = None;
        z.default_focus = Default::default();
    }
}

/// Register the container [`FocusHandle`] for `slot` in `window`.
pub fn register_zone(slot: ZoneSlot, handle: &FocusHandle, window: &Window, cx: &mut App) {
    ensure_global(cx)
        .windows
        .entry(window.window_handle())
        .or_default()
        .containers[slot.index()] = Some(handle.clone());
}

/// Register a preferred initial [`FocusHandle`] for `slot` when no prior focus was saved.
pub fn register_default_focus(slot: ZoneSlot, handle: &FocusHandle, window: &Window, cx: &mut App) {
    ensure_global(cx)
        .windows
        .entry(window.window_handle())
        .or_default()
        .default_focus[slot.index()] = Some(handle.clone());
}

/// Whether `window` has any registered focus zones.
pub fn has_zones(window: &Window, cx: &App) -> bool {
    cx.try_global::<FocusZonesGlobal>()
        .and_then(|g| g.windows.get(&window.window_handle()))
        .is_some_and(|z| z.containers.iter().any(Option::is_some))
}

/// Remove a window's zone state when closed.
pub fn unregister_window(window: &Window, cx: &mut App) {
    if cx.has_global::<FocusZonesGlobal>() {
        cx.global_mut::<FocusZonesGlobal>()
            .windows
            .remove(&window.window_handle());
    }
}

/// Pure 2D grid step helper (`cols >= 1`); returns `None` past outer edges.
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
        Direction::Down if index + cols < len => Some(index + cols),
        Direction::Down => (index / cols < (len - 1) / cols).then(|| len - 1),
    }
}

/// Focus the first tab-stoppable descendant inside `container`.
/// Returns whether focus actually landed inside `container`.
fn focus_first_in_zone(container: &FocusHandle, window: &mut Window, cx: &mut App) -> bool {
    window.focus(container, cx);
    window.focus_next(cx);
    container.contains_focused(window, cx)
}

/// Focus the first tab-stoppable descendant inside `container`, restoring the
/// previous focus if `container` has no mounted focusable controls.
pub fn focus_first_in_container(
    container: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let previous = window.focused(cx);
    if focus_first_in_zone(container, window, cx) {
        return true;
    }
    if let Some(prev) = previous {
        window.focus(&prev, cx);
    }
    false
}

/// Resolve the most specific registered slot that currently contains focus
/// (`Content` before `SubNav` before `Sidebar` so nested zones like Library
/// Focus/Drawer work cleanly).
fn resolve_slot(
    containers: &[Option<FocusHandle>; 3],
    window: &Window,
    cx: &App,
) -> Option<ZoneSlot> {
    [ZoneSlot::Content, ZoneSlot::SubNav, ZoneSlot::Sidebar]
        .into_iter()
        .find(|slot| {
            containers[slot.index()]
                .as_ref()
                .is_some_and(|h| h.contains_focused(window, cx))
        })
}

fn enter_zone(
    slot: ZoneSlot,
    zones: &WindowZones,
    previous: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let idx = slot.index();
    let Some(target) = zones.containers[idx].as_ref() else {
        return false;
    };
    for candidate in [
        zones.last_focused[idx].as_ref(),
        zones.default_focus[idx].as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        window.focus(candidate, cx);
        if resolve_slot(&zones.containers, window, cx) == Some(slot) {
            return true;
        }
    }
    if focus_first_in_zone(target, window, cx)
        && resolve_slot(&zones.containers, window, cx) == Some(slot)
    {
        return true;
    }
    if let Some(prev) = previous {
        window.focus(prev, cx);
    }
    false
}

fn remember_focus(slot: ZoneSlot, zones: &WindowZones, window: &Window, cx: &mut App) {
    if let Some(now) = window.focused(cx)
        && resolve_slot(&zones.containers, window, cx) == Some(slot)
    {
        ensure_global(cx)
            .windows
            .entry(window.window_handle())
            .or_default()
            .last_focused[slot.index()] = Some(now);
    }
}

/// Step focus forward or backward while `in_bounds` stays true; restores the
/// previous focus and returns `false` at the edge.
fn step_if(
    forward: bool,
    in_bounds: impl Fn(&Window, &App) -> bool,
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
    if in_bounds(window, cx) && after.as_ref() != previous.as_ref() {
        return true;
    }
    if let Some(prev) = previous {
        window.focus(&prev, cx);
    }
    false
}

/// Handle `left` / `right` arrow movement inside a horizontal row `row`.
/// Leaves `left` at the first item unhandled (`false`) so zone routing returns
/// to the sidebar; stops on the right edge unless `propagate_right_edge` is true.
pub fn handle_row_arrow(
    key: &str,
    row: &FocusHandle,
    propagate_right_edge: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if !row.contains_focused(window, cx) {
        return false;
    }
    let in_row = |w: &Window, cx: &App| row.contains_focused(w, cx);
    match key {
        "left" => step_if(false, in_row, window, cx),
        "right" => step_if(true, in_row, window, cx) || !propagate_right_edge,
        _ => false,
    }
}

/// Route an unhandled cardinal direction through the active window's focus
/// zones. Returns `false` when no zones are registered so standalone windows
/// keep default Tab order.
pub fn route_direction(dir: Direction, window: &mut Window, cx: &mut App) -> bool {
    let win = window.window_handle();
    let Some(zones) = cx
        .try_global::<FocusZonesGlobal>()
        .and_then(|g| g.windows.get(&win))
        .cloned()
    else {
        return false;
    };
    if zones.containers.iter().all(Option::is_none) {
        return false;
    }

    let Some(current_slot) = resolve_slot(&zones.containers, window, cx) else {
        for preferred in [ZoneSlot::Content, ZoneSlot::SubNav, ZoneSlot::Sidebar] {
            if enter_zone(preferred, &zones, None, window, cx) {
                return true;
            }
        }
        return true;
    };

    match dir {
        Direction::Up | Direction::Down => {
            step_if(
                dir == Direction::Down,
                |w, cx| resolve_slot(&zones.containers, w, cx) == Some(current_slot),
                window,
                cx,
            );
            remember_focus(current_slot, &zones, window, cx);
            true
        }
        Direction::Left | Direction::Right => {
            let previous = window.focused(cx);
            remember_focus(current_slot, &zones, window, cx);
            let candidates: Vec<ZoneSlot> = if dir == Direction::Left {
                ZoneSlot::ORDERED[..current_slot.index()]
                    .iter()
                    .rev()
                    .copied()
                    .collect()
            } else {
                ZoneSlot::ORDERED[current_slot.index() + 1..].to_vec()
            };
            for next_slot in candidates {
                if enter_zone(next_slot, &zones, previous.as_ref(), window, cx) {
                    remember_focus(next_slot, &zones, window, cx);
                    return true;
                }
            }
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
/// Returns `true` when focus moved inside the grid; `false` past outer edges.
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
    let Some(target) = grid_step(current, handles.len(), cols, dir).and_then(|i| handles.get(i))
    else {
        return false;
    };
    if focus_first_child {
        focus_first_in_zone(target, window, cx);
    } else {
        target.focus(window, cx);
    }
    true
}

/// Attach `handle` to a 2D grid card.
pub fn grid_card_focus<E: InteractiveElement>(el: E, handle: &FocusHandle) -> E {
    el.track_focus(handle)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Context, IntoElement, ParentElement as _, Render, TestAppContext, div};

    use super::*;

    #[test]
    fn grid_step_navigates_in_2d_and_stops_at_outer_edges() {
        let cases = [
            (0, Direction::Left, None),
            (0, Direction::Up, None),
            (0, Direction::Right, Some(1)),
            (0, Direction::Down, Some(3)),
            (2, Direction::Right, None),
            (3, Direction::Left, None),
            (4, Direction::Left, Some(3)),
            (4, Direction::Up, Some(1)),
            (5, Direction::Down, Some(6)),
            (6, Direction::Down, None),
            (6, Direction::Right, None),
            (6, Direction::Up, Some(3)),
        ];
        for (ix, dir, expected) in cases {
            assert_eq!(grid_step(ix, 7, 3, dir), expected);
        }
    }

    struct Zones {
        nested: bool,
        containers: [FocusHandle; 4], // sidebar, sub, row, content
        items: [[FocusHandle; 2]; 3], // sidebar, sub, content
    }

    impl Zones {
        fn new(nested: bool, cx: &mut Context<Self>) -> Self {
            Self {
                nested,
                containers: std::array::from_fn(|_| cx.focus_handle()),
                items: std::array::from_fn(|_| {
                    std::array::from_fn(|_| cx.focus_handle().tab_stop(true))
                }),
            }
        }
    }

    impl Render for Zones {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            register_zone(ZoneSlot::Sidebar, &self.containers[0], window, cx);
            register_zone(ZoneSlot::SubNav, &self.containers[1], window, cx);
            register_zone(ZoneSlot::Content, &self.containers[3], window, cx);
            if self.nested {
                register_default_focus(ZoneSlot::SubNav, &self.items[1][1], window, cx);
            }
            let pair = |id: &'static str, c: &FocusHandle, items: &[FocusHandle; 2]| {
                div()
                    .id(id)
                    .track_focus(c)
                    .child(div().id((id, 0usize)).track_focus(&items[0]))
                    .child(div().id((id, 1usize)).track_focus(&items[1]))
            };
            let sidebar = pair("sb", &self.containers[0], &self.items[0]);
            let row = pair("row", &self.containers[2], &self.items[1]);
            let content = pair("ct", &self.containers[3], &self.items[2]);
            let sub = div().id("sub").track_focus(&self.containers[1]).child(row);
            if self.nested {
                div().child(sidebar).child(sub.child(content))
            } else {
                div().child(sidebar).child(sub).child(content)
            }
        }
    }

    #[gpui_kit::test]
    fn zones_stop_at_vertical_edges_and_remember_last_focus_across_columns(
        cx: &mut TestAppContext,
    ) {
        let window = cx.add_window(|_, cx| Zones::new(false, cx));
        cx.run_until_parked();
        window
            .update(cx, |v, w, cx| {
                let [s, m, c] = &v.items;
                s[0].focus(w, cx);
                for (dir, target) in [
                    (Direction::Down, &s[1]),
                    (Direction::Down, &s[1]),
                    (Direction::Left, &s[1]),
                    (Direction::Right, &m[0]),
                    (Direction::Down, &m[1]),
                    (Direction::Right, &c[0]),
                    (Direction::Left, &m[1]),
                    (Direction::Left, &s[1]),
                ] {
                    assert!(route_direction(dir, w, cx) && target.is_focused(w));
                }
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn default_focus_row_arrows_and_nested_side_panel_route_cleanly(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| Zones::new(true, cx));
        cx.run_until_parked();
        window
            .update(cx, |v, w, cx| {
                let [s, m, c] = &v.items;
                s[0].focus(w, cx);
                assert!(route_direction(Direction::Right, w, cx) && m[1].is_focused(w));
                assert!(route_direction(Direction::Right, w, cx) && c[0].is_focused(w));
                assert!(route_direction(Direction::Left, w, cx) && m[1].is_focused(w));
                m[0].focus(w, cx);
                let row = &v.containers[2];
                assert!(handle_row_arrow("right", row, false, w, cx) && m[1].is_focused(w));
                assert!(handle_row_arrow("right", row, false, w, cx) && m[1].is_focused(w));
                assert!(handle_row_arrow("left", row, false, w, cx) && m[0].is_focused(w));
                assert!(!handle_row_arrow("left", row, false, w, cx));
                assert!(route_direction(Direction::Left, w, cx) && s[0].is_focused(w));
            })
            .unwrap();
    }
}

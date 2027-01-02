//! Desktop directional focus zones, horizontal rows, and 2D card grid helpers
//! for controller navigation outside Big Picture.

mod recovery;
mod spatial;

use std::collections::HashMap;

use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Bounds, FocusHandle, Global, InteractiveElement,
    IntoElement as _, Pixels, Point, Styled as _, Window, actions, canvas, px,
};

actions!(
    irori_focus_zones,
    [
        /// Switch to the previous horizontal tab on the active screen (`LB`).
        PrevTab,
        /// Switch to the next horizontal tab on the active screen (`RB`).
        NextTab,
        /// Focus the active screen's inline search input (`Y` / `Triangle`).
        FocusSearch,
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
    vertical_x: Option<Pixels>,
    last_slot: Option<ZoneSlot>,
    last_point: [Option<Point<Pixels>>; 3],
    bounds: [Option<Bounds<Pixels>>; 3],
}

#[derive(Default)]
struct FocusZonesGlobal {
    windows: HashMap<AnyWindowHandle, WindowZones>,
    // Modal-only windows may have no registered zones. Keep just the latest
    // column and invalidate it on any other focus transition.
    modal_anchor: Option<(AnyWindowHandle, u64, Pixels)>,
}

impl Global for FocusZonesGlobal {}

pub fn install(cx: &mut App) {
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
        z.bounds[ZoneSlot::SubNav.index()] = None;
        z.default_focus = Default::default();
    }
}

/// Clear a single [`ZoneSlot`] (e.g. `Sidebar` on routes that hide the main rail).
pub fn clear_zone(slot: ZoneSlot, window: &Window, cx: &mut App) {
    if let Some(z) = ensure_global(cx).windows.get_mut(&window.window_handle()) {
        let idx = slot.index();
        z.containers[idx] = None;
        z.default_focus[idx] = None;
        z.bounds[idx] = None;
    }
}

/// Register the painted window bounds for `slot` so right-stick scrolling hits
/// the currently focused zone even if the pointer sits elsewhere.
pub fn register_zone_bounds(slot: ZoneSlot, bounds: Bounds<Pixels>, window: &Window, cx: &mut App) {
    ensure_global(cx)
        .windows
        .entry(window.window_handle())
        .or_default()
        .bounds[slot.index()] = Some(bounds);
}

/// Zero-interference overlay child that records its parent's bounds for `slot`.
pub fn track_zone_bounds(slot: ZoneSlot) -> AnyElement {
    canvas(
        move |bounds, window, cx| register_zone_bounds(slot, bounds, window, cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Whether `window` currently has an open `gpui-kit` modal dialog or sheet.
/// Safe when a test window does not wrap its root in [`gpui_kit::component::Root`].
pub fn has_active_modal(window: &mut Window, cx: &mut App) -> bool {
    use gpui_kit::component::{Root, WindowExt as _};
    if window.root::<Root>().flatten().is_none() {
        return false;
    }
    window.has_active_dialog(cx) || window.has_active_sheet(cx)
}

/// Close the active `gpui-kit` dialog or sheet, returning whether one was open.
pub fn close_active_modal(window: &mut Window, cx: &mut App) -> bool {
    use gpui_kit::component::{Root, WindowExt as _};
    if window.root::<Root>().flatten().is_none() {
        return false;
    }
    if window.has_active_dialog(cx) {
        window.close_dialog(cx);
        return true;
    }
    if window.has_active_sheet(cx) {
        window.close_sheet(cx);
        return true;
    }
    false
}

/// Window-coordinate target point for synthesized controller scroll-wheel
/// events: uses the visible center while a modal is open, otherwise the center
/// of the focused zone's recorded bounds, falling back to `Content` or visible
/// center.
pub fn scroll_target(window: &mut Window, cx: &mut App) -> Point<Pixels> {
    let fallback = crate::style::visible_bounds(window).center();
    if has_active_modal(window, cx) {
        return fallback;
    }
    let Some(zones) = cx
        .try_global::<FocusZonesGlobal>()
        .and_then(|g| g.windows.get(&window.window_handle()))
    else {
        return fallback;
    };
    let non_empty = |slot: ZoneSlot| {
        zones.bounds[slot.index()]
            .filter(|b| b.size.width > px(0.) && b.size.height > px(0.))
            .map(|b| b.center())
    };
    resolve_slot(&zones.containers, window, cx)
        .and_then(non_empty)
        .or_else(|| non_empty(ZoneSlot::Content))
        .unwrap_or(fallback)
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
    slot_of(&window.focused(cx)?, containers, window)
}

fn slot_of(
    handle: &FocusHandle,
    containers: &[Option<FocusHandle>; 3],
    window: &Window,
) -> Option<ZoneSlot> {
    [ZoneSlot::Content, ZoneSlot::SubNav, ZoneSlot::Sidebar]
        .into_iter()
        .find(|slot| {
            containers[slot.index()]
                .as_ref()
                .is_some_and(|h| h.contains(handle, window))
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
        if slot_of(candidate, &zones.containers, window) == Some(slot) {
            window.focus(candidate, cx);
            return candidate.is_focused(window);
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

fn remember_focus(
    slot: ZoneSlot,
    zones: &WindowZones,
    vertical_x: Option<Pixels>,
    window: &Window,
    cx: &mut App,
) {
    if let Some(now) = window.focused(cx)
        && slot_of(&now, &zones.containers, window) == Some(slot)
    {
        let state = ensure_global(cx)
            .windows
            .entry(window.window_handle())
            .or_default();
        state.last_focused[slot.index()] = Some(now);
        state.last_slot = Some(slot);
        state.last_point[slot.index()] = window.focused_tab_bounds().map(|b| b.center());
        state.vertical_x = vertical_x;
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

/// Reveal after a real controller focus change and remember the position
/// after any inner or outer viewport has scrolled.
pub fn reveal_controller_focus(window: &mut Window, cx: &mut App) {
    if let Some(bounds) = window.reveal_focused_tab_stop()
        && cx.has_global::<FocusZonesGlobal>()
        && let Some(state) = ensure_global(cx).windows.get_mut(&window.window_handle())
        && let Some(slot) = state.last_slot
        && state.last_focused[slot.index()]
            .as_ref()
            .is_some_and(|last| last.is_focused(window))
    {
        state.last_point[slot.index()] = Some(bounds.center());
    }
    window.note_directional_focus(cx);
}

/// Navigate only the top painted modal. A missing stop during mount or dismissal
/// consumes the input without probing the underlying page by focusing it.
pub fn route_modal_direction(dir: Direction, window: &mut Window, cx: &mut App) {
    let Some(trap) = gpui_kit::base::active_focus_trap(window, cx) else {
        return;
    };
    let win = window.window_handle();
    let anchor = cx
        .try_global::<FocusZonesGlobal>()
        .and_then(|g| g.modal_anchor)
        .filter(|(w, generation, _)| *w == win && *generation == window.focus_generation())
        .map(|(_, _, x)| x);
    if let spatial::Step::Move(target, x) = spatial::modal(dir, anchor, &trap, window) {
        target.focus(window, cx);
        ensure_global(cx).modal_anchor = x.map(|x| (win, window.focus_generation(), x));
    }
}

/// Route an unhandled cardinal direction through the active window's focus
/// zones. Returns `false` when a modal dialog/sheet is open or no zones are
/// registered. Desktop modal routing is handled separately by the input bridge.
pub fn route_direction(dir: Direction, window: &mut Window, cx: &mut App) -> bool {
    route_direction_with_layout(dir, true, window, cx)
}

/// Set `use_layout` to false for windows with their own spatial navigation,
/// such as Big Screen, to preserve the original zone and Tab fallback.
pub fn route_direction_with_layout(
    dir: Direction,
    use_layout: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if has_active_modal(window, cx) {
        return false;
    }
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

    let current = resolve_slot(&zones.containers, window, cx);
    if use_layout && recovery::restore(current, &zones, window, cx) {
        return true;
    }
    let Some(current_slot) = current else {
        for preferred in [ZoneSlot::Content, ZoneSlot::SubNav, ZoneSlot::Sidebar] {
            if enter_zone(preferred, &zones, None, window, cx) {
                remember_focus(preferred, &zones, None, window, cx);
                return true;
            }
        }
        return true;
    };

    let vertical = matches!(dir, Direction::Up | Direction::Down);
    let step = if use_layout {
        spatial::step(dir, current_slot, &zones, window)
    } else {
        spatial::Step::Unmeasured
    };
    match step {
        spatial::Step::Move(target, anchor) => {
            target.focus(window, cx);
            remember_focus(current_slot, &zones, anchor, window, cx);
            return true;
        }
        spatial::Step::Edge if vertical => {
            // Never wrap a measured edge into another control on this row.
            return true;
        }
        spatial::Step::Unmeasured if vertical => {
            step_if(
                dir == Direction::Down,
                |w, cx| resolve_slot(&zones.containers, w, cx) == Some(current_slot),
                window,
                cx,
            );
            remember_focus(current_slot, &zones, None, window, cx);
            return true;
        }
        _ => {}
    }

    let previous = window.focused(cx);
    remember_focus(current_slot, &zones, None, window, cx);
    let mut slots = ZoneSlot::ORDERED;
    if dir == Direction::Left {
        slots.reverse();
    }
    for slot in slots.into_iter().skip_while(|s| *s != current_slot).skip(1) {
        if enter_zone(slot, &zones, previous.as_ref(), window, cx) {
            remember_focus(slot, &zones, None, window, cx);
            break;
        }
    }
    true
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
    use gpui_kit::{
        AppContext as _, Context, IntoElement, ParentElement as _, Render, TestAppContext, div,
    };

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

    #[gpui_kit::test]
    fn route_direction_does_not_escape_active_dialog_and_scroll_target_tracks_zones(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::component::{Root, WindowExt as _};
        use gpui_kit::{Bounds, point, px, size};

        cx.update(gpui_kit::init);
        let zones_view = std::rc::Rc::new(std::cell::RefCell::new(None));
        let holder = zones_view.clone();
        let window = cx.add_window(move |window, cx| {
            let v = cx.new(|cx| Zones::new(false, cx));
            *holder.borrow_mut() = Some(v.clone());
            Root::new(v, window, cx)
        });
        cx.run_until_parked();
        let v = zones_view.borrow().clone().expect("zones view");

        let sb_bounds = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(600.)));
        let ct_bounds = Bounds::new(point(px(200.), px(0.)), size(px(800.), px(600.)));

        cx.update_window(window.into(), |_, w, cx| {
            register_zone_bounds(ZoneSlot::Sidebar, sb_bounds, w, cx);
            register_zone_bounds(ZoneSlot::Content, ct_bounds, w, cx);
            let s0 = v.read(cx).items[0][0].clone();
            let c0 = v.read(cx).items[2][0].clone();
            s0.focus(w, cx);
            assert_eq!(scroll_target(w, cx), sb_bounds.center());
            c0.focus(w, cx);
            assert_eq!(scroll_target(w, cx), ct_bounds.center());

            // Open a modal dialog: route_direction must yield (false) so
            // focus stays inside the dialog instead of escaping to Content.
            let dlg_btn = cx.focus_handle().tab_stop(true);
            let dlg_btn_render = dlg_btn.clone();
            w.open_dialog(cx, move |d, _, _| {
                d.title("Modal")
                    .child(div().id("dlg-btn").track_focus(&dlg_btn_render).child("OK"))
            });
            assert!(has_active_modal(w, cx));
            dlg_btn.focus(w, cx);
            assert!(!route_direction(Direction::Left, w, cx));
            assert!(!route_direction(Direction::Down, w, cx));
            assert!(
                !v.read(cx).items[2][0].is_focused(w),
                "focus must not escape dialog back to Content"
            );
            assert_eq!(
                scroll_target(w, cx),
                crate::style::visible_bounds(w).center()
            );

            assert!(close_active_modal(w, cx));
            assert!(!has_active_modal(w, cx));
        })
        .unwrap();
    }
}

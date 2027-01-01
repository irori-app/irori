//! Deterministic 2D spatial gamepad navigation for `composition.version: 2`
//! freeform layouts (Desktop and 10-foot Big Screen).
//!
//! Resolves D-pad / analog stick `Up`/`Down`/`Left`/`Right` by:
//! 1. Checking explicit `focus_neighbors: { up, down, left, right }` overrides.
//! 2. Falling back to deterministic geometric adjacency over measured node
//!    bounding boxes (primary distance + perpendicular penalty, orthogonal
//!    overlap bonus, lexicographic ID tie-breaker).
//!
//! Never consumes `GamepadInput::Guide` or `GamepadInput::Menu`, preserving
//! 10-foot shell recovery (System menu, TrialBar, pack disable/reset).

use std::sync::Arc;

use irori_core::{GameId, GameInfo};
use irori_pack_scenes::v2::{
    CollectionQuery, CompiledNodeV2, FocusNeighbors, KindV2, PreparedV2, StateAction,
};
use irori_ui::gamepad::GamepadInput;
use irori_ui::models::UserData;

use super::V2RuntimeState;

/// Logical bounding rectangle of a focusable v2 node in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FocusRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl FocusRect {
    fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }
    fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }
    fn right(self) -> f32 {
        self.x + self.w
    }
    fn bottom(self) -> f32 {
        self.y + self.h
    }
}

/// Measured focusable v2 scene node entry.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FocusNodeEntry {
    pub id: String,
    pub kind: KindV2,
    pub rect: FocusRect,
    pub neighbors: Option<FocusNeighbors>,
}

/// Cardinal 2D navigation direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusDir {
    Up,
    Down,
    Left,
    Right,
}

impl FocusDir {
    pub(crate) fn from_gamepad(input: GamepadInput) -> Option<Self> {
        match input {
            GamepadInput::Up => Some(Self::Up),
            GamepadInput::Down => Some(Self::Down),
            GamepadInput::Left => Some(Self::Left),
            GamepadInput::Right => Some(Self::Right),
            _ => None,
        }
    }
}

/// Host side-effect requested by applying a gamepad input to a v2 scene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GamepadOutcome {
    Ignored,
    Consumed,
    Selected(Arc<GameInfo>),
    OpenGame(GameId),
    PlayGame(Arc<GameInfo>),
    OpenSearch,
    OpenAppearance,
}

struct FocusableMeta {
    id: String,
    kind: KindV2,
    neighbors: Option<FocusNeighbors>,
    action: Option<StateAction>,
    query: Option<CollectionQuery>,
}

/// Collect focusable node metadata in deterministic document traversal order.
fn collect_focusable_nodes(node: &CompiledNodeV2, out: &mut Vec<FocusableMeta>) {
    if node.node.kind.is_focusable() {
        out.push(FocusableMeta {
            id: node.node.id.clone(),
            kind: node.node.kind,
            neighbors: node.node.focus_neighbors.clone(),
            action: node.node.on_press.clone(),
            query: node.node.query.clone(),
        });
    }
    for child in &node.children {
        collect_focusable_nodes(child, out);
    }
}

/// Resolve the next focusable node ID in `dir` from `current_id`.
/// Honors explicit `focus_neighbors` first, then geometric adjacency.
pub(crate) fn resolve_2d_neighbor(
    entries: &[FocusNodeEntry],
    current_id: &str,
    dir: FocusDir,
) -> Option<String> {
    let cur = entries.iter().find(|e| e.id == current_id)?;
    if let Some(nb) = cur.neighbors.as_ref() {
        let explicit = match dir {
            FocusDir::Up => nb.up.as_deref(),
            FocusDir::Down => nb.down.as_deref(),
            FocusDir::Left => nb.left.as_deref(),
            FocusDir::Right => nb.right.as_deref(),
        };
        if let Some(target_id) = explicit
            && entries.iter().any(|e| e.id == target_id)
        {
            return Some(target_id.to_owned());
        }
    }

    const EPS: f32 = 1.0;
    let mut best: Option<(f32, &str)> = None;
    for cand in entries {
        if cand.id == current_id {
            continue;
        }
        let dx = cand.rect.cx() - cur.rect.cx();
        let dy = cand.rect.cy() - cur.rect.cy();
        let (primary, perp, overlaps_ortho) = match dir {
            FocusDir::Up => {
                if dy >= -EPS {
                    continue;
                }
                let ov = cand.rect.right() > cur.rect.x && cand.rect.x < cur.rect.right();
                (-dy, dx.abs(), ov)
            }
            FocusDir::Down => {
                if dy <= EPS {
                    continue;
                }
                let ov = cand.rect.right() > cur.rect.x && cand.rect.x < cur.rect.right();
                (dy, dx.abs(), ov)
            }
            FocusDir::Left => {
                if dx >= -EPS {
                    continue;
                }
                let ov = cand.rect.bottom() > cur.rect.y && cand.rect.y < cur.rect.bottom();
                (-dx, dy.abs(), ov)
            }
            FocusDir::Right => {
                if dx <= EPS {
                    continue;
                }
                let ov = cand.rect.bottom() > cur.rect.y && cand.rect.y < cur.rect.bottom();
                (dx, dy.abs(), ov)
            }
        };
        let ortho_weight = if overlaps_ortho { 0.8 } else { 2.5 };
        let score = primary + perp * ortho_weight;
        let is_better = match best {
            None => true,
            Some((best_score, best_id)) => {
                score < best_score - 0.01
                    || ((score - best_score).abs() <= 0.01 && cand.id.as_str() < best_id)
            }
        };
        if is_better {
            best = Some((score, cand.id.as_str()));
        }
    }
    best.map(|(_, id)| id.to_owned())
}

/// Apply one gamepad input to `V2RuntimeState` for a rendered v2 scene.
/// Never swallows `Guide` or `Menu` so the 10-foot shell always stays reachable.
pub(crate) fn apply_gamepad_input(
    state: &mut V2RuntimeState,
    prepared: &PreparedV2,
    games: &Arc<[Arc<GameInfo>]>,
    user: Option<&Arc<UserData>>,
    input: GamepadInput,
) -> GamepadOutcome {
    if matches!(
        input,
        GamepadInput::Guide | GamepadInput::Menu | GamepadInput::PrevPage | GamepadInput::NextPage
    ) {
        return GamepadOutcome::Ignored;
    }

    if state.drawer_open {
        return handle_drawer_input(state, games, input);
    }

    let mut order = Vec::new();
    collect_focusable_nodes(&prepared.root, &mut order);
    if !state.focus_nodes.is_empty() {
        order.retain(|m| state.focus_nodes.iter().any(|e| e.id == m.id));
    }
    if order.is_empty() {
        return GamepadOutcome::Ignored;
    }

    let cur_id = match state.focused_node.as_deref() {
        Some(id) if order.iter().any(|m| m.id == id) => id.to_owned(),
        _ => {
            let first = order.first().map(|m| m.id.clone()).unwrap_or_default();
            state.focused_node = Some(first.clone());
            first
        }
    };

    let Some(cur_pos) = order.iter().position(|m| m.id == cur_id) else {
        return GamepadOutcome::Ignored;
    };
    let Some(cur) = order.get(cur_pos) else {
        return GamepadOutcome::Ignored;
    };
    let cur_kind = cur.kind;
    let cur_neighbors = cur.neighbors.clone();
    let cur_action = cur.action.clone();
    let cur_query = cur.query.clone();

    if input == GamepadInput::Confirm {
        let active_slice = if matches!(
            cur_kind,
            KindV2::VirtualOrbit | KindV2::VirtualRail | KindV2::VirtualGrid | KindV2::VirtualList
        ) {
            state.cached_query(&cur_id, games, cur_query.as_ref(), user)
        } else {
            Arc::clone(games)
        };
        return activate_focused(
            state,
            prepared,
            &active_slice,
            cur_kind,
            cur_action.as_ref(),
        );
    }

    if let Some(dir) = FocusDir::from_gamepad(input) {
        // Inside horizontal carousels/rails, Left/Right steps the node's own
        // query slice (unbounded, zero 12-game cap).
        if matches!(cur_kind, KindV2::VirtualOrbit | KindV2::VirtualRail)
            && matches!(dir, FocusDir::Left | FocusDir::Right)
        {
            let slice = state.cached_query(&cur_id, games, cur_query.as_ref(), user);
            if !slice.is_empty() {
                let total = slice.len();
                state.focused_index = if dir == FocusDir::Left {
                    (state.focused_index + total - 1) % total
                } else {
                    (state.focused_index + 1) % total
                };
                if let Some(game) = slice.get(state.focused_index) {
                    state.selected_id = Some(game.id());
                    return GamepadOutcome::Selected(Arc::clone(game));
                }
                return GamepadOutcome::Consumed;
            }
        }

        // First try 2D spatial bounds (including explicit `focus_neighbors`).
        if let Some(next_id) = resolve_2d_neighbor(&state.focus_nodes, &cur_id, dir) {
            state.focused_node = Some(next_id);
            return GamepadOutcome::Consumed;
        }

        // Explicit `focus_neighbors` also works before first paint bounds arrive.
        if let Some(nb) = cur_neighbors.as_ref() {
            let explicit = match dir {
                FocusDir::Up => nb.up.as_deref(),
                FocusDir::Down => nb.down.as_deref(),
                FocusDir::Left => nb.left.as_deref(),
                FocusDir::Right => nb.right.as_deref(),
            };
            if let Some(target) = explicit
                && order.iter().any(|m| m.id == target)
            {
                state.focused_node = Some(target.to_owned());
                return GamepadOutcome::Consumed;
            }
        }

        // Linear fallback before first paint measures bounding boxes.
        let next_pos = match dir {
            FocusDir::Down | FocusDir::Right => (cur_pos + 1).min(order.len() - 1),
            FocusDir::Up | FocusDir::Left => cur_pos.saturating_sub(1),
        };
        if next_pos != cur_pos
            && let Some(next) = order.get(next_pos)
        {
            state.focused_node = Some(next.id.clone());
            return GamepadOutcome::Consumed;
        }
    }

    GamepadOutcome::Ignored
}

fn handle_drawer_input(
    state: &mut V2RuntimeState,
    games: &[Arc<GameInfo>],
    input: GamepadInput,
) -> GamepadOutcome {
    match input {
        GamepadInput::Back => {
            state.drawer_open = false;
            GamepadOutcome::Consumed
        }
        GamepadInput::Left | GamepadInput::Up if !games.is_empty() => {
            let total = games.len();
            state.focused_index = (state.focused_index + total - 1) % total;
            if let Some(g) = games.get(state.focused_index) {
                state.selected_id = Some(g.id());
                return GamepadOutcome::Selected(Arc::clone(g));
            }
            GamepadOutcome::Consumed
        }
        GamepadInput::Right | GamepadInput::Down if !games.is_empty() => {
            let total = games.len();
            state.focused_index = (state.focused_index + 1) % total;
            if let Some(g) = games.get(state.focused_index) {
                state.selected_id = Some(g.id());
                return GamepadOutcome::Selected(Arc::clone(g));
            }
            GamepadOutcome::Consumed
        }
        GamepadInput::Confirm => {
            if let Some(g) = games.get(state.focused_index).or_else(|| games.first()) {
                state.drawer_open = false;
                GamepadOutcome::OpenGame(g.id())
            } else {
                GamepadOutcome::Consumed
            }
        }
        _ => GamepadOutcome::Consumed,
    }
}

fn activate_focused(
    state: &mut V2RuntimeState,
    prepared: &PreparedV2,
    games: &[Arc<GameInfo>],
    kind: KindV2,
    action: Option<&StateAction>,
) -> GamepadOutcome {
    match kind {
        KindV2::VirtualOrbit | KindV2::VirtualRail | KindV2::VirtualGrid | KindV2::VirtualList => {
            if let Some(g) = games.get(state.focused_index).or_else(|| games.first()) {
                GamepadOutcome::OpenGame(g.id())
            } else {
                GamepadOutcome::Consumed
            }
        }
        KindV2::Actions => {
            if let Some(g) = games.get(state.focused_index).or_else(|| games.first()) {
                GamepadOutcome::PlayGame(Arc::clone(g))
            } else {
                GamepadOutcome::Consumed
            }
        }
        KindV2::SearchTrigger => GamepadOutcome::OpenSearch,
        KindV2::AllGamesTrigger => {
            state.drawer_open = !state.drawer_open;
            GamepadOutcome::Consumed
        }
        KindV2::Button => match action {
            Some(StateAction::OpenSearch) => GamepadOutcome::OpenSearch,
            Some(StateAction::OpenAppearance) => GamepadOutcome::OpenAppearance,
            Some(act) => {
                state.apply_action(prepared, act);
                GamepadOutcome::Consumed
            }
            None => GamepadOutcome::Consumed,
        },
        _ => GamepadOutcome::Consumed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;
    use irori_pack_scenes::surfaces::Template;
    use irori_pack_scenes::v2::CompositionV2;

    fn entry(
        id: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        nb: Option<FocusNeighbors>,
    ) -> FocusNodeEntry {
        FocusNodeEntry {
            id: id.to_owned(),
            kind: KindV2::Button,
            rect: FocusRect { x, y, w, h },
            neighbors: nb,
        }
    }

    fn fake_game(i: usize) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            runner: Some(Runner::Steam),
            app_name: format!("bp-{i}"),
            title: format!("BP Game {i:03}"),
            sort_title: format!("bp game {i:03}"),
            ..GameInfo::default()
        })
    }

    #[test]
    fn geometric_2d_adjacency_resolves_all_four_directions() {
        let entries = vec![
            entry("top_left", 0.0, 0.0, 100.0, 40.0, None),
            entry("top_right", 200.0, 0.0, 100.0, 40.0, None),
            entry("bottom_left", 0.0, 120.0, 100.0, 40.0, None),
            entry("bottom_right", 200.0, 120.0, 100.0, 40.0, None),
        ];
        assert_eq!(
            resolve_2d_neighbor(&entries, "top_left", FocusDir::Right).as_deref(),
            Some("top_right")
        );
        assert_eq!(
            resolve_2d_neighbor(&entries, "top_left", FocusDir::Down).as_deref(),
            Some("bottom_left")
        );
        assert_eq!(
            resolve_2d_neighbor(&entries, "bottom_right", FocusDir::Up).as_deref(),
            Some("top_right")
        );
        assert_eq!(
            resolve_2d_neighbor(&entries, "bottom_right", FocusDir::Left).as_deref(),
            Some("bottom_left")
        );
        assert_eq!(
            resolve_2d_neighbor(&entries, "top_left", FocusDir::Up),
            None
        );
    }

    #[test]
    fn explicit_focus_neighbors_override_geometric_adjacency() {
        let entries = vec![
            entry(
                "orbit",
                0.0,
                200.0,
                600.0,
                160.0,
                Some(FocusNeighbors {
                    up: Some("all_games".into()),
                    ..Default::default()
                }),
            ),
            entry("closer_mid", 250.0, 120.0, 100.0, 40.0, None),
            entry("all_games", 500.0, 10.0, 120.0, 40.0, None),
        ];
        assert_eq!(
            resolve_2d_neighbor(&entries, "orbit", FocusDir::Up).as_deref(),
            Some("all_games")
        );
    }

    #[test]
    fn gamepad_orbit_wraps_unbounded_games_and_never_swallows_guide_or_menu() {
        let raw = r##"{
            "version": 2,
            "root": {
                "id": "root",
                "kind": "column",
                "children": [
                    {
                        "id": "all-btn",
                        "kind": "all_games_trigger",
                        "focus_neighbors": { "down": "orbit" }
                    },
                    {
                        "id": "orbit",
                        "kind": "virtual_orbit",
                        "focus_neighbors": { "up": "all-btn" }
                    }
                ]
            }
        }"##;
        let comp: CompositionV2 = serde_json::from_str(raw).unwrap();
        let prepared = comp.compile(Template::Home).unwrap();
        let games: Arc<[Arc<GameInfo>]> = (0..150).map(fake_game).collect();
        let mut state = V2RuntimeState::new(&prepared);

        // Guide and Menu are ALWAYS ignored so the Big Screen shell stays reachable.
        assert_eq!(
            apply_gamepad_input(&mut state, &prepared, &games, None, GamepadInput::Guide),
            GamepadOutcome::Ignored
        );
        assert_eq!(
            apply_gamepad_input(&mut state, &prepared, &games, None, GamepadInput::Menu),
            GamepadOutcome::Ignored
        );

        // First focusable is `all-btn`; Down moves to `orbit` via `focus_neighbors`.
        assert_eq!(
            apply_gamepad_input(&mut state, &prepared, &games, None, GamepadInput::Down),
            GamepadOutcome::Consumed
        );
        assert_eq!(state.focused_node.as_deref(), Some("orbit"));

        // Left wraps from 0 -> 149 over all 150 games (no 12-game cap).
        let out = apply_gamepad_input(&mut state, &prepared, &games, None, GamepadInput::Left);
        assert_eq!(state.focused_index, 149);
        assert!(matches!(out, GamepadOutcome::Selected(g) if g.app_name == "bp-149"));

        // Up moves back to `all-btn`, Confirm opens All games drawer, Back closes it.
        assert_eq!(
            apply_gamepad_input(&mut state, &prepared, &games, None, GamepadInput::Up),
            GamepadOutcome::Consumed
        );
        assert_eq!(state.focused_node.as_deref(), Some("all-btn"));
        assert_eq!(
            apply_gamepad_input(&mut state, &prepared, &games, None, GamepadInput::Confirm),
            GamepadOutcome::Consumed
        );
        assert!(state.drawer_open);
        assert_eq!(
            apply_gamepad_input(&mut state, &prepared, &games, None, GamepadInput::Back),
            GamepadOutcome::Consumed
        );
        assert!(!state.drawer_open);
    }

    #[test]
    fn gamepad_steps_filtered_query_slice_and_prunes_hidden_focus_nodes() {
        let raw = r##"{
            "version": 2,
            "root": {
                "id": "root",
                "kind": "column",
                "children": [
                    {
                        "id": "installed-rail",
                        "kind": "virtual_rail",
                        "query": { "source": "installed" }
                    },
                    {
                        "id": "hidden-btn",
                        "kind": "button"
                    }
                ]
            }
        }"##;
        let comp: CompositionV2 = serde_json::from_str(raw).unwrap();
        let prepared = comp.compile(Template::Home).unwrap();
        let games: Arc<[Arc<GameInfo>]> = (0..6)
            .map(|i| {
                let mut g = (*fake_game(i)).clone();
                g.is_installed = i % 2 == 1;
                Arc::new(g)
            })
            .collect();
        let mut state = V2RuntimeState::new(&prepared);
        state.record_focus_node(entry("installed-rail", 0.0, 0.0, 600.0, 120.0, None));
        state.record_focus_node(entry("hidden-btn", 0.0, 140.0, 120.0, 40.0, None));
        state.focused_node = Some("hidden-btn".into());

        // Pruning hidden nodes clears stale rect and focus on hidden-btn.
        state.prune_focus_nodes(&["installed-rail".to_owned()]);
        assert_eq!(state.focus_nodes.len(), 1);
        assert_eq!(state.focused_node, None);

        // Right steps only the 3 installed games (bp-1, bp-3, bp-5), starting from index 0 -> 1 (bp-3).
        let out = apply_gamepad_input(&mut state, &prepared, &games, None, GamepadInput::Right);
        assert_eq!(state.focused_node.as_deref(), Some("installed-rail"));
        assert!(matches!(out, GamepadOutcome::Selected(g) if g.app_name == "bp-3"));
    }
}

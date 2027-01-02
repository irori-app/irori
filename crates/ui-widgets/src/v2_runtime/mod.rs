//! Freeform `composition.version: 2` GPUI/Taffy runtime renderer and headless
//! query/state engine shared by Desktop (`feature-library`, `feature-game`)
//! and Big Screen (`ui-bigpicture`, `feature-bigpicture`).

mod collections;
mod focus_2d;
mod leaves;
mod render;

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use irori_core::{GameId, GameInfo};
use irori_pack_scenes::v2::{
    CollectionQuery, CompiledNodeV2, EvalContext, GameBinding, KindV2, PreparedV2, SceneState,
    StateAction, VariantFacts,
};
use irori_ui::models::UserData;

pub use irori_ui::hooks::v2_scene::V2SceneInput;
pub use render::{render_scene, set_ext_data};

/// Resolved visual properties for a v2 node after matching `VariantRule`s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedVariantStyle {
    pub visible: bool,
    pub opacity: f32,
    pub scale: f32,
    pub blur_rem: f32,
}

impl Default for ResolvedVariantStyle {
    fn default() -> Self {
        Self {
            visible: true,
            opacity: 1.0,
            scale: 1.0,
            blur_rem: 0.0,
        }
    }
}

struct QueryCacheEntry {
    games: Weak<[Arc<GameInfo>]>,
    user: Option<Weak<UserData>>,
    slice: Arc<[Arc<GameInfo>]>,
}

/// Per-scene interactive state held in `Window::use_keyed_state`.
pub(crate) struct V2RuntimeState {
    pub scene_state: SceneState,
    pub drawer_open: bool,
    pub focused_index: usize,
    pub rail_offsets: BTreeMap<String, usize>,
    pub selected_id: Option<GameId>,
    pub focused_node: Option<String>,
    pub focus_nodes: Vec<focus_2d::FocusNodeEntry>,
    pub last_gamepad_seq: u64,
    query_cache: BTreeMap<String, QueryCacheEntry>,
}

impl V2RuntimeState {
    pub fn new(prepared: &PreparedV2) -> Self {
        Self {
            scene_state: SceneState::from_decls(&prepared.state),
            drawer_open: false,
            focused_index: 0,
            rail_offsets: BTreeMap::new(),
            selected_id: None,
            focused_node: None,
            focus_nodes: Vec::new(),
            last_gamepad_seq: 0,
            query_cache: BTreeMap::new(),
        }
    }

    pub fn record_focus_node(&mut self, entry: focus_2d::FocusNodeEntry) {
        if let Some(existing) = self.focus_nodes.iter_mut().find(|e| e.id == entry.id) {
            *existing = entry;
        } else if self.focus_nodes.len() < 256 {
            self.focus_nodes.push(entry);
        }
    }

    /// Evict measured focus bounds for nodes hidden by `when` / `variants`
    /// predicates so 2D gamepad navigation never targets invisible nodes.
    pub fn prune_focus_nodes(&mut self, visible_ids: &[String]) {
        self.focus_nodes
            .retain(|entry| visible_ids.iter().any(|id| id == &entry.id));
        if let Some(focused) = self.focused_node.as_deref()
            && !visible_ids.iter().any(|id| id == focused)
        {
            self.focused_node = None;
        }
    }

    /// Apply a native `StateAction` to local `scene.state` or drawer toggle.
    /// Returns `true` when state changed and the view should re-render.
    pub fn apply_action(&mut self, prepared: &PreparedV2, action: &StateAction) -> bool {
        match action {
            StateAction::ToggleAllGames => {
                self.drawer_open = !self.drawer_open;
                true
            }
            StateAction::SetState { .. } | StateAction::ToggleState { .. } => {
                self.scene_state.apply(&prepared.state, action)
            }
            StateAction::OpenSearch | StateAction::OpenAppearance => false,
        }
    }

    /// Resolve a `CollectionQuery` with ABA-safe `Weak` identity memoization
    /// so scrolling or 240 Hz interaction never re-filters/re-sorts the library
    /// on every frame and allocator address reuse cannot serve stale slices.
    pub fn cached_query(
        &mut self,
        node_id: &str,
        games: &Arc<[Arc<GameInfo>]>,
        query: Option<&CollectionQuery>,
        user: Option<&Arc<UserData>>,
    ) -> Arc<[Arc<GameInfo>]> {
        if query.is_none()
            || query.is_some_and(|q| {
                q.source
                    .as_deref()
                    .is_none_or(|s| s == "filtered_library" || s == "all_games")
                    && q.sort.is_none()
                    && q.filter_tag.is_none()
                    && q.filter_platform.is_none()
                    && q.filter_collection.is_none()
            })
        {
            return Arc::clone(games);
        }
        let games_weak = Arc::downgrade(games);
        let user_weak = user.map(Arc::downgrade);
        if let Some(entry) = self.query_cache.get(node_id)
            && entry.games.strong_count() > 0
            && entry.games.ptr_eq(&games_weak)
            && match (&entry.user, &user_weak) {
                (None, None) => true,
                (Some(a), Some(b)) => a.strong_count() > 0 && a.ptr_eq(b),
                _ => false,
            }
        {
            return Arc::clone(&entry.slice);
        }
        let filtered: Arc<[Arc<GameInfo>]> =
            query_games(games, query, user.map(Arc::as_ref)).into();
        if self.query_cache.len() >= 16 {
            self.query_cache.clear();
        }
        self.query_cache.insert(
            node_id.to_owned(),
            QueryCacheEntry {
                games: games_weak,
                user: user_weak,
                slice: Arc::clone(&filtered),
            },
        );
        filtered
    }
}

/// Filter and sort games according to a `CollectionQuery` with ZERO artificial
/// 12-game cap.
pub(crate) fn query_games(
    games: &[Arc<GameInfo>],
    query: Option<&CollectionQuery>,
    user: Option<&UserData>,
) -> Vec<Arc<GameInfo>> {
    let Some(q) = query else {
        return games.to_vec();
    };
    let mut out: Vec<Arc<GameInfo>> = games
        .iter()
        .filter(|g| matches_query(g, q, user))
        .cloned()
        .collect();

    if let Some(sort) = q.sort.as_deref() {
        match sort {
            "title" => out.sort_by(|a, b| a.sort_title.cmp(&b.sort_title)),
            "playtime_desc" => out.sort_by(|a, b| {
                let pa = playtime_mins(a, user);
                let pb = playtime_mins(b, user);
                pb.cmp(&pa).then_with(|| a.sort_title.cmp(&b.sort_title))
            }),
            "recent_then_title" => out.sort_by(|a, b| {
                let la = last_played(a, user);
                let lb = last_played(b, user);
                lb.cmp(&la).then_with(|| a.sort_title.cmp(&b.sort_title))
            }),
            "release_year_desc" => out.sort_by(|a, b| {
                release_year(b)
                    .cmp(&release_year(a))
                    .then_with(|| a.sort_title.cmp(&b.sort_title))
            }),
            "critic_score_desc" => out.sort_by(|a, b| {
                b.rating
                    .cmp(&a.rating)
                    .then_with(|| a.sort_title.cmp(&b.sort_title))
            }),
            _ => {}
        }
    }
    out
}

fn matches_query(game: &GameInfo, q: &CollectionQuery, user: Option<&UserData>) -> bool {
    let key = game.id().key();
    if let Some(src) = q.source.as_deref() {
        let ok = match src {
            "installed" => game.is_installed,
            "favourites" => user.is_some_and(|u| u.favourites.contains(&key)),
            "recent" | "continue_playing" => last_played(game, user).is_some(),
            _ => true,
        };
        if !ok {
            return false;
        }
    }
    if let Some(tag) = q.filter_tag.as_deref()
        && !game.genres.iter().any(|g| g.eq_ignore_ascii_case(tag))
    {
        return false;
    }
    if let Some(platform) = q.filter_platform.as_deref() {
        let runner_name = game.runner.as_ref().map_or("", |r| r.id());
        if !runner_name.eq_ignore_ascii_case(platform) {
            return false;
        }
    }
    if let Some(col) = q.filter_collection.as_deref()
        && !user.is_some_and(|u| {
            u.categories
                .iter()
                .any(|(name, games)| name.eq_ignore_ascii_case(col) && games.contains(&key))
        })
    {
        return false;
    }
    true
}

fn playtime_mins(game: &GameInfo, user: Option<&UserData>) -> u64 {
    let key = game.id().key();
    user.and_then(|u| u.playtime.get(&key))
        .map_or(0, |p| p.total_minutes)
}

fn last_played<'a>(game: &GameInfo, user: Option<&'a UserData>) -> Option<&'a str> {
    let key = game.id().key();
    user.and_then(|u| u.playtime.get(&key))
        .and_then(|p| p.last_played.as_deref())
}

fn release_year(game: &GameInfo) -> Option<i32> {
    let raw = game.release_date.as_deref()?.trim();
    raw.get(..4)?.parse::<i32>().ok()
}

/// Resolve the focused game for a v2 scene: interactive scene selection
/// (`selected_id`) takes priority while still present in `games`, falling back
/// to the host's initial `host_selected` (e.g. single-game `desktop.game`),
/// then `focused_index`, then the first game.
pub(crate) fn resolve_focused_game(
    selected_id: Option<&GameId>,
    host_selected: Option<&Arc<GameInfo>>,
    games: &[Arc<GameInfo>],
    focused_index: usize,
) -> Option<Arc<GameInfo>> {
    selected_id
        .and_then(|id| games.iter().find(|g| g.id() == *id).cloned())
        .or_else(|| host_selected.cloned())
        .or_else(|| games.get(focused_index).cloned())
        .or_else(|| games.first().cloned())
}

/// Compute the O(`visible`) indices around `focused` over an arbitrarily large
/// library slice, ordered left-to-right (`-half..=+half`) so the focused card
/// (`step == 0`) sits in the visual center of the horizontal strip.
pub(crate) fn orbit_window(total: usize, focused: usize, visible: u8) -> Vec<(usize, i32)> {
    if total == 0 {
        return Vec::new();
    }
    let count = total.min(usize::from(visible).max(1));
    let half = (count as i32 - 1) / 2;
    let center = focused % total;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let step = i as i32 - half;
        let idx = (center as i32 + step).rem_euclid(total as i32) as usize;
        out.push((idx, step));
    }
    out
}

/// True when the scene directly embeds a full-library `VirtualGrid` or
/// `VirtualList`. When false, the desktop shell renders a protected escape bar
/// (`All games`, `Search`, `Appearance`) so a theme can never trap the user.
pub(crate) fn scene_exposes_full_collection(root: &CompiledNodeV2) -> bool {
    if matches!(root.node.kind, KindV2::VirtualGrid | KindV2::VirtualList) {
        return true;
    }
    root.children.iter().any(scene_exposes_full_collection)
}

/// Evaluate node `when` expression and all matching `CompiledVariant` overrides.
pub(crate) fn evaluate_node_style(
    node: &CompiledNodeV2,
    facts: VariantFacts,
    ctx: &EvalContext<'_>,
) -> ResolvedVariantStyle {
    let mut style = ResolvedVariantStyle {
        visible: node.when_expr.as_ref().is_none_or(|e| e.eval_bool(ctx)),
        opacity: 1.0,
        scale: 1.0,
        blur_rem: node.node.blur_rem.unwrap_or(0.0),
    };
    if !style.visible {
        return style;
    }
    for v in &node.variants {
        if v.matches(facts, ctx) {
            if let Some(vis) = v.rule.visible {
                style.visible = vis;
            }
            if let Some(op) = v.rule.opacity {
                style.opacity = op.clamp(0.0, 1.0);
            }
            if let Some(sc) = v.rule.scale {
                style.scale = sc.clamp(0.5, 2.0);
            }
            if let Some(blur) = v.rule.blur_rem {
                style.blur_rem = blur.clamp(0.0, 8.0);
            }
        }
    }
    style
}

/// Build a typed `GameBinding` snapshot from a `GameInfo` + `UserData`.
pub(crate) fn build_game_binding<'a>(
    game: &'a GameInfo,
    user: Option<&UserData>,
    running: bool,
    achievements_pct: Option<u8>,
) -> GameBinding<'a> {
    let key = game.id().key();
    let playtime_mins = user
        .and_then(|u| u.playtime.get(&key))
        .map_or(0, |p| p.total_minutes);
    let last_played_days = last_played(game, user)
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| {
            let secs = (chrono::Utc::now().timestamp() - dt.timestamp()).max(0);
            (secs / 86_400) as u32
        });
    let runner = game.runner.as_ref().map_or("", |r| r.id());
    GameBinding {
        title: &game.title,
        sort_title: &game.sort_title,
        runner,
        platform: runner,
        developer: game.developer.as_deref().unwrap_or(""),
        publisher: game.publisher.as_deref().unwrap_or(""),
        release_year: release_year(game),
        genres: &game.genres,
        tags: &game.genres,
        playtime_mins,
        last_played_days,
        is_installed: game.is_installed,
        is_favourite: user.is_some_and(|u| u.favourites.contains(&key)),
        is_running: running,
        critic_score: game.rating,
        achievements_pct,
        has_cover: game.art_cover.is_some() || game.art_square.is_some(),
        has_hero: game.art_background.is_some() || game.art_wide.is_some(),
        has_logo: game.art_logo.as_deref().is_some_and(|s| !s.is_empty()),
        has_icon: game.art_icon.is_some() || game.program_icon.is_some(),
        has_video: user
            .and_then(|u| u.overrides.get(&key))
            .and_then(|o| o.preview_video.as_deref())
            .is_some_and(|s| !s.trim().is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;
    use irori_pack_scenes::v2::{CompositionV2, StateValue};

    fn fake_game(i: usize, installed: bool, rating: Option<u8>) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            runner: Some(Runner::Steam),
            app_name: format!("app-{i}"),
            title: format!("Game {i:03}"),
            sort_title: format!("game {i:03}"),
            is_installed: installed,
            rating,
            genres: if i.is_multiple_of(2) {
                vec!["RPG".to_owned()]
            } else {
                vec!["Action".to_owned()]
            },
            ..GameInfo::default()
        })
    }

    #[test]
    fn query_games_has_no_twelve_game_cap() {
        let games: Vec<Arc<GameInfo>> = (0..120)
            .map(|i| fake_game(i, i % 3 == 0, Some((i % 100) as u8)))
            .collect();
        let all = query_games(&games, None, None);
        assert_eq!(all.len(), 120);

        let q = CollectionQuery {
            source: Some("installed".into()),
            sort: Some("critic_score_desc".into()),
            ..Default::default()
        };
        let installed = query_games(&games, Some(&q), None);
        assert_eq!(installed.len(), 40);
        assert!(
            installed.first().and_then(|g| g.rating) >= installed.last().and_then(|g| g.rating)
        );
    }

    #[test]
    fn orbit_window_renders_only_visible_slice_with_focused_card_centered() {
        let win = orbit_window(500, 0, 9);
        assert_eq!(win.len(), 9);
        // Visual left-to-right order keeps focused card (index 0, step 0) in the middle.
        assert_eq!(win.get(4), Some(&(0, 0)));
        assert_eq!(win.first(), Some(&(496, -4)));
        assert_eq!(win.last(), Some(&(4, 4)));
        // Wrap-around left and right neighbors flank the center cleanly.
        assert_eq!(win.get(3), Some(&(499, -1)));
        assert_eq!(win.get(5), Some(&(1, 1)));
    }

    #[test]
    fn interactive_selection_overrides_host_fallback_and_resets_when_removed() {
        let games: Vec<Arc<GameInfo>> = (0..5).map(|i| fake_game(i, true, None)).collect();
        let host_first = Some(Arc::clone(&games[0]));

        // Before any user interaction, host_selected wins.
        let initial = resolve_focused_game(None, host_first.as_ref(), &games, 0).unwrap();
        assert_eq!(initial.app_name, "app-0");

        // Interactive orbit/rail selection overrides host_first.
        let picked_id = games[3].id();
        let interactive =
            resolve_focused_game(Some(&picked_id), host_first.as_ref(), &games, 3).unwrap();
        assert_eq!(interactive.app_name, "app-3");

        // Navigating to a single-game page where old selected_id is absent falls back cleanly.
        let single_game = vec![Arc::clone(&games[4])];
        let fallback =
            resolve_focused_game(Some(&picked_id), Some(&games[4]), &single_game, 3).unwrap();
        assert_eq!(fallback.app_name, "app-4");
    }

    #[test]
    fn cached_query_invalidates_when_games_or_user_arc_is_replaced() {
        let comp: CompositionV2 =
            serde_json::from_str(r##"{"version":2,"root":{"id":"r","kind":"virtual_orbit"}}"##)
                .unwrap();
        let prepared = comp
            .compile(irori_pack_scenes::surfaces::Template::Library)
            .unwrap();
        let mut rt = V2RuntimeState::new(&prepared);
        let q = CollectionQuery {
            source: Some("installed".into()),
            ..Default::default()
        };

        let games1: Arc<[Arc<GameInfo>]> =
            vec![fake_game(0, true, None), fake_game(1, false, None)].into();
        let s1 = rt.cached_query("orbit", &games1, Some(&q), None);
        assert_eq!(s1.len(), 1);
        let s1_again = rt.cached_query("orbit", &games1, Some(&q), None);
        assert!(Arc::ptr_eq(&s1, &s1_again));

        // Dropping games1 and creating a fresh Arc invalidates cleanly (no pointer ABA).
        drop(games1);
        let games2: Arc<[Arc<GameInfo>]> =
            vec![fake_game(0, true, None), fake_game(1, true, None)].into();
        let s2 = rt.cached_query("orbit", &games2, Some(&q), None);
        assert_eq!(s2.len(), 2);
    }

    #[test]
    fn resolve_artwork_url_honors_prefixed_slots_and_fallback() {
        let mut g = (*fake_game(0, true, None)).clone();
        g.art_cover = Some("https://cdn.example/cover.png".into());
        g.art_background = Some("https://cdn.example/hero.png".into());
        g.art_logo = Some("https://cdn.example/logo.png".into());

        assert_eq!(
            leaves::resolve_artwork_url(&g, Some("game.cover"), Some("game.hero")),
            Some("https://cdn.example/cover.png")
        );
        assert_eq!(
            leaves::resolve_artwork_url(&g, Some("game.logo"), Some("game.cover")),
            Some("https://cdn.example/logo.png")
        );

        g.art_background = None;
        assert_eq!(
            leaves::resolve_artwork_url(&g, Some("game.hero"), Some("game.cover")),
            Some("https://cdn.example/cover.png")
        );
    }

    #[test]
    fn scene_state_actions_and_escape_hatch_detection() {
        let raw = r##"{
            "version": 2,
            "state": {
                "hud_mode": { "type": "enum", "default": "full", "variants": ["full", "minimal"] }
            },
            "root": {
                "id": "root",
                "kind": "stack",
                "layers": [
                    { "id": "hero", "kind": "artwork", "z_index": 0 },
                    {
                        "id": "orbit",
                        "kind": "virtual_orbit",
                        "z_index": 1,
                        "when": "state.hud_mode == 'full'"
                    }
                ]
            }
        }"##;
        let comp: CompositionV2 = serde_json::from_str(raw).unwrap();
        let prepared = comp
            .compile(irori_pack_scenes::surfaces::Template::Library)
            .unwrap();
        assert!(!scene_exposes_full_collection(&prepared.root));

        let mut rt = V2RuntimeState::new(&prepared);
        assert_eq!(
            rt.scene_state.get("hud_mode"),
            Some(&StateValue::Enum("full".into()))
        );
        assert!(rt.apply_action(
            &prepared,
            &StateAction::ToggleState {
                key: "hud_mode".into()
            }
        ));
        assert_eq!(
            rt.scene_state.get("hud_mode"),
            Some(&StateValue::Enum("minimal".into()))
        );

        let ctx = EvalContext {
            state: Some(&rt.scene_state),
            ..Default::default()
        };
        let orbit_node = prepared
            .root
            .children
            .iter()
            .find(|c| c.node.id == "orbit")
            .unwrap();
        let style = evaluate_node_style(orbit_node, VariantFacts::default(), &ctx);
        assert!(!style.visible);

        assert!(!rt.drawer_open);
        assert!(rt.apply_action(&prepared, &StateAction::ToggleAllGames));
        assert!(rt.drawer_open);
    }
}

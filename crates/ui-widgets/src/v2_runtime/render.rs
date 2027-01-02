//! Core container and tree-walk renderer for `composition.version: 2` scenes.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Div, Entity, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, relative, rems,
};
use irori_core::GameInfo;
use irori_pack_scenes::v2::{
    Anchor, CompiledNodeV2, EvalContext, ExtDataMap, GridTrack, Inset, KindV2, LibraryBinding,
    MAX_WALK_STEPS_V2, NodeV2, PointerEvents, SessionBinding, StateAction, VariantFacts,
};
use irori_ui::i18n::t;

use super::collections::{render_collection_surface, render_virtual_orbit, render_virtual_rail};
use super::focus_2d::{FocusNodeEntry, FocusRect, GamepadOutcome, apply_gamepad_input};
use super::leaves::{
    render_actions, render_all_games_drawer, render_artwork, render_button, render_extension_slot,
    render_logo, render_metadata, render_progress, render_protected_escape_bar,
    render_shell_trigger, render_title,
};
use super::{
    V2RuntimeState, V2SceneInput, build_game_binding, evaluate_node_style, resolve_focused_game,
    scene_exposes_full_collection,
};

#[derive(Default)]
pub(crate) struct ExtDataGlobal(pub Arc<ExtDataMap>);
impl gpui_kit::Global for ExtDataGlobal {}

/// Update the live extension published-data snapshot consumed by v2 `ext.<id>.<key>` bindings.
pub fn set_ext_data(data: Arc<ExtDataMap>, cx: &mut App) {
    cx.set_global(ExtDataGlobal(data));
}

pub(super) struct RenderCtx<'a> {
    pub(super) input: &'a V2SceneInput,
    pub(super) state: &'a Entity<V2RuntimeState>,
    pub(super) focused_game: Option<&'a Arc<GameInfo>>,
    pub(super) user_data: Option<&'a Arc<irori_ui::models::UserData>>,
    pub(super) eval_ctx: &'a EvalContext<'a>,
    pub(super) base_facts: VariantFacts,
    pub(super) steps: usize,
    pub(super) visible_focus_ids: Vec<String>,
}

/// Render a pre-compiled `composition.version: 2` scene into GPUI.
pub fn render_scene(input: V2SceneInput, window: &mut Window, cx: &mut App) -> AnyElement {
    let pack_rev = irori_ui::pack_theme::active_pack_revision(cx);
    let key = SharedString::from(format!("v2-scene-{}-{pack_rev}", input.scene_id));
    let prepared_init = Arc::clone(&input.prepared);
    let state = window.use_keyed_state(key, cx, move |_, _| V2RuntimeState::new(&prepared_init));

    let pre_user_data = cx
        .try_global::<irori_ui::Models>()
        .map(|m| Arc::clone(&m.library.read(cx).user));
    if let Some((seq, gp_input)) = input.pending_gamepad
        && state.read(cx).last_gamepad_seq != seq
    {
        let outcome = state.update(cx, |s, _| {
            s.last_gamepad_seq = seq;
            apply_gamepad_input(
                s,
                &input.prepared,
                &input.games,
                pre_user_data.as_ref(),
                gp_input,
            )
        });
        dispatch_gamepad_outcome(outcome, &input, window, cx);
    }

    let vis = irori_ui::style::visible_size(window);
    let rem = f32::from(window.rem_size()).max(1.0);
    let usable_rem = f32::from(vis.width) / rem;
    let height_rem = (f32::from(vis.height) / rem).max(1.0);
    let aspect = usable_rem / height_rem;

    let (focused_game, scene_state_snap, drawer_open) = {
        let s = state.read(cx);
        let picked = resolve_focused_game(
            s.selected_id.as_ref(),
            input.selected.as_ref(),
            &input.games,
            s.focused_index,
        );
        (picked, s.scene_state.clone(), s.drawer_open)
    };

    let (user_data, total_count, installed_count, active_downloads, running, clock_hm) =
        collect_host_facts(focused_game.as_ref(), cx);

    let game_binding = focused_game
        .as_ref()
        .map(|g| build_game_binding(g, user_data.as_deref(), running, None));

    let ext_data = cx.try_global::<ExtDataGlobal>().map(|g| Arc::clone(&g.0));
    let eval_ctx = EvalContext {
        game: game_binding.as_ref(),
        library: LibraryBinding {
            total_count,
            filtered_count: input.games.len(),
            installed_count,
            active_filter: input.active_filter.as_ref(),
        },
        session: SessionBinding {
            clock_hm: &clock_hm,
            active_downloads,
            controller_connected: input.input_mode == irori_pack_scenes::v2::InputMode::Gamepad,
        },
        options: input.options.as_deref(),
        state: Some(&scene_state_snap),
        ext_data: ext_data.as_deref(),
    };

    let base_facts = VariantFacts {
        focused: false,
        hovered: false,
        selected: focused_game.is_some(),
        running,
        installed: focused_game.as_ref().is_some_and(|g| g.is_installed),
        usable_rem,
        aspect,
        input_mode: Some(input.input_mode),
    };

    let mut ctx = RenderCtx {
        input: &input,
        state: &state,
        focused_game: focused_game.as_ref(),
        user_data: user_data.as_ref(),
        eval_ctx: &eval_ctx,
        base_facts,
        steps: 0,
        visible_focus_ids: Vec::new(),
    };

    let root_el = render_node(&input.prepared.root, &mut ctx, window, cx);
    let visible_focus_ids = ctx.visible_focus_ids;
    state.update(cx, |s, _| s.prune_focus_nodes(&visible_focus_ids));
    let needs_escape_bar =
        !input.is_big_screen && !scene_exposes_full_collection(&input.prepared.root);

    let mut shell = div()
        .relative()
        .flex_1()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .child(root_el);

    if needs_escape_bar {
        shell = shell.child(render_protected_escape_bar(&input, &state, cx));
    }
    if drawer_open {
        shell = shell.child(render_all_games_drawer(&input, &state, window, cx));
    }
    shell.into_any_element()
}

fn collect_host_facts(
    focused: Option<&Arc<GameInfo>>,
    cx: &App,
) -> (
    Option<Arc<irori_ui::models::UserData>>,
    usize,
    usize,
    usize,
    bool,
    String,
) {
    let clock_hm = chrono::Local::now().format("%H:%M").to_string();
    let Some(models) = cx.try_global::<irori_ui::Models>() else {
        return (None, 0, 0, 0, false, clock_hm);
    };
    let lib = models.library.read(cx);
    let total = lib.snapshot.games.len();
    let installed = lib.snapshot.games.iter().filter(|g| g.is_installed).count();
    let user = Some(Arc::clone(&lib.user));
    let active_downloads = models.downloads.read(cx).queue.active.len();
    let running = focused.is_some_and(|g| {
        models
            .statuses
            .read(cx)
            .kind(&g.id())
            .is_some_and(|k| k == irori_core::StatusKind::Playing)
    });
    (user, total, installed, active_downloads, running, clock_hm)
}

fn render_node(
    compiled: &CompiledNodeV2,
    ctx: &mut RenderCtx<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    ctx.steps += 1;
    if ctx.steps > MAX_WALK_STEPS_V2 {
        return div().into_any_element();
    }
    let focused_this = ctx
        .state
        .read(cx)
        .focused_node
        .as_deref()
        .is_some_and(|id| id == compiled.node.id);
    let facts = VariantFacts {
        focused: focused_this,
        ..ctx.base_facts
    };
    let style = evaluate_node_style(compiled, facts, ctx.eval_ctx);
    if !style.visible {
        return div().into_any_element();
    }

    let node = &compiled.node;
    let el: Div = match node.kind {
        KindV2::Row => {
            let mut row = h_flex().min_w_0().min_h_0();
            for child in &compiled.children {
                row = row.child(render_node(child, ctx, window, cx));
            }
            row
        }
        KindV2::Column => {
            let mut col = v_flex().min_w_0().min_h_0();
            for child in &compiled.children {
                col = col.child(render_node(child, ctx, window, cx));
            }
            col
        }
        KindV2::Grid => render_grid(compiled, ctx, window, cx),
        KindV2::Stack => render_stack(compiled, ctx, window, cx),
        KindV2::Drawer => div(),
        KindV2::VirtualGrid | KindV2::VirtualList => {
            render_collection_surface(compiled, ctx, window, cx)
        }
        KindV2::VirtualRail => render_virtual_rail(compiled, ctx, cx),
        KindV2::VirtualOrbit => render_virtual_orbit(compiled, ctx, cx),
        KindV2::ExtensionSlot => render_extension_slot(compiled, ctx, window, cx),
        KindV2::Artwork => render_artwork(compiled, ctx, cx),
        KindV2::Logo => render_logo(ctx, cx),
        KindV2::Title => render_title(compiled, ctx, cx),
        KindV2::Metadata => render_metadata(ctx, cx),
        KindV2::Actions => render_actions(compiled, ctx),
        KindV2::Progress => render_progress(compiled, ctx, cx),
        KindV2::Button => render_button(compiled, ctx),
        KindV2::Clock => div()
            .text_sm()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(ctx.eval_ctx.session.clock_hm.to_owned()),
        KindV2::SearchTrigger => render_shell_trigger(
            &node.id,
            IconName::Search,
            node.label
                .clone()
                .map(SharedString::from)
                .unwrap_or_else(|| t("library.fields.search")),
            StateAction::OpenSearch,
            ctx,
        ),
        KindV2::AllGamesTrigger => render_shell_trigger(
            &node.id,
            IconName::LayoutDashboard,
            node.label
                .clone()
                .map(SharedString::from)
                .unwrap_or_else(|| t("library.heading.all")),
            StateAction::ToggleAllGames,
            ctx,
        ),
        KindV2::Spacer => div().flex_1(),
    };

    let mut boxed = apply_box_style(el, node, style.opacity);
    if node.kind.is_focusable() {
        ctx.visible_focus_ids.push(node.id.clone());
        if focused_this && ctx.input.is_big_screen {
            boxed = boxed
                .rounded_lg()
                .border_2()
                .border_color(cx.theme().primary);
        }
        let state_ref = ctx.state.clone();
        let node_id = node.id.clone();
        let node_kind = node.kind;
        let neighbors = node.focus_neighbors.clone();
        let measure = gpui_kit::canvas(
            move |bounds, _, cx| {
                let rect = FocusRect {
                    x: f32::from(bounds.origin.x),
                    y: f32::from(bounds.origin.y),
                    w: f32::from(bounds.size.width),
                    h: f32::from(bounds.size.height),
                };
                state_ref.update(cx, |s, _| {
                    s.record_focus_node(FocusNodeEntry {
                        id: node_id.clone(),
                        kind: node_kind,
                        rect,
                        neighbors: neighbors.clone(),
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full();
        boxed = boxed.relative().child(measure);
    }
    boxed.into_any_element()
}

fn dispatch_gamepad_outcome(
    outcome: GamepadOutcome,
    input: &V2SceneInput,
    window: &mut Window,
    cx: &mut App,
) {
    match outcome {
        GamepadOutcome::Ignored | GamepadOutcome::Consumed => {}
        GamepadOutcome::Selected(game) => {
            if let Some(cb) = &input.on_select {
                let cb = cb.clone();
                window.defer(cx, move |w, cx| cb(game, w, cx));
            }
        }
        GamepadOutcome::OpenGame(id) => {
            if let Some(cb) = &input.on_open_game {
                let cb = cb.clone();
                window.defer(cx, move |w, cx| cb(id, w, cx));
            }
        }
        GamepadOutcome::PlayGame(game) => {
            if let Some(cb) = &input.on_play_game {
                let cb = cb.clone();
                window.defer(cx, move |w, cx| cb(game, w, cx));
            }
        }
        GamepadOutcome::OpenSearch => {
            if let Some(cb) = &input.on_open_search {
                let cb = cb.clone();
                window.defer(cx, move |w, cx| cb(w, cx));
            }
        }
        GamepadOutcome::OpenAppearance => {
            if let Some(cb) = &input.on_open_appearance {
                let cb = cb.clone();
                window.defer(cx, move |w, cx| cb(w, cx));
            }
        }
    }
}

fn apply_box_style(mut el: Div, node: &NodeV2, opacity: f32) -> Div {
    if let Some(gap) = node.gap_rem {
        el = el.gap(rems(gap));
    }
    if let Some(pad) = node.padding_rem {
        el = el.p(rems(pad));
    }
    if let Some(w) = node.width_rem {
        el = el.w(rems(w));
    }
    if let Some(h) = node.height_rem {
        el = el.h(rems(h));
    }
    if let Some(mw) = node.max_width_rem {
        el = el.max_w(rems(mw));
    }
    if let Some(mh) = node.max_height_rem {
        el = el.max_h(rems(mh));
    }
    if let Some(grow) = node.grow
        && grow > 0.0
    {
        el = el.flex_1();
    }
    if opacity < 0.999 {
        el = el.opacity(opacity);
    }
    el
}

fn render_grid(
    compiled: &CompiledNodeV2,
    ctx: &mut RenderCtx<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let tracks = &compiled.node.columns;
    let mut grid = v_flex().w_full().min_w_0().min_h_0();
    let gap = rems(compiled.node.gap_rem.unwrap_or_default());
    for (index, children) in compiled.children.chunks(tracks.len().max(1)).enumerate() {
        let mut row = track(
            h_flex().w_full().min_h_0().gap(gap),
            compiled.node.rows.get(index),
            false,
        );
        for (col, child) in children.iter().enumerate() {
            let cell = track(div().min_w_0().min_h_0(), tracks.get(col), true);
            row = row.child(cell.child(render_node(child, ctx, window, cx)));
        }
        grid = grid.child(row);
    }
    grid
}
fn track(cell: Div, track: Option<&GridTrack>, horizontal: bool) -> Div {
    match track {
        Some(GridTrack::Rem { value }) => if horizontal {
            cell.w(rems(*value))
        } else {
            cell.h(rems(*value))
        }
        .flex_shrink_0(),
        Some(GridTrack::Percent { value }) => {
            if horizontal {
                cell.w(relative(*value / 100.))
            } else {
                cell.h(relative(*value / 100.))
            }
        }
        Some(GridTrack::Fr { value }) => cell.flex_1().flex_grow(*value),
        Some(GridTrack::MinMax { min_rem, max_fr }) => if horizontal {
            cell.min_w(rems(*min_rem))
        } else {
            cell.min_h(rems(*min_rem))
        }
        .flex_1()
        .flex_grow(*max_fr),
        None if horizontal => cell.flex_1(),
        _ => cell,
    }
}

fn render_stack(
    compiled: &CompiledNodeV2,
    ctx: &mut RenderCtx<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mut stack = div()
        .relative()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden();

    let mut order: Vec<usize> = (0..compiled.children.len()).collect();
    order.sort_by_key(|&i| {
        compiled
            .children
            .get(i)
            .and_then(|c| c.node.z_index)
            .unwrap_or(0)
    });

    for idx in order {
        let Some(child) = compiled.children.get(idx) else {
            continue;
        };
        let rendered = render_node(child, ctx, window, cx);
        let passthrough = child.node.pointer_events == Some(PointerEvents::Passthrough);
        let layer = position_stack_layer(
            child.node.anchor.unwrap_or(Anchor::Fill),
            child.node.inset,
            passthrough,
            rendered,
        );
        stack = stack.child(layer);
    }
    stack
}

fn position_stack_layer(
    anchor: Anchor,
    inset: Option<Inset>,
    _passthrough: bool,
    child: AnyElement,
) -> Div {
    let mut layer = div().absolute();
    match anchor {
        Anchor::Fill => layer = layer.inset_0().size_full(),
        Anchor::TopLeft => layer = layer.top_0().left_0(),
        Anchor::Top => layer = layer.top_0().left_0().right_0(),
        Anchor::TopRight => layer = layer.top_0().right_0(),
        Anchor::Left => layer = layer.top_0().bottom_0().left_0(),
        Anchor::Center => layer = layer.inset_0().flex().items_center().justify_center(),
        Anchor::Right => layer = layer.top_0().bottom_0().right_0(),
        Anchor::BottomLeft => layer = layer.bottom_0().left_0(),
        Anchor::Bottom => layer = layer.bottom_0().left_0().right_0(),
        Anchor::BottomRight => layer = layer.bottom_0().right_0(),
    }
    if let Some(ins) = inset {
        if let Some(t) = ins.top_rem {
            layer = layer.top(rems(t));
        }
        if let Some(r) = ins.right_rem {
            layer = layer.right(rems(r));
        }
        if let Some(b) = ins.bottom_rem {
            layer = layer.bottom(rems(b));
        }
        if let Some(l) = ins.left_rem {
            layer = layer.left(rems(l));
        }
    }
    layer.child(child)
}

//! Virtualized collection renderers (`VirtualGrid`, `VirtualList`,
//! `VirtualRail`, `VirtualOrbit`) for `composition.version: 2` scenes.
//!
//! Operates directly over the full filtered `Arc<[Arc<GameInfo>]>` library
//! slice with ZERO artificial 12-game cap.

use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_pack_scenes::v2::CompiledNodeV2;
use irori_settings_schema::settings::CoverShape;
use irori_ui::components::GameCover;
use irori_ui::i18n::t;
use irori_ui::nav::{Route, navigate};
use irori_ui::style::KeyboardFocusable as _;

use super::render::RenderCtx;
use super::{V2RuntimeState, V2SceneInput, orbit_window};

const RAIL_VISIBLE_COUNT: usize = 16;

fn query(compiled: &CompiledNodeV2, ctx: &RenderCtx<'_>, cx: &mut App) -> Arc<[Arc<GameInfo>]> {
    ctx.state.update(cx, |s, _| {
        s.cached_query(
            &compiled.node.id,
            &ctx.input.games,
            compiled.node.query.as_ref(),
            ctx.user_data,
        )
    })
}

enum Activation {
    Grid,
    Rail,
    Orbit { center: bool },
}

fn activate(
    input: &V2SceneInput,
    state: Option<&gpui_kit::Entity<V2RuntimeState>>,
) -> impl Fn(Activation, usize, &Arc<GameInfo>, &mut Window, &mut App) + Clone + use<> {
    let state = state.cloned();
    let select = input.on_select.clone();
    let open = input.on_open_game.clone();
    move |mode, idx, game, w, cx| {
        let id = game.id();
        let open_now = match mode {
            Activation::Grid | Activation::Orbit { center: true } => true,
            Activation::Orbit { center: false } => false,
            Activation::Rail => state
                .as_ref()
                .is_some_and(|s| s.read(cx).selected_id.as_ref() == Some(&id)),
        };
        if !matches!(mode, Activation::Orbit { center: true }) {
            if let Some(state) = &state {
                state.update(cx, |s, cx| {
                    s.focused_index = idx;
                    s.selected_id = Some(id.clone());
                    cx.notify();
                });
            }
            if let Some(cb) = &select {
                cb(game.clone(), w, cx);
            }
        }
        if open_now {
            if let Some(cb) = &open {
                cb(id, w, cx);
            } else {
                navigate(Route::Game(id), cx);
            }
        }
    }
}

fn portrait(game: &Arc<GameInfo>, width: f32, height: f32) -> GameCover {
    GameCover::new(game.clone())
        .width(rems(width))
        .height(rems(height))
        .shape(CoverShape::Portrait)
}

fn title(game: &GameInfo) -> Div {
    div()
        .w_full()
        .min_w_0()
        .truncate()
        .text_xs()
        .font_semibold()
        .child(game.title.clone())
}

pub(super) fn render_collection_surface(
    compiled: &CompiledNodeV2,
    ctx: &mut RenderCtx<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let default_source = compiled.node.query.as_ref().is_none_or(|q| {
        q.source
            .as_deref()
            .is_none_or(|s| s == "filtered_library" || s == "all_games")
            && q.sort.is_none()
            && q.filter_tag.is_none()
            && q.filter_platform.is_none()
            && q.filter_collection.is_none()
    });
    if default_source && let Some(native) = &ctx.input.native_grid {
        return div()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(native(window, cx));
    }
    let slice = query(compiled, ctx, cx);
    render_fallback_grid(&compiled.node.id, &slice, ctx.input, window, cx)
}

pub(super) fn render_fallback_grid(
    id: &str,
    games: &Arc<[Arc<GameInfo>]>,
    input: &V2SceneInput,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    use gpui_kit::{canvas, uniform_list};
    let id = format!("v2-grid-{}-{id}", input.scene_id);
    let columns =
        window.use_keyed_state(SharedString::from(format!("{id}-columns")), cx, |_, _| {
            1usize
        });
    let cols = *columns.read(cx);
    let click = activate(input, None);
    let games = games.clone();
    let measure = canvas(
        move |bounds, w, cx| {
            let count = ((bounds.size.width / w.rem_size() - 0.25) / 9.25)
                .floor()
                .max(1.) as usize;
            if count != *columns.read(cx) {
                columns.update(cx, |n, cx| {
                    *n = count;
                    cx.notify()
                });
                w.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full();
    let list = uniform_list(
        SharedString::from(format!("{id}-scroll")),
        games.len().div_ceil(cols),
        move |range, _, cx| {
            range
                .map(|index| {
                    let mut wrap = h_flex().gap(rems(0.75)).p(rems(0.5)).w_full();
                    for idx in index * cols..((index + 1) * cols).min(games.len()) {
                        let g = &games[idx];
                        let click = click.clone();
                        let game = g.clone();
                        let card = v_flex()
                            .id(SharedString::from(format!("v2-grid-{id}-{idx}")))
                            .keyboard_focusable(cx)
                            .role(gpui_kit::Role::Button)
                            .aria_label(g.title.clone())
                            .cursor_pointer()
                            .w(rems(8.5))
                            .gap_1()
                            .rounded_md()
                            .p_1()
                            .hover(|s| s.bg(cx.theme().primary.opacity(0.12)))
                            .child(portrait(g, 7.5, 10.5))
                            .child(title(g))
                            .on_click(move |_, w, cx| click(Activation::Grid, idx, &game, w, cx));
                        wrap = wrap.child(card);
                    }
                    wrap
                })
                .collect()
        },
    )
    .size_full();
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .child(measure)
        .child(list)
}

pub(super) fn render_virtual_rail(
    compiled: &CompiledNodeV2,
    ctx: &mut RenderCtx<'_>,
    cx: &mut App,
) -> Div {
    let slice = query(compiled, ctx, cx);
    let total = slice.len();
    let offset = ctx
        .state
        .read(cx)
        .rail_offsets
        .get(&compiled.node.id)
        .copied()
        .unwrap_or(0)
        .min(total.saturating_sub(1));
    let end = (offset + RAIL_VISIBLE_COUNT).min(total);
    let accent = cx.theme().primary;

    let mut strip = h_flex().gap(rems(0.75)).items_center().min_w_0().flex_1();
    let click = activate(ctx.input, Some(ctx.state));
    for idx in offset..end {
        let Some(g) = slice.get(idx) else {
            continue;
        };
        let selected = ctx.focused_game.is_some_and(|fg| fg.id() == g.id());
        let click = click.clone();
        let game = g.clone();
        let tile = v_flex()
            .id(SharedString::from(format!(
                "v2-rail-{}-{idx}",
                compiled.node.id
            )))
            .keyboard_focusable(cx)
            .role(gpui_kit::Role::Button)
            .aria_label(g.title.clone())
            .cursor_pointer()
            .flex_shrink_0()
            .w(rems(7.5))
            .gap_1()
            .rounded_md()
            .p_1()
            .border_1()
            .border_color(if selected {
                accent
            } else {
                accent.opacity(0.0)
            })
            .hover(move |s| s.border_color(accent.opacity(0.7)))
            .child(portrait(g, 7.0, 9.5))
            .child(title(g))
            .on_click(move |_, w, cx| click(Activation::Rail, idx, &game, w, cx));
        strip = strip.child(tile);
    }

    let mut bar = h_flex().w_full().min_w_0().items_center().gap_2();
    if total > RAIL_VISIBLE_COUNT {
        let step = |next| {
            let state = ctx.state.clone();
            let id = compiled.node.id.clone();
            step_button("rail", &compiled.node.id, next, cx, move |_, _, cx| {
                state.update(cx, |s, cx| {
                    let offset = s.rail_offsets.entry(id.clone()).or_default();
                    *offset = if next {
                        (*offset + 4).min(total - RAIL_VISIBLE_COUNT)
                    } else {
                        offset.saturating_sub(4)
                    };
                    cx.notify();
                });
            })
        };
        bar = bar.child(step(false)).child(strip).child(step(true));
    } else {
        bar = bar.child(strip);
    }
    bar
}

pub(super) fn render_virtual_orbit(
    compiled: &CompiledNodeV2,
    ctx: &mut RenderCtx<'_>,
    cx: &mut App,
) -> Div {
    let slice = query(compiled, ctx, cx);
    let total = slice.len();
    let cfg = compiled.node.orbit.unwrap_or_default();
    let focused = ctx.state.read(cx).focused_index % total.max(1);
    let slots = orbit_window(total, focused, cfg.visible);
    let accent = cx.theme().primary;

    let mut row = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .justify_center()
        .gap(rems(0.65))
        .overflow_hidden();

    let click = activate(ctx.input, Some(ctx.state));
    for (idx, step) in slots {
        let Some(g) = slice.get(idx) else {
            continue;
        };
        let dist = step.abs() as f32;
        let scale = if step == 0 {
            cfg.focus_scale
        } else {
            (1.0 - dist * 0.1).clamp(0.65, 0.95)
        };
        let cw = cfg.card_width_rem * scale;
        let ch = cfg.card_height_rem * scale;
        let click = click.clone();
        let game = g.clone();

        let card = div()
            .id(SharedString::from(format!(
                "v2-orbit-{}-{idx}",
                compiled.node.id
            )))
            .keyboard_focusable(cx)
            .role(gpui_kit::Role::Button)
            .aria_label(g.title.clone())
            .cursor_pointer()
            .flex_shrink_0()
            .w(rems(cw))
            .h(rems(ch))
            .rounded_lg()
            .overflow_hidden()
            .border_2()
            .border_color(if step == 0 {
                accent
            } else {
                accent.opacity(0.0)
            })
            .opacity(if step == 0 {
                1.0
            } else {
                (1.0 - dist * 0.14).clamp(0.45, 0.88)
            })
            .child(portrait(g, cw, ch))
            .on_click(move |_, w, cx| {
                click(Activation::Orbit { center: step == 0 }, idx, &game, w, cx)
            });
        row = row.child(card);
    }

    let state = ctx.state.clone();
    let select = ctx.input.on_select.clone();
    let advance = move |next: bool, w: &mut Window, cx: &mut App| {
        if total == 0 {
            return;
        }
        let game = state.update(cx, |s, cx| {
            let delta = if next { 1 } else { total - 1 };
            s.focused_index = (s.focused_index + delta) % total;
            let game = slice[s.focused_index].clone();
            s.selected_id = Some(game.id());
            cx.notify();
            game
        });
        if let Some(cb) = &select {
            cb(game, w, cx);
        }
    };
    let step = |next| {
        let advance = advance.clone();
        step_button("orbit", &compiled.node.id, next, cx, move |_, w, cx| {
            advance(next, w, cx)
        })
    };
    let controls = h_flex()
        .items_center()
        .justify_center()
        .gap_3()
        .child(step(false))
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{} / {total}",
                    if total == 0 { 0 } else { focused + 1 }
                )),
        )
        .child(step(true));

    v_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .on_scroll_wheel(move |e, w, cx| {
            if total == 0 {
                return;
            }
            let d = e.delta.pixel_delta(w.line_height());
            let delta = if d.y.abs() > d.x.abs() { d.y } else { d.x };
            if f32::from(delta).abs() > 0.5 {
                advance(f32::from(delta) < 0.0, w, cx);
                cx.stop_propagation();
            }
        })
        .child(row)
        .child(controls)
}

fn step_button(
    kind: &str,
    node: &str,
    next: bool,
    cx: &App,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (direction, glyph, aria) = if next {
        ("next", "›", t("ui.collections.next"))
    } else {
        ("prev", "‹", t("ui.collections.previous"))
    };
    let id = format!("v2-{kind}-{direction}-{node}");
    let accent = cx.theme().primary;
    div()
        .id(SharedString::from(id))
        .keyboard_focusable(cx)
        .role(gpui_kit::Role::Button)
        .aria_label(aria)
        .cursor_pointer()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .size(rems(2.0))
        .bg(accent.opacity(0.12))
        .hover(move |s| s.bg(accent.opacity(0.24)))
        .child(glyph)
        .on_click(on_click)
        .into_any_element()
}

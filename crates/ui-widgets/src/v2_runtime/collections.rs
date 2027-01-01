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
use super::{V2SceneInput, orbit_window};

const RAIL_VISIBLE_COUNT: usize = 16;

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
    let slice = ctx.state.update(cx, |s, _| {
        s.cached_query(
            &compiled.node.id,
            &ctx.input.games,
            compiled.node.query.as_ref(),
            ctx.user_data,
        )
    });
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
    let on_open = input.on_open_game.clone();
    let on_select = input.on_select.clone();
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
                        let on_open = on_open.clone();
                        let on_select = on_select.clone();
                        let game_ref = Arc::clone(g);
                        let game_id = g.id();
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
                            .child(
                                GameCover::new(Arc::clone(g))
                                    .width(rems(7.5))
                                    .height(rems(10.5))
                                    .shape(CoverShape::Portrait),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_semibold()
                                    .child(g.title.clone()),
                            )
                            .on_click(move |_, w, cx| {
                                if let Some(cb) = &on_select {
                                    cb(Arc::clone(&game_ref), w, cx);
                                }
                                if let Some(cb) = &on_open {
                                    cb(game_id.clone(), w, cx);
                                } else {
                                    navigate(Route::Game(game_id.clone()), cx);
                                }
                            });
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
    let slice = ctx.state.update(cx, |s, _| {
        s.cached_query(
            &compiled.node.id,
            &ctx.input.games,
            compiled.node.query.as_ref(),
            ctx.user_data,
        )
    });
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
    for idx in offset..end {
        let Some(g) = slice.get(idx) else {
            continue;
        };
        let selected = ctx.focused_game.is_some_and(|fg| fg.id() == g.id());
        let state = ctx.state.clone();
        let on_select = ctx.input.on_select.clone();
        let on_open = ctx.input.on_open_game.clone();
        let game_ref = Arc::clone(g);
        let game_id = g.id();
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
            .child(
                GameCover::new(Arc::clone(g))
                    .width(rems(7.0))
                    .height(rems(9.5))
                    .shape(CoverShape::Portrait),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_semibold()
                    .child(g.title.clone()),
            )
            .on_click(move |_, w, cx| {
                let already = state
                    .read(cx)
                    .selected_id
                    .as_ref()
                    .is_some_and(|id| *id == game_id);
                state.update(cx, |s, cx| {
                    s.focused_index = idx;
                    s.selected_id = Some(game_id.clone());
                    cx.notify();
                });
                if let Some(cb) = &on_select {
                    cb(Arc::clone(&game_ref), w, cx);
                }
                if already {
                    if let Some(cb) = &on_open {
                        cb(game_id.clone(), w, cx);
                    } else {
                        navigate(Route::Game(game_id.clone()), cx);
                    }
                }
            });
        strip = strip.child(tile);
    }

    let mut bar = h_flex().w_full().min_w_0().items_center().gap_2();
    if total > RAIL_VISIBLE_COUNT {
        let state_prev = ctx.state.clone();
        let id_prev = compiled.node.id.clone();
        let state_next = ctx.state.clone();
        let id_next = compiled.node.id.clone();
        bar = bar
            .child(step_button(
                format!("v2-rail-prev-{}", compiled.node.id),
                "‹",
                t("ui.collections.previous"),
                cx,
                move |_, _, cx| {
                    state_prev.update(cx, |s, cx| {
                        let cur = s.rail_offsets.get(&id_prev).copied().unwrap_or(0);
                        s.rail_offsets
                            .insert(id_prev.clone(), cur.saturating_sub(4));
                        cx.notify();
                    });
                },
            ))
            .child(strip)
            .child(step_button(
                format!("v2-rail-next-{}", compiled.node.id),
                "›",
                t("ui.collections.next"),
                cx,
                move |_, _, cx| {
                    state_next.update(cx, |s, cx| {
                        let cur = s.rail_offsets.get(&id_next).copied().unwrap_or(0);
                        let max_off = total.saturating_sub(RAIL_VISIBLE_COUNT);
                        s.rail_offsets
                            .insert(id_next.clone(), (cur + 4).min(max_off));
                        cx.notify();
                    });
                },
            ));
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
    let slice = ctx.state.update(cx, |s, _| {
        s.cached_query(
            &compiled.node.id,
            &ctx.input.games,
            compiled.node.query.as_ref(),
            ctx.user_data,
        )
    });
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
        let state = ctx.state.clone();
        let on_select = ctx.input.on_select.clone();
        let on_open = ctx.input.on_open_game.clone();
        let game_ref = Arc::clone(g);
        let game_id = g.id();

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
            .child(
                GameCover::new(Arc::clone(g))
                    .width(rems(cw))
                    .height(rems(ch))
                    .shape(CoverShape::Portrait),
            )
            .on_click(move |_, w, cx| {
                if step == 0 {
                    if let Some(cb) = &on_open {
                        cb(game_id.clone(), w, cx);
                    } else {
                        navigate(Route::Game(game_id.clone()), cx);
                    }
                } else {
                    state.update(cx, |s, cx| {
                        s.focused_index = idx;
                        s.selected_id = Some(game_id.clone());
                        cx.notify();
                    });
                    if let Some(cb) = &on_select {
                        cb(Arc::clone(&game_ref), w, cx);
                    }
                }
            });
        row = row.child(card);
    }

    let state_wheel = ctx.state.clone();
    let slice_wheel = Arc::clone(&slice);
    let on_select_wheel = ctx.input.on_select.clone();
    let state_prev = ctx.state.clone();
    let slice_prev = Arc::clone(&slice);
    let on_select_prev = ctx.input.on_select.clone();
    let state_next = ctx.state.clone();
    let slice_next = slice;
    let on_select_next = ctx.input.on_select.clone();

    let controls = h_flex()
        .items_center()
        .justify_center()
        .gap_3()
        .child(step_button(
            format!("v2-orbit-prev-{}", compiled.node.id),
            "‹",
            t("ui.collections.previous"),
            cx,
            move |_, w, cx| {
                if total > 0 {
                    let picked = state_prev.update(cx, |s, cx| {
                        s.focused_index = (s.focused_index + total - 1) % total;
                        let g = slice_prev.get(s.focused_index).cloned();
                        s.selected_id = g.as_ref().map(|x| x.id());
                        cx.notify();
                        g
                    });
                    if let (Some(cb), Some(g)) = (&on_select_prev, picked) {
                        cb(g, w, cx);
                    }
                }
            },
        ))
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{} / {total}",
                    if total == 0 { 0 } else { focused + 1 }
                )),
        )
        .child(step_button(
            format!("v2-orbit-next-{}", compiled.node.id),
            "›",
            t("ui.collections.next"),
            cx,
            move |_, w, cx| {
                if total > 0 {
                    let picked = state_next.update(cx, |s, cx| {
                        s.focused_index = (s.focused_index + 1) % total;
                        let g = slice_next.get(s.focused_index).cloned();
                        s.selected_id = g.as_ref().map(|x| x.id());
                        cx.notify();
                        g
                    });
                    if let (Some(cb), Some(g)) = (&on_select_next, picked) {
                        cb(g, w, cx);
                    }
                }
            },
        ));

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
                let left = f32::from(delta) > 0.0;
                let picked = state_wheel.update(cx, |s, cx| {
                    s.focused_index = if left {
                        (s.focused_index + total - 1) % total
                    } else {
                        (s.focused_index + 1) % total
                    };
                    let g = slice_wheel.get(s.focused_index).cloned();
                    s.selected_id = g.as_ref().map(|x| x.id());
                    cx.notify();
                    g
                });
                if let (Some(cb), Some(g)) = (&on_select_wheel, picked) {
                    cb(g, w, cx);
                }
                cx.stop_propagation();
            }
        })
        .child(row)
        .child(controls)
}

fn step_button(
    id: String,
    glyph: &'static str,
    aria: SharedString,
    cx: &App,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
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

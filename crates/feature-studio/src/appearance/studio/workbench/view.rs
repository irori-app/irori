use super::*;
use crate::host::components::DraggedItem;
use gpui_kit::{Bounds, Div, Pixels, ScrollHandle, StatefulInteractiveElement as _, WeakEntity};
struct Drag {
    gesture: gesture::Gesture,
    view: WeakEntity<Sheet>,
    block: String,
    label: SharedString,
    revision: std::cell::Cell<Option<u64>>,
}

impl State {
    pub(in crate::appearance) fn layout_scroll(&self) -> Option<&ScrollHandle> {
        (self.pane == Page::Layout && !self.work.legacy && self.work.form.is_none())
            .then_some(&self.work.page_scroll)
    }
}

// Reveal only the selected button. A wrapped row can be taller than its
// inspector, and the entire inspector can extend below the modal viewport.
fn reveal(scroll: &ScrollHandle, item: &mut Bounds<Pixels>) -> bool {
    let view = scroll.bounds();
    let shift = if item.top() < view.top() {
        view.top() - item.top()
    } else if item.bottom() > view.bottom() {
        view.bottom() - item.bottom()
    } else {
        return false;
    };
    let mut offset = scroll.offset();
    let old = offset.y;
    offset.y = (old + shift).clamp(-scroll.max_offset().y, Pixels::ZERO);
    if old == offset.y {
        return false;
    }
    item.origin.y += offset.y - old;
    scroll.set_offset(offset);
    true
}

// Align the start of the active area when the full stage is taller than
// its scroll viewport. Only run on entry or resize, never on manual scroll.
fn follow_stage(stage: Div, scroll: &ScrollHandle) -> Div {
    let outer = scroll.clone();
    stage.on_children_prepainted(move |items, window, app| {
        let Some(mut frame) = items.first().copied() else {
            return;
        };
        if let Some(last) = items.last() {
            frame.size.height = (last.bottom() - frame.top()).min(outer.bounds().size.height);
        }
        if reveal(&outer, &mut frame) {
            window.defer(app, |window, _| window.refresh());
        }
    })
}

fn panel(
    id: &'static str,
    height: f32,
    scroll: &ScrollHandle,
    grouped: bool,
) -> gpui_kit::Stateful<Div> {
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .when(grouped, |el| el.gap_0())
        .id(id)
        .max_h(rems(height))
        .overflow_y_scroll()
        .track_scroll(scroll)
}

struct Panels {
    tree: AnyElement,
    lanes: AnyElement,
    tools: AnyElement,
    frame: fit::Frame,
}

impl Sheet {
    fn legacy_workspace(&self, s: &State, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ws = &s.work;
        let owner = cx.entity();
        v_flex()
            .w_full()
            .gap_2()
            .when(ws.surface.is_some(), |v| {
                v.child(
                    button(
                        "scene-editor",
                        format!("{} · PgUp", t("addons.scene.layers")).into(),
                        false,
                    )
                    .on_press(move |_, w, cx| {
                        owner.update(cx, |ed, cx| ed.invoke(Action::Legacy, w, cx))
                    }),
                )
            })
            .child(self.arrange(s, w, cx))
            .into_any_element()
    }

    pub(in super::super) fn workspace(
        &self,
        s: &State,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ws = &s.work;
        if ws.legacy || ws.surface.is_none() {
            return self.legacy_workspace(s, w, cx);
        }
        let mut body = v_flex().w_full().min_w_0().gap_2();
        if let Some(problem) = &ws.problem {
            body = body.child(muted(cx, problem.clone()));
        }
        if let Some(form) = &ws.form {
            return body.child(form.draw(cx)).into_any_element();
        }
        if ws.expanded && ws.prepared.is_some() {
            return body.child(self.canvas(s, w, cx)).into_any_element();
        }
        let size = crate::host::style::visible_size(w);
        let rem = w.rem_size();
        let logical = gpui_kit::size(size.width / rem, size.height / rem);
        let resized = ws.last_viewport.replace(Some(logical)) != Some(logical);
        let follow = ws.reveal_command.replace(false) || resized;
        let area = ws.area(w);
        let (scroll, _) = ws.scroller(area);
        let frame = ws.frame(w);
        let mut tree = panel(
            "studio-layers",
            frame.height - 2.5,
            ws.scroller(Some(Area::Tree)).0,
            false,
        );
        let mut lanes = panel("studio-tracks", frame.timeline, &ws.timeline_scroll, false);
        let mut menu = menu_container();
        let grouped = ws.inspector_active();
        let mut tools = panel("scene-inspector", frame.height - 2.5, scroll, grouped);
        // A focused menu must report the live bounds of its individual
        // buttons. Keep the scrolling inspector and drag handles live too.
        let split = ws.menu.len();
        let menu_focused = ws.cursor.is_some_and(|(row, _)| row < split);
        for (row, options) in ws
            .rows
            .iter()
            .enumerate()
            .skip(if menu_focused { 0 } else { split })
        {
            if area.is_some_and(|a| !a.includes(row)) {
                continue;
            }
            let cursor = ws.cursor.filter(|(r, _)| *r == row).map(|(_, c)| c);
            if ws.hidden_field(row)
                || (options.first().is_some_and(|b| b.detail) && !ws.outline && cursor.is_none())
            {
                // Keep the same scroll index for the directional controller.
                tools = tools.child(div().h_0());
                continue;
            }
            let art = ws.demo.frame(row, w, cx);
            if art.is_some() && w.is_visible() && w.is_window_active() {
                w.request_animation_frame();
            }
            let in_tree = frame.tree > 0. && row == MENU_ROWS;
            if area.is_none() && ws.rail_hidden(row, &frame) {
                continue;
            }
            let in_timeline = frame.timeline > 0.
                && matches!(options.first().map(|b| &b.action), Some(Action::Track(_)));
            let field = grouped && row > MENU_ROWS;
            let mut line = field
                .then(|| {
                    inspector::line(row, options, cursor, self.busy, &cx.weak_entity(), ws, cx)
                })
                .flatten()
                .unwrap_or_else(|| {
                    controls(
                        row,
                        options,
                        cursor,
                        self.busy,
                        gallery::Display {
                            workspace: Some(ws),
                            destinations: ws.destinations,
                            labels: logical.width >= 70.,
                            fold_tree: !in_tree
                                && !ws.outline
                                && row == MENU_ROWS
                                && cursor.is_none()
                                && (!ws.advanced || (area.is_none() && ws.pane != Pane::Structure)),
                            art,
                        },
                        &cx.weak_entity(),
                        cx,
                    )
                });
            if field {
                line = line.mt_1();
            }
            if let Some(Action::Track(rule)) = options.first().map(|b| &b.action) {
                let rail = timeline(rule, ws.play.get().elapsed(), cx);
                line = line.child(scrub::lane(rail, rule, ws, cx));
            }
            if ws.pane == Pane::Preview
                && options
                    .iter()
                    .any(|b| matches!(b.action, Action::ExactWidth))
            {
                line = line.child(width::track(s.width, self.busy, w, cx));
            }
            if follow
                && let Some((r, c)) = ws.cursor
                && r == row
            {
                let inner = (row >= MENU_ROWS)
                    .then_some({
                        if in_tree {
                            ws.scroller(Some(Area::Tree)).0
                        } else if in_timeline {
                            &ws.timeline_scroll
                        } else {
                            scroll
                        }
                    })
                    .cloned();
                let outer = ws.page_scroll.clone();
                // A stepper's visible label precedes its three hit targets.
                let c = c + usize::from(field && inspector::number(options).is_some());
                line = line.on_children_prepainted(move |items, window, app| {
                    let Some(mut item) = items.get(c).copied() else {
                        return;
                    };
                    let moved = inner.as_ref().is_some_and(|s| reveal(s, &mut item));
                    if reveal(&outer, &mut item) || moved {
                        // GPUI ignores a refresh requested during prepaint.
                        window.defer(app, |window, _| window.refresh());
                    }
                });
            }
            if field
                && let Some(visual::Field::Width(width)) = options.first().and_then(|b| b.visual)
            {
                line = v_flex()
                    .w_full()
                    .child(line)
                    .child(visual::width_slider(width, ws, self.busy, w, cx));
            }
            if field
                && !ws.shared
                && let Some(visual::Field::Space(inset, n)) = options.first().and_then(|b| b.visual)
            {
                line = v_flex()
                    .w_full()
                    .gap_1()
                    .child(line)
                    .child(visual::space_choices(ws, inset, n, self.busy, cx));
            }
            if row < MENU_ROWS {
                menu = menu.child(menu_line(line, options));
            } else if in_tree || in_timeline {
                // Keep indices stable for keyboard reveal across panel changes.
                tools = tools.child(div().h_0());
                if in_tree {
                    tree = tree.child(line);
                } else {
                    lanes = lanes.child(line);
                }
            } else {
                tools = tools.child(line);
            }
        }
        body = if menu_focused {
            body.child(menu)
        } else {
            let items = Menu {
                busy: self.busy,
                destinations: ws.destinations,
                labels: logical.width >= 70.,
                rows: ws.menu.clone(),
            };
            body.child(super::super::row::menu(items, w, cx))
        };
        if let Some((r, c)) = ws.cursor
            && let Some(option) = ws.rows.get(r).and_then(|line| line.get(c))
        {
            body = body.child(muted(cx, format!("↕  ↔  ·  {}", option.hint())));
        }
        let panels = Panels {
            tree: tree.into_any_element(),
            lanes: lanes.into_any_element(),
            tools: tools.into_any_element(),
            frame,
        };
        body.child(self.stage_panels(s, panels, resized && !menu_focused, w, cx))
            .into_any_element()
    }

    fn stage_panels(
        &self,
        s: &State,
        panels: Panels,
        resized: bool,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Panels {
            tree,
            lanes,
            tools,
            frame,
        } = panels;
        let ws = &s.work;
        if let Some(area) = ws.area(w) {
            let mut stage = v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .child(ws.areas(area, self.busy, cx));
            stage = if area == Area::Canvas {
                stage.child(self.canvas(s, w, cx))
            } else {
                stage.child(tools)
            };
            if ws.compact.reveal.take() || resized {
                stage = follow_stage(stage, &ws.page_scroll);
            }
            return stage.into_any_element();
        }
        if ws.prepared.is_none() {
            return preview::artwork_samples(&s.sample, self.session.current(), w, cx);
        }
        let wide = frame.inspector > 0. || frame.tree > 0.;
        let canvas = v_flex()
            .gap_1()
            .min_w_0()
            .when(wide, |v| v.flex_1())
            .when(!wide, |v| v.w_full())
            .child(self.canvas(s, w, cx))
            .when(frame.timeline > 0., |d| d.child(lanes));
        let canvas = if !ws.advanced
            && crate::host::style::visible_size(w).height / w.rem_size() < compact::MIN_HEIGHT_REM
            && ws.cursor.is_none()
            && (ws.compact.reveal.take() || resized)
        {
            follow_stage(canvas, &ws.page_scroll)
        } else {
            canvas
        };
        if wide {
            let title = ws
                .rows
                .get(MENU_ROWS)
                .and_then(|row| row.iter().find(|b| b.active))
                .and_then(|b| b.layer.as_ref())
                .map(|(label, _, _)| label.clone())
                .unwrap_or_else(|| t("addons.scene.inspector"));
            h_flex()
                .items_start()
                .gap_3()
                .w_full()
                .when(frame.tree > 0., |d| {
                    d.child(
                        v_flex()
                            .w(rems(frame.tree))
                            .min_w_0()
                            .flex_shrink_0()
                            .bg(cx.theme().secondary.opacity(0.32))
                            .rounded_lg()
                            .border_1()
                            .border_color(cx.theme().border)
                            .pr_2()
                            .gap_1()
                            .child(chrome::heading(t("addons.scene.layers"), I::Layers, cx))
                            .child(tree),
                    )
                })
                .child(canvas)
                .when(frame.inspector > 0., |d| {
                    d.child(
                        v_flex()
                            .w(rems(frame.inspector))
                            .min_w_0()
                            .flex_shrink_0()
                            .bg(cx.theme().secondary.opacity(0.32))
                            .rounded_lg()
                            .border_1()
                            .border_color(cx.theme().border)
                            .pl_2()
                            .gap_1()
                            .child(chrome::heading(title, I::SlidersHorizontal, cx))
                            .child(tools),
                    )
                })
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .child(canvas)
                .child(tools)
                .into_any_element()
        }
    }
}

#[derive(Clone, PartialEq)]
pub(in super::super) struct Menu {
    busy: bool,
    labels: bool,
    destinations: bool,
    rows: Rc<[Row]>,
}

impl Menu {
    pub(in super::super) fn draw(&self, view: &WeakEntity<Sheet>, cx: &App) -> Div {
        let mut menu = menu_container();
        for (row, options) in self.rows.iter().enumerate() {
            let line = controls(
                row,
                options,
                None,
                self.busy,
                gallery::Display {
                    destinations: self.destinations,
                    labels: self.labels,
                    ..Default::default()
                },
                view,
                cx,
            );
            menu = menu.child(menu_line(line, options));
        }
        menu
    }
}

fn menu_line(line: Div, options: &[OptionButton]) -> Div {
    if matches!(options.first().map(|b| &b.action), Some(Action::Start(_))) {
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(t("addons.scene.choose"))
                    .debug_selector(|| "studio-layout-prompt".into()),
            )
            .child(line)
    } else {
        line
    }
}

fn menu_container() -> Div {
    h_flex().gap_2().w_full().flex_wrap()
}

fn controls(
    row: usize,
    options: &[OptionButton],
    cursor: Option<usize>,
    busy: bool,
    display: gallery::Display<'_>,
    view: &WeakEntity<Sheet>,
    cx: &App,
) -> Div {
    if let Some(ws) = display.workspace
        && options.first().is_some_and(|b| b.navigation.is_some())
    {
        return navigation::line(row, options, cursor, busy, view, ws, cx);
    }
    let mut line = h_flex().min_w_0().gap_1().flex_wrap().when(
        row >= MENU_ROWS || display.destinations || options.iter().any(|b| b.art.is_some()),
        |d| d.w_full(),
    );
    let vertical = options.iter().any(|b| b.layer.is_some()) && !display.fold_tree;
    if vertical {
        line = v_flex().w_full().min_w_0().gap_1();
    }
    if row == MENU_ROWS - 1 {
        line = line.ml_auto();
    }
    if row == 0 || row == MENU_ROWS - 1 {
        line = line.bg(cx.theme().secondary.opacity(0.5)).rounded_md();
    }
    let stepper = options.len() == 3 && options[1].origin.is_some();
    if stepper {
        line = h_flex()
            .min_w_0()
            .w_full()
            .items_center()
            .rounded_md()
            .bg(cx.theme().secondary.opacity(0.7));
    }
    let value = options.iter().find(|b| b.origin.is_some());
    for (col, b) in options.iter().enumerate() {
        if options.len() == 1
            && b.read_only()
            && b.error.is_none()
            && b.origin.is_none()
            && !b.active
        {
            line = line.child(
                div()
                    .w_full()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(b.label.clone()),
            );
            continue;
        }
        if display.fold_tree && matches!(b.action, Action::Pick(_)) && !b.active {
            continue;
        }
        if col == 0
            && options
                .iter()
                .any(|v| matches!(v.art, Some(gallery::Art::Depth(_))))
        {
            let tag = format!("scene-option-{row}-{col}");
            line = line.child(
                div()
                    .w_full()
                    .text_sm()
                    .debug_selector(move || tag.clone())
                    .child(b.label.clone()),
            );
            continue;
        }
        if b.art.is_some() {
            line = line.child(gallery::card(
                (row, col),
                b,
                cursor == Some(col),
                busy,
                &display,
                view,
                cx,
            ));
            continue;
        }
        let btn = chrome::command(
            (row, col),
            b,
            cursor == Some(col),
            busy,
            display.labels,
            view,
            cx,
        );
        if vertical
            && let Some(ws) = display.workspace
            && ws.desktop()
            && ws.canvas_ready()
            && let Action::Pick(id) = &b.action
        {
            let cell = if b.draggable && !ws.locked(id) {
                reorder(div().w_full().id(("scene-node", col)), b, id, view, false)
                    .child(btn)
                    .into_any_element()
            } else {
                btn.into_any_element()
            };
            line = line.child(ws.layer(cell, id, view, cx));
        } else if b.draggable
            && let Action::Pick(id) = &b.action
        {
            let el = div().when(vertical, |d| d.w_full()).id(("scene-node", col));
            line = line.child(reorder(el, b, id, view, false).child(btn));
        } else {
            line = line.child(btn);
        }
    }
    if !stepper
        && let Some(origin) = value
            .and_then(|b| b.origin.as_ref())
            .filter(|s| !s.is_empty() && !options.iter().any(|b| b.art.is_some()))
    {
        line = line.child(muted(cx, origin.clone()));
    }

    line
}

// All rows use the same event budget, including the leading delay.
// The text above each bar remains usable without colour or animation.
fn timeline(rule: &Rule, elapsed: Option<u64>, cx: &App) -> Div {
    let scale = |ms: f32| gpui_kit::relative((ms / f32::from(rule.event.limit_ms())).clamp(0., 1.));
    let mut rail = div()
        .relative()
        .w_full()
        .h_4()
        .bg(cx.theme().muted)
        .rounded_sm();
    let delay = f32::from(rule.delay_ms);
    let duration = f32::from(rule.duration_ms);
    if rule.effect != scenes::motion::Effect::None && rule.intensity > 0 {
        rail = rail.child(
            div()
                .absolute()
                .left(scale(delay))
                .w(scale(duration))
                .h_full()
                .bg(cx.theme().primary)
                .rounded_sm(),
        );
        for k in &rule.keyframes {
            let pos = delay + duration * f32::from(k.at) / 100.;
            rail = rail.child(
                div()
                    .absolute()
                    .left(scale(pos))
                    .w(gpui_kit::px(3.))
                    .h_full()
                    .bg(cx.theme().primary_foreground),
            );
        }
    }
    if let Some(ms) = elapsed {
        rail = rail.child(
            div()
                .absolute()
                .left(scale(ms as f32))
                .w(gpui_kit::px(2.))
                .h_full()
                .bg(cx.theme().foreground),
        );
    }
    rail
}

fn reorder(
    el: gpui_kit::Stateful<Div>,
    b: &OptionButton,
    id: &str,
    view: &WeakEntity<Sheet>,
    canvas: bool,
) -> gpui_kit::Stateful<Div> {
    let drag = Drag {
        gesture: Default::default(),
        view: view.clone(),
        block: id.to_owned(),
        label: b.label.clone(),
        revision: Default::default(),
    };
    let target = id.to_owned();
    let hover = id.to_owned();
    let receiver = view.clone();
    let owner = view.clone();
    el.on_drag(drag, |d, _, _, cx| {
        d.revision.set(
            d.view
                .upgrade()
                .and_then(|view| view.read(cx).studio.as_ref().map(|s| s.work.revision)),
        );
        cx.new(|_| DraggedItem::<Sheet>::new(d.block.clone(), d.label.clone()))
    })
    .when(!canvas, |el| {
        el.on_drag_move(move |event: &gpui_kit::DragMoveEvent<Drag>, _, cx| {
            let Some(drag) = event.dragged_item().downcast_ref::<Drag>() else {
                return;
            };
            if drag.view.entity_id() != receiver.entity_id() || drag.block == hover {
                return;
            }
            let inside = event.bounds.contains(&event.event.position);
            if drag.gesture.targets(&hover) == inside {
                return;
            }
            let Some(owner) = receiver.upgrade() else {
                return;
            };
            owner.update(cx, |ed, cx| {
                if !inside {
                    drag.gesture.clear(cx);
                } else if ed
                    .studio
                    .as_ref()
                    .is_some_and(|s| Some(s.work.revision) == drag.revision.get())
                {
                    drag.gesture
                        .preview(ed, &drag.block, Edit::Before(hover.clone()), cx);
                }
            });
        })
    })
    .drag_over::<Drag>(|style, _, _, cx| {
        style
            .border_l_2()
            .border_color(cx.theme().primary)
            .bg(cx.theme().drop_target)
    })
    .on_drop(move |d: &Drag, w, cx| {
        let Some(owner) = owner.upgrade() else { return };
        owner.update(cx, |ed, cx| {
            if d.view.entity_id() == cx.entity_id()
                && d.block != target
                && let Some(s) = &ed.studio
                && d.revision.get() == Some(s.work.revision)
            {
                // Use the displayed order for a canvas swap. Dropping a
                // preceding sibling on the next one must not be a no-op.
                let after = canvas
                    && s.work
                        .prepared
                        .as_ref()
                        .and_then(|p| p.doc.root.as_ref())
                        .and_then(|root| root.parent_of(&target))
                        .and_then(|parent| {
                            let from = parent.children.iter().position(|n| n.id == d.block)?;
                            let to = parent.children.iter().position(|n| n.id == target)?;
                            Some(from < to)
                        })
                        .unwrap_or(false);
                ed.invoke_on(
                    Action::Change(if after {
                        Edit::After(target.clone())
                    } else {
                        Edit::Before(target.clone())
                    }),
                    Some(&d.block),
                    w,
                    cx,
                );
            }
        });
    })
}

pub(super) fn canvas_block(
    el: gpui_kit::Stateful<Div>,
    ws: &Workspace,
    block: &str,
    cx: &Context<Sheet>,
) -> gpui_kit::Stateful<Div> {
    if ws.pane != Pane::Design || ws.original || ws.legacy || ws.locked(block) {
        return el;
    }
    let Some(item) = ws.rows.get(MENU_ROWS).and_then(|row| {
        row.iter()
            .find(|b| b.draggable && matches!(&b.action,Action::Pick(id) if id==block))
    }) else {
        return el;
    };
    reorder(el, item, block, &cx.weak_entity(), true)
}

impl Workspace {
    fn rail_hidden(&self, row: usize, frame: &fit::Frame) -> bool {
        self.advanced
            && self.desktop()
            && self.canvas_ready()
            && ((row == MENU_ROWS && frame.tree == 0. && self.tools.tree_hidden)
                || (row > MENU_ROWS && frame.inspector == 0. && self.tools.inspector_hidden))
    }
}

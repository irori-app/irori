//! Focus mode is view state only. No second renderer or timer.
use super::*;
use gpui_kit::{Div, Hsla, px, relative};

pub(super) fn grid(content: AnyElement, accent: Hsla) -> AnyElement {
    let mut layer = div().relative().w_full().child(content);
    for at in [0.25, 0.5, 0.75] {
        let ink = accent.opacity(if at == 0.5 { 0.65 } else { 0.34 });
        layer = layer
            .child(
                div()
                    .absolute()
                    .left(relative(at))
                    .top_0()
                    .bottom_0()
                    .w(px(1.))
                    .bg(ink),
            )
            .child(
                div()
                    .absolute()
                    .top(relative(at))
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(ink),
            );
    }
    layer.into_any_element()
}

impl Workspace {
    pub(in super::super) fn focus_mode(&self) -> bool {
        self.expanded && self.canvas_ready() && self.desktop()
    }
    pub(super) fn canvas_ready(&self) -> bool {
        self.pane == Pane::Design
            && self.prepared.is_some()
            && !self.original
            && !self.legacy
            && self.form.is_none()
    }
    pub(in super::super) fn close_canvas(&mut self) {
        self.expanded = false;
    }
}

impl Sheet {
    pub(super) fn timeline_toggle(&self, mut bar: Div, ws: &Workspace, cx: &Context<Self>) -> Div {
        if ws.pane == Pane::Motion
            && ws.advanced
            && ws
                .rows
                .iter()
                .flatten()
                .any(|b| matches!(b.action, Action::Timeline))
        {
            let owner = cx.entity();
            bar = bar.child(
                button(
                    "studio-motion-timeline",
                    t("game.timeline.view_days"),
                    ws.motion_tool == MotionTool::Timeline,
                )
                .off(self.busy)
                .on_press(move |_, w, cx| {
                    owner.update(cx, |ed, cx| ed.invoke(Action::Timeline, w, cx))
                }),
            );
        }
        bar
    }

    pub(super) fn canvas_tools(
        &self,
        ws: &Workspace,
        active: Option<&geometry::Placed<'_>>,
        cx: &Context<Self>,
    ) -> Div {
        let mut row = h_flex().w_full().flex_wrap().gap_1().items_center();
        for (id, name, pressed, key) in [
            ("canvas-focus", "addons.lab.canvas", ws.expanded, "f"),
            ("canvas-guides", "addons.lab.grid", ws.guides, "g"),
        ] {
            let owner = cx.entity();
            let mut tool = CapsuleBtn::icon_only(
                id,
                if key == "g" { I::Grid3x3 } else { I::Monitor },
                t(name),
            )
            .debug(id);
            tool.toggled = Some(pressed);
            row = row.child(
                tool.off(self.busy)
                    .tip(format!("{} · {}", t(name), key.to_uppercase()).into())
                    .on_press(move |_, w, cx| {
                        owner.update(cx, |ed, cx| {
                            ed.canvas_key(key, w, cx);
                        });
                    }),
            );
        }
        if (ws.expanded || ws.guides)
            && let Some(p) = active
        {
            let r = p.rect;
            row = row.child(muted(
                cx,
                format!(
                    "{} · X {:.2}  Y {:.2}  ·  {:.2} × {:.2} rem",
                    commands::label(p.kind),
                    r.x,
                    r.y,
                    r.width,
                    r.height
                ),
            ));
        }
        row
    }

    pub(in super::super) fn leave_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(s) = &self.studio else { return false };
        if s.trying || self.busy {
            return false;
        }
        if s.pane == Page::Looks && s.look.market {
            self.toggle_market(w, cx);
            return true;
        }
        if s.pane == Page::Layout && s.work.expanded {
            return self.canvas_key("f", w, cx);
        }
        false
    }

    pub(super) fn canvas_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(s) = &mut self.studio else {
            return false;
        };
        let ws = &mut s.work;
        if self.busy || s.trying || s.pane != Page::Layout || !ws.canvas_ready() {
            return false;
        }
        match key {
            "f" | "escape" | "backspace" | "enter" | "space" => {
                ws.expanded = !ws.expanded;
                ws.cursor = None;
                ws.reveal.set(true);
                if ws.area(w).is_some() {
                    ws.show_area(Area::Canvas);
                }
            }
            "g" => ws.guides = !ws.guides,
            "left" | "right" | "up" | "down" => {
                let mut ids = Vec::new();
                if let Some(doc) = ws
                    .surface
                    .and_then(|surface| self.session.current().scenes.get(surface.id))
                    .and_then(|s| s.composition.as_ref())
                {
                    doc.root.visit(&mut |n, _| {
                        if !n.kind.container() {
                            ids.push(n.id.clone());
                        }
                    });
                }
                let n = ids.len();
                if n == 0 {
                    return true;
                }
                let at = ids.iter().position(|id| *id == ws.selected);
                let step = if matches!(key, "left" | "up") {
                    n - 1
                } else {
                    1
                };
                if let Some(id) = ids.get(at.map_or(0, |i| (i + step) % n)) {
                    self.invoke(Action::Pick(id.clone()), w, cx);
                }
                return true;
            }
            _ => return false,
        }
        s.focus.focus(w, cx);
        cx.notify();
        true
    }

    pub(in super::super) fn nudge(
        &mut self,
        key: &str,
        large: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = &self.studio else { return false };
        let ws = &s.work;
        if !ws.canvas_ready() || s.trying || !matches!(key, "up" | "down" | "left" | "right") {
            return false;
        }
        let Some(doc) = ws
            .surface
            .and_then(|surface| self.session.current().scenes.get(surface.id))
            .and_then(|s| s.composition.as_ref())
        else {
            return false;
        };
        let Some(parent) = doc.root.parent_of(&ws.selected) else {
            return false;
        };
        let Some(node) = doc.root.find(&ws.selected) else {
            return false;
        };
        let previous = matches!(key, "left" | "up");
        let edit = if parent.kind == Kind::Stack {
            let def = node
                .component
                .as_ref()
                .and_then(|k| doc.components.get(k))
                .filter(|_| ws.shared);
            let target = def.map_or(node, |d| &d.root);
            let mut style = target.variant_style(ws.variant.as_deref());
            let base = target.style.overlay(style);
            let delta = if previous { -1. } else { 1. } * if large { 1. } else { 0.125 };
            let shift = |offset: Option<f32>| Some((offset.unwrap_or(0.) + delta).clamp(-32., 32.));
            if matches!(key, "left" | "right") {
                style.offset_x = shift(base.offset_x);
            } else {
                style.offset_y = shift(base.offset_y);
            }
            variants::change(ws.variant.as_deref(), style, def.is_some())
        } else {
            if ws.variant.is_some()
                || ws.shared
                || !ws.prepared.as_ref().is_some_and(|p| p.doc.board_enabled())
                    && !ws
                        .surface
                        .and_then(|s| s.template())
                        .is_some_and(|t| t.allows_reorder())
            {
                return false;
            }
            let Some(index) = parent.children.iter().position(|p| p.id == ws.selected) else {
                return false;
            };
            if previous {
                let Some(prev) = index.checked_sub(1).and_then(|i| parent.children.get(i)) else {
                    return true;
                };
                Edit::Before(prev.id.clone())
            } else {
                let Some(next) = parent.children.get(index + 1) else {
                    return true;
                };
                Edit::After(next.id.clone())
            }
        };
        self.invoke(Action::Change(edit), w, cx);
        true
    }
}

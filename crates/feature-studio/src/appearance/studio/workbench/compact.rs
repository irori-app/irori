//! Display one area at a time when the canvas and controls cannot sit side by side.
//! The command model, selected block and undo stack are shared with the wide layout.
use super::*;
use gpui_kit::{Div, ScrollHandle};

pub(super) const WIDE_REM: f32 = 59.;
// Keep room for the modal chrome, menu and at least the minimum canvas height.
pub(super) const MIN_HEIGHT_REM: f32 = 28.;
const TREE: usize = MENU_ROWS;
const FIRST_FIELD: usize = TREE + 1;

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Area {
    Tree,
    #[default]
    Canvas,
    Inspector,
}

#[derive(Default)]
pub(super) struct Compact {
    area: Area,
    tree_scroll: ScrollHandle,
    field: Option<(usize, usize)>,
    tree: Option<(usize, usize)>,
    pub(super) reveal: std::cell::Cell<bool>,
}

impl Area {
    pub(super) fn includes(self, row: usize) -> bool {
        row < TREE
            || match self {
                Self::Tree => row == TREE,
                Self::Inspector => row >= FIRST_FIELD,
                Self::Canvas => false,
            }
    }

    fn step(self, next: bool) -> Self {
        match (self, next) {
            (Self::Tree, true) | (Self::Inspector, false) => Self::Canvas,
            (Self::Canvas, true) | (Self::Tree, false) => Self::Inspector,
            _ => Self::Tree,
        }
    }
}

impl Workspace {
    pub(super) fn area(&self, w: &Window) -> Option<Area> {
        if !self.advanced || self.prepared.is_none() || self.rows.len() <= FIRST_FIELD {
            return None;
        }
        let size = crate::host::style::visible_size(w);
        if size.width / w.rem_size() >= WIDE_REM && size.height / w.rem_size() >= MIN_HEIGHT_REM {
            return None;
        }
        // A resize must never hide the current controller target.
        Some(match self.cursor {
            Some((TREE, _)) => Area::Tree,
            Some((r, _)) if r >= FIRST_FIELD => Area::Inspector,
            _ => self.compact.area,
        })
    }

    pub(super) fn scroller(&self, area: Option<Area>) -> (&ScrollHandle, usize) {
        match area {
            Some(Area::Tree) => (&self.compact.tree_scroll, TREE),
            Some(Area::Inspector) => (&self.inspector_scroll, FIRST_FIELD),
            _ => (&self.inspector_scroll, MENU_ROWS),
        }
    }

    fn tree_cursor(&self) -> Option<(usize, usize)> {
        let tree = self.rows.get(TREE)?;
        Some((TREE, tree.iter().position(|b| b.active)?))
    }

    pub(super) fn show_area(&mut self, area: Area) {
        if let Some((r, _)) = self.cursor {
            if r == TREE {
                self.compact.tree = self.cursor;
            } else if r >= FIRST_FIELD {
                self.compact.field = self.cursor;
            }
        }
        self.compact.area = area;
        self.cursor = match area {
            Area::Canvas => None,
            Area::Tree => self.compact.tree.or_else(|| self.tree_cursor()),
            Area::Inspector => self.compact.field.or(Some((FIRST_FIELD, 0))),
        }
        .filter(|&(r, c)| self.rows.get(r).is_some_and(|row| c < row.len()))
        .map(|position| self.visible_field(position));
        if area != Area::Canvas {
            self.play.set(Play::Stop);
        }
        self.compact.reveal.set(true);
        self.reveal_command.set(true);
    }

    pub(super) fn areas(&self, active: Area, busy: bool, cx: &Context<Sheet>) -> Div {
        let mut tabs = h_flex().w_full().flex_wrap().gap_1();
        for (area, id, key) in [
            (Area::Tree, "scene-components", "addons.scene.components"),
            (Area::Canvas, "scene-canvas", "addons.scene.canvas"),
            (
                Area::Inspector,
                "scene-inspector-tab",
                "addons.scene.inspector",
            ),
        ] {
            let label = t(key);
            let hint = format!("{label} · PgUp / PgDn").into();
            tabs = tabs.child(
                button(id, label, active == area)
                    .md()
                    .off(busy)
                    .tip_a11y(hint)
                    .on_press(cx.listener(move |ed, _, w, cx| {
                        if let Some(s) = &mut ed.studio {
                            s.work.show_area(area);
                            s.focus.focus(w, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        if active == Area::Canvas && self.play.get() != Play::Stop {
            tabs = tabs.child(
                button("scene-stop", t("bigpicture.action.stop"), false)
                    .md()
                    .off(busy)
                    .on_press(
                        cx.listener(|ed, _, w, cx| ed.invoke(Action::Play(Play::Stop), w, cx)),
                    ),
            );
        }
        if active == Area::Inspector
            && let Some(block) = self
                .rows
                .get(TREE)
                .and_then(|line| line.iter().find(|b| b.active))
        {
            tabs = tabs.child(
                button(
                    "scene-current-block",
                    format!("{}  ▾", block.label).into(),
                    false,
                )
                .md()
                .off(busy)
                .tip_a11y(t("addons.scene.components"))
                .on_press(cx.listener(|ed, _, w, cx| {
                    if let Some(s) = &mut ed.studio {
                        s.work.show_area(Area::Tree);
                        s.focus.focus(w, cx);
                        cx.notify();
                    }
                })),
            );
        }
        tabs
    }
}

impl Workspace {
    pub(super) fn sync_selection(&mut self) {
        self.compact.tree = self.tree_cursor();
        self.compact.field = None;
        if self.cursor.is_some_and(|(r, _)| r == TREE) {
            self.cursor = self.compact.tree;
        }
    }

    pub(super) fn compact_key(&mut self, key: &str, w: &Window) -> bool {
        let Some(area) = self.area(w) else {
            return false;
        };
        if self.cursor.is_none()
            && matches!(key, "enter" | "space")
            && self.play.get() != Play::Stop
        {
            self.play.set(Play::Stop);
            return true;
        }
        if key == "up" && self.cursor.is_none() {
            self.cursor = self
                .rows
                .get(TREE - 1)
                .map(|line| (TREE - 1, line.iter().position(|b| b.active).unwrap_or(0)));
            self.reveal_command.set(true);
            return true;
        }
        let dest = match key {
            "pageup" | "pagedown" => area.step(key == "pagedown"),
            "enter" | "space" | "down" if self.cursor.is_none() => Area::Inspector,
            "left" | "right" if self.cursor.is_none() => Area::Tree,
            _ => return false,
        };
        self.show_area(dest);
        true
    }
}

impl Sheet {
    pub(in super::super) fn work_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = &mut self.studio else {
            return false;
        };
        let ws = &mut s.work;
        if ws.canvas_ready() && (matches!(key, "f" | "g") || ws.expanded) {
            return self.canvas_key(key, w, cx);
        }
        let count = ws.rows.len();
        if count == 0 {
            return false;
        }
        if ws.cursor.is_none()
            && ws.actual_size
            && ws.area(w) == Some(Area::Canvas)
            && let Some((dx, dy)) = match key {
                "left" => Some((-1, 0)),
                "right" => Some((1, 0)),
                "up" => Some((0, -1)),
                "down" => Some((0, 1)),
                _ => None,
            }
        {
            self.invoke(Action::Pan(dx, dy), w, cx);
            return true;
        }
        if ws.compact_key(key, w) {
            s.focus.focus(w, cx);
            cx.notify();
            return true;
        }
        let (mut row, mut col) = ws.cursor.unwrap_or((0, 0));
        let Some(line) = ws.rows.get(row) else {
            return false;
        };
        let n = line.len();
        match key {
            "up" | "down" => {
                row = ws.next_field(row, key == "up");
                col = ws
                    .rows
                    .get(row)
                    .map_or(0, |r| col.min(r.len().saturating_sub(1)));
            }
            "left" | "right" if n > 0 => col = (col + if key == "left" { n - 1 } else { 1 }) % n,
            "pageup" | "pagedown" => {
                row = if key == "pageup" {
                    0
                } else {
                    ws.next_field(0, true)
                };
                col = 0;
            }
            "enter" | "space" => {
                if let Some(option) = line.get(col) {
                    if option.read_only() {
                        return true;
                    }
                    if let Some(msg) = &option.error {
                        ws.problem = Some(msg.clone());
                        cx.notify();
                    } else {
                        let action = option.action.clone();
                        self.invoke(action, w, cx);
                    }
                }
                return true;
            }
            "backspace" => {
                self.history(false, w, cx);
                return true;
            }
            _ => return false,
        }
        let old = ws.area(w);
        ws.cursor = Some((row, col));
        ws.audition_tile(Some((row, col)), w, cx);
        let area = ws.area(w);
        if let Some(next) = area {
            ws.compact.area = next;
            if old != area {
                ws.play.set(Play::Stop);
                ws.compact.reveal.set(true);
            }
        }
        // GPUI can position a whole row before drawing. Reserve the second
        // pass for wrapped buttons or clipping by the outer viewport.
        let (scroll, start) = ws.scroller(area);
        // Detached rows reveal against their own scroll handles during prepaint.
        let detached = area.is_none()
            && (row == TREE && ws.advanced
                || matches!(
                    ws.rows.get(row).and_then(|r| r.first()).map(|b| &b.action),
                    Some(Action::Track(_))
                ));
        if !detached
            && let Some(index) = row.checked_sub(start)
            && let Some(bounds) = scroll.bounds_for_item(index)
            && bounds.size.height <= scroll.bounds().size.height
        {
            scroll.scroll_to_item(index);
        }
        ws.reveal_command.set(true);
        s.focus.focus(w, cx);
        cx.notify();
        true
    }
}

//! Transient desktop tools. Neither locks nor hover state belong in theme packs.
use super::*;
use crate::host::style::KeyboardFocusable as _;
use gpui_kit::{
    Div, StatefulInteractiveElement as _, WeakEntity,
    component::{Icon, Sizable as _},
};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Tools {
    pub tree_hidden: bool,
    pub inspector_hidden: bool,
    pub hover: Option<String>,
    pub floating: bool,
    pub duplicate: bool,
    pub remove: bool,
    locks: BTreeSet<(&'static str, String)>,
}

#[derive(Clone, Copy)]
enum Tool {
    Lock,
    Eye,
    Reset,
    Duplicate,
    Remove,
    Align,
    Dismiss,
}

impl Workspace {
    pub(super) fn desktop(&self) -> bool {
        self.surface
            .is_some_and(|s| scenes::target(s.id) == PackTarget::Desktop)
    }
    pub(super) fn locked(&self, id: &str) -> bool {
        self.surface.is_some_and(|s| {
            self.tools
                .locks
                .iter()
                .any(|(screen, key)| *screen == s.id && key == id)
        })
    }
    pub(super) fn clear_screen_locks(&mut self) {
        if let Some(s) = self.surface {
            self.tools.locks.retain(|(screen, _)| *screen != s.id);
        }
    }
    fn toggle_lock(&mut self, id: &str) {
        let Some(s) = self.surface else { return };
        let key = (s.id, id.to_owned());
        if !self.tools.locks.remove(&key) {
            self.tools.locks.insert(key);
            self.marked.clear();
        }
        self.projection = Default::default();
        self.revision = self.revision.wrapping_add(1);
    }
    pub(super) fn blocked(&self, action: &Action, dropped: Option<&str>) -> bool {
        let id = dropped.unwrap_or(&self.selected);
        match action {
            Action::Align(..) => {
                self.locked(id)
                    || self.tools.locks.iter().any(|(screen, key)| {
                        self.surface.is_some_and(|s| s.id == *screen) && self.marked.contains(key)
                    })
            }
            Action::Change(Edit::Remove) => self.subtree_locked(id),
            Action::Change(Edit::Synchronize(rules)) => {
                rules.iter().any(|r| self.locked(&r.target))
            }
            Action::Change(_) | Action::Details => self.locked(id),
            Action::Mark(key) => self.locked(key),
            _ => false,
        }
    }
    fn root_node(&self) -> Option<&Node> {
        self.prepared.as_ref()?.doc.root.as_ref()
    }
    fn subtree_locked(&self, id: &str) -> bool {
        self.locked(id)
            || self.tools.locks.iter().any(|(screen, key)| {
                self.surface.is_some_and(|s| s.id == *screen)
                    && self
                        .root_node()
                        .and_then(|r| r.find(id))
                        .is_some_and(|n| n.find(key).is_some())
            })
    }
    fn hidden(&self, id: &str) -> Option<bool> {
        let template = self.surface?.template()?;
        let n = self.root_node()?.find(id)?;
        let mut required = false;
        n.visit(&mut |node, _| required |= template.essential().contains(&node.kind));
        if required
            || template.fixed_visibility(n.kind)
            || template == irori_packs::surfaces::Template::Dashboard
        {
            return None;
        }
        Some(
            n.style
                .overlay(n.variant_style(self.variant.as_deref()))
                .hidden
                == Some(true),
        )
    }

    pub(super) fn side_buttons(&self, mut bar: Div, cx: &Context<Sheet>) -> Div {
        for (left, hidden, icon, label, tag) in [
            (
                true,
                self.tools.tree_hidden,
                if self.tools.tree_hidden {
                    I::PanelLeft
                } else {
                    I::PanelLeftClose
                },
                "addons.scene.layers",
                "studio-toggle-tree",
            ),
            (
                false,
                self.tools.inspector_hidden,
                if self.tools.inspector_hidden {
                    I::PanelRightOpen
                } else {
                    I::SlidersHorizontal
                },
                "addons.scene.inspector",
                "studio-toggle-inspector",
            ),
        ] {
            let owner = cx.weak_entity();
            let hint = format!(
                "{} · {}",
                t(if hidden {
                    "settings.option.tray_icon.show"
                } else {
                    "settings.art.media_hide"
                }),
                t(label)
            );
            bar = bar.child(
                CapsuleBtn::icon_only(tag, icon, hint.into())
                    .debug(tag)
                    .on_press(move |_, w, cx| {
                        if let Some(view) = owner.upgrade() {
                            view.update(cx, |ed, cx| {
                                let Some(s) = ed.studio.as_mut() else { return };
                                let ws = &mut s.work;
                                if ed.busy || s.pane != Page::Layout || !ws.canvas_ready() {
                                    return;
                                }
                                let flag = if left {
                                    &mut ws.tools.tree_hidden
                                } else {
                                    &mut ws.tools.inspector_hidden
                                };
                                *flag = !*flag;
                                ws.cursor = None;
                                ws.tools.hover = None;
                                ws.reveal.set(true);
                                s.focus.focus(w, cx);
                                cx.notify();
                            })
                        }
                    }),
            );
        }
        bar
    }
    fn tool(
        &self,
        id: &str,
        tool: Tool,
        bar: bool,
        owner: &WeakEntity<Sheet>,
        cx: &App,
    ) -> AnyElement {
        let locked = self.locked(id);
        let (tag, key, icon, on) = match tool {
            Tool::Lock if locked => ("lock", "game.install.unlock", I::Lock, true),
            Tool::Lock => ("lock", "addons.label.lock", I::LockOpen, false),
            Tool::Eye if self.hidden(id) == Some(true) => {
                ("eye", "settings.option.tray_icon.show", I::EyeOff, true)
            }
            Tool::Eye => ("eye", "settings.art.media_hide", I::Eye, false),
            Tool::Duplicate => ("duplicate", "addons.scene.duplicate", I::Copy, false),
            Tool::Remove => (
                "delete",
                "addons.scene.block.library.categories.delete",
                I::Trash,
                false,
            ),
            Tool::Align => ("align", "addons.studio.align", I::ArrowLeftRight, false),
            Tool::Reset => ("reset", "settings.addons.action.reset", I::RotateCcw, false),
            Tool::Dismiss => ("dismiss", "settings.art.media_hide", I::X, false),
        };
        let tag = format!("studio-{}-{tag}-{id}", if bar { "quick" } else { "layer" });
        let owner = owner.clone();
        let id = id.to_owned();
        let ink = cx.theme().primary;
        let hint = t(key);
        let disabled = locked && !matches!(tool, Tool::Lock | Tool::Dismiss);
        h_flex()
            .justify_center()
            .rounded_md()
            .flex_shrink_0()
            .size(rems(if bar { 1.85 } else { 1.36 }))
            .text_color(if on { ink } else { cx.theme().muted_foreground })
            .child(Icon::new(icon).small())
            .id(ElementId::Name(tag.clone().into()))
            .role(gpui_kit::Role::Button)
            .debug_selector(move || tag.clone())
            .aria_label(hint.clone())
            .tooltip(move |w, cx| crate::host::tooltip::plain(hint.clone(), w, cx))
            .when(disabled, |d| d.opacity(0.5))
            .when(!disabled, |d| {
                d.keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |d| d.bg(ink.opacity(0.14)).text_color(ink))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        if let Some(v) = owner.upgrade() {
                            v.update(cx, |ed, cx| ed.direct_tool(&id, tool, w, cx))
                        }
                    })
            })
            .into_any_element()
    }
    pub(super) fn layer(
        &self,
        button: AnyElement,
        id: &str,
        view: &WeakEntity<Sheet>,
        cx: &App,
    ) -> AnyElement {
        let owner = view.clone();
        let key = id.to_owned();
        h_flex()
            .w_full()
            .min_w_0()
            .child(div().flex_1().min_w_0().child(button))
            .when(self.hidden(id).is_some() && !self.shared, |d| {
                d.child(self.tool(id, Tool::Eye, false, view, cx))
            })
            .child(self.tool(id, Tool::Lock, false, view, cx))
            .id(ElementId::Name(format!("studio-layer-tools-{id}").into()))
            .on_hover(move |over, _, cx| {
                if let Some(v) = owner.upgrade() {
                    v.update(cx, |ed, cx| {
                        let Some(s) = &mut ed.studio else { return };
                        let hover = &mut s.work.tools.hover;
                        if *over {
                            *hover = Some(key.clone());
                        } else if hover.as_ref() == Some(&key) {
                            *hover = None;
                        } else {
                            return;
                        }
                        cx.notify();
                    })
                }
            })
            .into_any_element()
    }

    pub(super) fn toolbar(&self, cx: &Context<Sheet>) -> Div {
        let owner = cx.weak_entity();
        let id = &self.selected;
        let add = |t| self.tool(id, t, true, &owner, cx);
        let mut bar = h_flex()
            .p_1()
            .rounded_lg()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_md()
            .debug_selector(|| "studio-floating-tools".into());
        if !self.locked(id) {
            if self.tools.duplicate {
                bar = bar.child(add(Tool::Duplicate))
            }
            if self.alignment().is_some() {
                bar = bar.child(add(Tool::Align))
            }
            if self.hidden(id).is_some() {
                bar = bar.child(add(Tool::Eye))
            }
            if self
                .root_node()
                .and_then(|r| r.find(id))
                .is_some_and(|n| n.variant_style(self.variant.as_deref()) != Style::default())
            {
                bar = bar.child(add(Tool::Reset))
            }
            if self.tools.remove && !self.subtree_locked(id) {
                bar = bar.child(add(Tool::Remove))
            }
        }
        bar.child(add(Tool::Lock)).child(add(Tool::Dismiss))
    }
    fn alignment(&self) -> Option<Action> {
        let row = self.rows.iter().find(|r| {
            r.first()
                .is_some_and(|b| b.visual == Some(visual::Field::Align))
        })?;
        let start = row.iter().position(|b| b.active).map_or(0, |i| i + 1);
        row.iter()
            .cycle()
            .skip(start)
            .take(row.len())
            .find(|b| !b.active && b.error.is_none())
            .map(|b| b.action.clone())
    }
}
impl Sheet {
    fn direct_tool(&mut self, id: &str, tool: Tool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.studio.as_mut() else {
            return;
        };
        let ws = &mut s.work;
        if self.busy
            || s.trying
            || s.pane != Page::Layout
            || !ws.desktop()
            || !ws.advanced
            || !ws.canvas_ready()
        {
            return;
        }
        if matches!(tool, Tool::Lock | Tool::Dismiss) {
            if matches!(tool, Tool::Lock) {
                ws.toggle_lock(id)
            } else {
                ws.tools.floating = false
            }
            s.focus.focus(w, cx);
            cx.notify();
            return;
        }
        if ws.locked(id) || ws.shared {
            return;
        }
        let Some(node) = ws
            .surface
            .and_then(|surface| self.session.current().scenes.get(surface.id))
            .and_then(|scene| scene.composition.as_ref())
            .and_then(|doc| doc.root.find(id))
        else {
            return;
        };
        let v = ws.variant.as_deref();
        let action = match tool {
            Tool::Eye => {
                let Some(hidden) = ws.hidden(id) else { return };
                let mut style = node.variant_style(v);
                style.hidden = Some(!hidden);
                Action::Change(variants::change(v, style, false))
            }
            Tool::Reset => Action::Change(variants::change(v, Style::default(), false)),
            Tool::Align => {
                let Some(a) = ws.alignment() else { return };
                a
            }
            Tool::Duplicate if ws.tools.duplicate => Action::Change(Edit::Duplicate),
            Tool::Remove if ws.tools.remove => Action::Change(Edit::Remove),
            _ => return,
        };
        let other = (ws.selected != id).then_some(id);
        self.invoke_on(action, other, w, cx);
    }
}

impl Sheet {
    pub(super) fn wheel_zoom(
        &mut self,
        e: &gpui_kit::ScrollWheelEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = &self.studio else { return };
        let ws = &s.work;
        if !e.modifiers.control
            || s.trying
            || s.pane != Page::Layout
            || !ws.desktop()
            || !ws.canvas_ready()
            || cx.has_active_drag()
        {
            return;
        }
        let delta = f32::from(e.delta.pixel_delta(w.rem_size()).y);
        if delta == 0. {
            return;
        }
        let zoom = if delta > 0. {
            ws.zoom.saturating_add(5)
        } else {
            ws.zoom.saturating_sub(5)
        }
        .clamp(75, 250);
        cx.stop_propagation();
        if zoom != ws.zoom {
            self.invoke(Action::Zoom(zoom), w, cx);
        }
    }
}

impl Workspace {
    pub(super) fn floating(&self, visible: bool, cx: &Context<Sheet>) -> Option<AnyElement> {
        if !visible
            || !self.desktop()
            || !self.advanced
            || !self.canvas_ready()
            || self.shared
            || !self.tools.floating
        {
            return None;
        }
        let bar = h_flex()
            .absolute()
            .right_2()
            .bottom_2()
            .child(self.toolbar(cx));
        Some(if crate::host::style::reduce_motion(cx) {
            bar.into_any_element()
        } else {
            crate::host::motion::content_in("studio-floating", bar)
        })
    }
}
impl Sheet {
    pub(super) fn open_details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        let ws = &mut s.work;
        ws.form = ws
            .surface
            .and_then(|surface| self.session.current().scenes.get(surface.id))
            .and_then(|scene| scene.composition.as_ref())
            .and_then(|doc| details::Details::open(doc, &ws.selected, w, cx));
        cx.notify()
    }
}

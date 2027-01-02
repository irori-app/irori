//! Percentage-based stage editor shared by the local dashboard and theme project.
use gpui_kit::{
    App, AppContext as _, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    component::{ActiveTheme as _, h_flex, v_flex},
    div,
    prelude::FluentBuilder as _,
    relative, rems,
};
use irori_settings_schema::settings::widgets::*;
use irori_ui::{i18n::t, style::KeyboardFocusable as _};
use std::collections::{BTreeMap, BTreeSet};
type Cells = BTreeMap<Pane, [u8; 4]>;
type History = Vec<Option<Box<Stage>>>;

#[derive(Default)]
pub struct Designer {
    active: Option<Pane>,
    locked: BTreeSet<Pane>,
    group: BTreeSet<Pane>,
    snap: bool,
    undo: History,
    redo: History,
    rejected: bool,
}
#[derive(Clone, Copy)]
pub enum Change {
    Transition(Pane, Option<Transition>),
    Finish(Pane, PaneFinish),
    Pick(Pane),
    Lock(Pane),
    Group(Pane),
    Snap,
    Stack,
    Front(Pane),
    Undo,
    Redo,
    Transform(Pane, [i16; 4]),
}
fn title(p: Pane) -> SharedString {
    t(match p {
        Pane::Collection => "shell.nav.library",
        Pane::Banner => "addons.studio.banner",
        Pane::Top => "addons.widgets.top",
        Pane::Bottom => "addons.widgets.bottom",
        Pane::Left => "addons.widgets.left",
        Pane::Right => "addons.widgets.right",
    })
}
impl Designer {
    pub fn apply(&mut self, action: Change, panel: &mut Panel, initial: Cells) {
        self.rejected = false;
        let before = panel.desk.stage.clone();
        let mut next = before.clone().unwrap_or_default();
        if next.panes.is_empty() {
            next.panes = initial;
        }
        match action {
            Change::Pick(k) => {
                self.active = Some(k);
                return;
            }
            Change::Lock(k) => {
                if !self.locked.remove(&k) {
                    self.locked.insert(k);
                }
                return;
            }
            Change::Group(k) => {
                if !self.group.remove(&k) {
                    self.group.insert(k);
                }
                return;
            }
            Change::Snap => {
                self.snap = !self.snap;
                return;
            }
            Change::Undo | Change::Redo => {
                let (from, to) = if matches!(action, Change::Undo) {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                if let Some(entry) = from.pop() {
                    to.push(before);
                    panel.desk.stage = entry;
                }
                return;
            }
            Change::Finish(k, f) => {
                if f.material == Material::Native {
                    next.finishes.remove(&k);
                } else {
                    next.finishes.insert(k, f);
                }
            }
            Change::Transition(k, value) => {
                if let Some(t) = value {
                    next.transitions.insert(k, t);
                } else {
                    next.transitions.remove(&k);
                }
            }
            Change::Stack => next.overlap = !next.overlap,
            Change::Front(k) => {
                next.layers.retain(|p| *p != k);
                next.layers.push(k);
            }
            Change::Transform(k, delta) => {
                self.active = Some(k);
                for (&key, rect) in &mut next.panes {
                    if key != k && !(self.group.contains(&key) && self.group.contains(&k)) {
                        continue;
                    }
                    if self.locked.contains(&key) {
                        self.rejected = true;
                        return;
                    }
                    for (v, d) in rect.iter_mut().zip(delta) {
                        if d == 0 {
                            continue;
                        }
                        let n = i16::from(*v).saturating_add(d);
                        let n = if self.snap { (n + 2) / 5 * 5 } else { n };
                        *v = n.clamp(0, 100) as u8;
                    }
                }
            }
        }
        if before.as_deref() == Some(&next) {
            return;
        }
        panel.desk.stage = Some(next);
        if !panel.valid() {
            self.rejected = true;
            panel.desk.stage = before;
            return;
        }
        if self.undo.len() >= 40 {
            self.undo.remove(0);
        }
        self.undo.push(before);
        self.redo.clear();
    }
}
trait Dispatch: Fn(Change, &mut Window, &mut App) + Clone + 'static {}
impl<F: Fn(Change, &mut Window, &mut App) + Clone + 'static> Dispatch for F {}
fn chip<T: Copy + 'static>(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    selected: bool,
    action: T,
    send: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> gpui_kit::Stateful<Div> {
    chip_surface(id.into(), text.into(), selected, cx).on_click(move |_, w, cx| send(action, w, cx))
}

fn chip_surface(
    id: SharedString,
    text: SharedString,
    selected: bool,
    cx: &App,
) -> gpui_kit::Stateful<Div> {
    let accent = cx.theme().primary;
    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .keyboard_focusable(cx)
        .role(gpui_kit::Role::Button)
        .aria_label(text.clone())
        .flex()
        .items_center()
        .justify_center()
        .px_2()
        .min_h(rems(2.))
        .rounded_md()
        .cursor_pointer()
        .text_sm()
        .bg(if selected {
            accent.opacity(0.18)
        } else {
            cx.theme().secondary
        })
        .hover(move |s| s.bg(accent.opacity(0.25)))
        .child(text)
}

fn stepper(
    id: &str,
    label: String,
    action: impl Fn(i8) -> Change,
    send: impl Dispatch,
    cx: &App,
) -> Div {
    let mut field = h_flex().items_center().gap_1().child(label);
    for (step, glyph) in [(-1, "−"), (1, "+")] {
        field = field.child(chip(
            format!("{id}-{step}"),
            glyph,
            false,
            action(step),
            send.clone(),
            cx,
        ));
    }
    field
}
fn row() -> Div {
    h_flex().w_full().flex_wrap().items_center().gap_1()
}
#[derive(Clone)]
struct Drag {
    key: Pane,
    start: std::rc::Rc<std::cell::Cell<gpui_kit::Point<gpui_kit::Pixels>>>,
    size: std::rc::Rc<std::cell::Cell<gpui_kit::Size<gpui_kit::Pixels>>>,
    axis: u8,
}
impl Drag {
    fn delta(&self, w: &Window) -> [i16; 4] {
        let pos = w.mouse_position() - self.start.get();
        let x = (100. * (pos.x / self.size.get().width)).round() as i16;
        let y = (100. * (pos.y / self.size.get().height)).round() as i16;
        match self.axis {
            1 => [0, 0, x, 0],
            2 => [0, 0, 0, y],
            3 => [0, 0, x, y],
            _ => [x, y, 0, 0],
        }
    }
}
impl Render for Drag {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [x, y, a, b] = self.delta(w);
        div()
            .rounded_md()
            .bg(cx.theme().popover)
            .p_2()
            .child(format!("{}  {:+}%  {:+}%", title(self.key), x + a, y + b))
    }
}
impl Designer {
    pub fn render(
        &self,
        panel: &Panel,
        cells: Cells,
        col: f32,
        send: impl Fn(Change, &mut Window, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Div {
        let mut stage = panel.desk.stage.clone().unwrap_or_default();
        stage.panes = cells;
        let k = self
            .active
            .filter(|p| stage.panes.contains_key(p))
            .unwrap_or(Pane::Collection);
        let dispatch = send.clone();
        let size = std::rc::Rc::new(std::cell::Cell::new(gpui_kit::Size::default()));
        let measure = size.clone();
        let accent = cx.theme().primary;
        let mut screen = div()
            .id("pane-canvas")
            .relative()
            .w_full()
            .h(rems((col * 0.48).clamp(12., 22.)))
            .bg(cx.theme().secondary.opacity(0.45))
            .rounded_lg()
            .child(
                gpui_kit::canvas(move |b, _, _| measure.set(b.size), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_drop(move |d: &Drag, w, cx| dispatch(Change::Transform(d.key, d.delta(w)), w, cx));
        let mut layers = row();
        for key in stage.ordered() {
            let [x, y, w, h] = stage.panes[&key];
            let r = |v| relative(f32::from(v) / 100.);
            let dispatch = send.clone();
            let drag = |axis| Drag {
                key,
                start: Default::default(),
                size: size.clone(),
                axis,
            };
            let begin = |d: &Drag, _, w: &mut Window, cx: &mut App| {
                d.start.set(w.mouse_position());
                cx.new(|_| d.clone())
            };
            let active = k == key;
            let mut block = v_flex()
                .id(format!("pane-{key:?}"))
                .absolute()
                .left(r(x))
                .top(r(y))
                .w(r(w))
                .h(r(h))
                .items_center()
                .justify_center()
                .overflow_hidden()
                .rounded_lg()
                .border_1()
                .border_color(if active { accent } else { cx.theme().border })
                .bg(if active {
                    accent.opacity(0.18)
                } else {
                    cx.theme().secondary
                })
                .text_sm()
                .child(title(key))
                .cursor_pointer()
                .on_click(move |_, w, cx| dispatch(Change::Pick(key), w, cx));
            if !self.locked.contains(&key) {
                block = block.on_drag(drag(0), begin);
                if active {
                    for axis in 1..=3 {
                        block = block.child(
                            div()
                                .id(("grip", axis as usize))
                                .absolute()
                                .size(rems(1.25))
                                .rounded_md()
                                .bg(accent)
                                .text_color(cx.theme().primary_foreground)
                                .when(axis != 2, |d| d.right_0())
                                .when(axis != 1, |d| d.bottom_0())
                                .child(["", "↔", "↕", "⤡"][axis as usize])
                                .on_drag(drag(axis), begin),
                        );
                    }
                }
            }
            screen = screen.child(block);
            layers = layers.child(chip(
                format!("layer-{key:?}"),
                title(key),
                active,
                Change::Pick(key),
                send.clone(),
                cx,
            ));
        }
        let mut tools = row();
        for (id, label, on, change) in [
            ("snap", t("addons.compose.snap"), self.snap, Change::Snap),
            (
                "stack",
                t("addons.scene.stack"),
                stage.overlap,
                Change::Stack,
            ),
            (
                "lock",
                t("addons.label.lock"),
                self.locked.contains(&k),
                Change::Lock(k),
            ),
            (
                "group",
                t("addons.scene.wrap"),
                self.group.contains(&k),
                Change::Group(k),
            ),
            (
                "front",
                format!("{} ↑", t("addons.scene.layer")).into(),
                false,
                Change::Front(k),
            ),
            ("undo", "↶".into(), false, Change::Undo),
            ("redo", "↷".into(), false, Change::Redo),
        ] {
            tools = tools.child(chip(
                format!("pane-{id}"),
                label,
                on,
                change,
                send.clone(),
                cx,
            ));
        }
        let mut values = row();
        for (i, name) in ["X", "Y", "↔", "↕"].into_iter().enumerate() {
            values = values.child(stepper(
                &format!("axis-{i}"),
                format!("{name} {}%", stage.panes[&k][i]),
                |sign| {
                    let mut delta = [0; 4];
                    delta[i] = i16::from(sign) * if self.snap { 5 } else { 1 };
                    Change::Transform(k, delta)
                },
                send.clone(),
                cx,
            ));
        }
        v_flex()
            .w_full()
            .gap_2()
            .child(layers)
            .child(screen)
            .child(values)
            .child(tools)
            .child(motion::pane(&stage, k, send.clone(), cx))
            .child(finish::controls(&stage, k, send.clone(), cx))
            .when(self.rejected, |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(t("addons.scene.overlap")),
                )
            })
    }
}

mod finish;
mod motion;
pub mod templates;
#[cfg(test)]
mod tests;

pub fn card_controls(
    s: Shelf,
    send: impl Fn(Shelf, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    use CardFormat as C;
    use GameImage as G;
    let mut formats = row();
    for (format, label) in [
        (C::Auto, t("ui.media.auto")),
        (C::Square, "1 × 1".into()),
        (C::Wide, "2 × 1".into()),
        (C::Portrait, "1 × 2".into()),
        (C::Large, "2 × 2".into()),
        (C::Hero, "3 × 2".into()),
        (C::Round, t("addons.stage.round")),
    ] {
        formats = formats.child(chip(
            format!("card-{format:?}"),
            label,
            format == s.format,
            Shelf { format, ..s },
            send.clone(),
            cx,
        ));
    }
    let mut images = row();
    for (artwork, label) in [
        (G::Auto, "ui.media.auto"),
        (G::Icon, "library.edit.slot.icon"),
        (G::Logo, "library.edit.slot.logo"),
        (G::Square, "library.edit.slot.square"),
        (G::Banner, "addons.studio.banner"),
        (G::Cover, "library.edit.slot.cover"),
        (G::Text, "addons.studio.text"),
    ] {
        images = images.child(chip(
            format!("card-art-{artwork:?}"),
            t(label),
            artwork == s.artwork,
            Shelf { artwork, ..s },
            send.clone(),
            cx,
        ));
    }
    v_flex()
        .gap_2()
        .child(t("library.look.tab.cards"))
        .child(formats)
        .child(images)
        .child(motion::cards(s, send.clone(), cx))
        .child(
            row()
                .child(chip(
                    "card-matte",
                    format!("{} · {}", t("addons.scene.inset"), s.matte),
                    s.matte != 0,
                    Shelf {
                        matte: (s.matte + 1) % 5,
                        ..s
                    },
                    send.clone(),
                    cx,
                ))
                .child(chip(
                    "card-installed",
                    t("addons.label.installed"),
                    s.installed,
                    Shelf {
                        installed: !s.installed,
                        ..s
                    },
                    send,
                    cx,
                )),
        )
}

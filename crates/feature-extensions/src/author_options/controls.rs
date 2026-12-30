use super::wheel::COLORS;
use super::*;
use gpui_kit::prelude::FluentBuilder as _;
use irori_addon_options::{Field, Target};

const PAGE: usize = 3;

fn cycle(i: usize, n: usize, delta: i32) -> usize {
    (i as i32 + delta).rem_euclid(n.max(1) as i32) as usize
}

fn adjust_digit(value: &Value, digit: usize, delta: i32) -> Option<Value> {
    let mut hex = value.as_str()?.to_owned();
    let n = hex.chars().nth(digit)?.to_digit(16)?;
    let next = cycle(n as usize, 16, delta);
    hex.replace_range(digit..digit + 1, &format!("{next:X}"));
    Some(Value::String(hex))
}

fn step(control: &Control, current: &Value, delta: i32) -> Option<Value> {
    match control {
        Control::Toggle { .. } => Some(Value::Bool(!current.as_bool()?)),
        Control::Number { min, max, step, .. } => {
            let n = i32::try_from(current.as_i64()?).ok()?;
            let value = (n + delta * step).clamp(*min, *max);
            (value != n).then(|| Value::from(value))
        }
        Control::Select { choices, .. } => {
            let i = choices
                .iter()
                .position(|c| Some(c.value.as_str()) == current.as_str())?;
            choices
                .get(cycle(i, choices.len(), delta))
                .map(|c| Value::String(c.value.clone()))
        }
        Control::Color { .. } => {
            let color = current.as_str()?;
            let i = COLORS
                .iter()
                .position(|s| s.eq_ignore_ascii_case(color))
                .map_or(if delta < 0 { COLORS.len() - 1 } else { 0 }, |i| {
                    cycle(i, COLORS.len(), delta)
                });
            COLORS.get(i).map(|s| Value::String((*s).to_owned()))
        }
    }
}

// Numeric controls persist integers. Present the same units as the author
// inspector without changing the value passed to an extension or a profile.
fn number(target: Target, n: i64) -> String {
    match target {
        Target::Border => format!("{:.2} px", n as f64 / 100.),
        Target::Typography | Target::Opacity => format!("{n}%"),
        _ => n.to_string(),
    }
}

fn display(f: &Field, value: &Value) -> SharedString {
    match &f.control {
        Control::Number { .. } => value
            .as_i64()
            .map(|n| number(f.target, n))
            .unwrap_or_else(|| value.to_string())
            .into(),
        Control::Toggle { .. } => {
            if value.as_bool() == Some(true) {
                t("settings.common.on")
            } else {
                t("settings.controller_map.overview.off")
            }
        }
        Control::Select { choices, .. } => choices
            .iter()
            .find(|c| Some(c.value.as_str()) == value.as_str())
            .map(|c| c.label.resolve(&language()).to_owned().into())
            .unwrap_or_default(),
        Control::Color { .. } => value.as_str().unwrap_or_default().to_owned().into(),
    }
}

#[derive(Clone, Copy)]
enum Action {
    Step(i32),
    Reset,
    Pick,
    Page(i32),
}

impl Editor {
    pub(super) fn set(
        &mut self,
        ix: usize,
        value: Option<Value>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let Some(f) = self.subject.schema.fields.get(ix) else {
            return;
        };
        if let Err(e) = self.draft.set(f, value) {
            tracing::warn!("invalid control: {e:#}");
            return;
        }
        self.index = ix;
        cx.notify();
        w.refresh();
    }
    fn act(&mut self, ix: usize, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let fields = &self.subject.schema.fields;
        let Some(f) = fields.get(ix) else { return };
        self.focus.focus(w, cx);
        if self.index != ix || !matches!(action, Action::Step(_)) {
            self.digit = 0;
        }
        self.index = ix;
        match action {
            Action::Page(delta) => {
                self.index = PAGE * cycle(ix / PAGE, fields.len().div_ceil(PAGE), delta)
            }
            Action::Reset => self.set(ix, None, w, cx),
            Action::Pick if matches!(f.control, Control::Color { .. }) => self.color(ix, w, cx),
            Action::Pick => self.act(ix, Action::Step(1), w, cx),
            Action::Step(delta) => {
                let value = self.effective(f);
                let next = if self.digit > 0 && matches!(f.control, Control::Color { .. }) {
                    adjust_digit(&value, self.digit, delta)
                } else {
                    step(&f.control, &value, delta)
                };
                if let Some(v) = next {
                    self.set(ix, Some(v), w, cx);
                }
            }
        }
        cx.notify();
    }
    fn is_color(&self) -> bool {
        self.subject
            .schema
            .fields
            .get(self.index)
            .is_some_and(|f| matches!(f.control, Control::Color { .. }))
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let mods = &e.keystroke.modifiers;
        let count = self.subject.schema.fields.len();
        if self.saving {
            return;
        }
        match key {
            "enter" if mods.control => self.act(self.index, Action::Reset, w, cx),
            _ if mods.modified() => return,
            "up" | "down" => {
                self.digit = 0;
                self.index = cycle(self.index, count, if key == "up" { -1 } else { 1 });
                self.focus.focus(w, cx);
                cx.notify();
            }
            "left" | "right" => self.act(
                self.index,
                Action::Step(if key == "left" { -1 } else { 1 }),
                w,
                cx,
            ),
            "pageup" | "pagedown" if self.is_color() => {
                self.digit = cycle(self.digit, 7, if key == "pageup" { -1 } else { 1 });
                self.focus.focus(w, cx);
                cx.notify();
            }
            "pageup" | "pagedown" => self.act(
                self.index,
                Action::Page(if key == "pageup" { -1 } else { 1 }),
                w,
                cx,
            ),
            "backspace" | "delete" => self.act(self.index, Action::Reset, w, cx),
            "enter" if self.focus.is_focused(w) => self.save(w, cx),
            "space" if self.focus.is_focused(w) => self.act(self.index, Action::Pick, w, cx),
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn button(&self, ix: usize, action: Action, off: bool, cx: &Context<Self>) -> AnyElement {
        let (icon, key, tag) = match action {
            Action::Step(-1) => (I::ChevronLeft, "settings.stepper.decrease", "less"),
            Action::Step(_) => (I::ChevronRight, "settings.stepper.increase", "more"),
            Action::Page(-1) => (I::ChevronLeft, "ui.collections.previous", "prev"),
            Action::Page(_) => (I::ChevronRight, "ui.collections.next", "next"),
            Action::Reset => (I::RotateCcw, "settings.addons.action.reset", "reset"),
            Action::Pick => (I::Palette, "settings.common.edit", "edit"),
        };
        let id = format!("author-{tag}-{ix}");
        let view = cx.entity();
        let label = self
            .subject
            .schema
            .fields
            .get(ix)
            .map(|f| f.label.resolve(&language()))
            .unwrap_or_default();
        let tooltip = if matches!(action, Action::Page(_)) {
            t(key)
        } else {
            format!("{} · {}", label, t(key)).into()
        };
        CapsuleBtn::new(ElementId::Name(id.clone().into()), CapsuleBtnVariant::Ghost)
            .btn_icon(icon)
            .tip_a11y(tooltip)
            .debug(id)
            .off(self.saving || off)
            .on_press(move |_, w, cx| view.update(cx, |ed, cx| ed.act(ix, action, w, cx)))
            .into_any_element()
    }
}

impl Editor {
    fn row(&self, ix: usize, field: &Field, cx: &Context<Self>) -> AnyElement {
        let selected = ix == self.index;
        let theme = cx.theme();
        let label = field.label.resolve(&language()).to_owned();
        let value = self.effective(field);
        let shown = if selected && self.digit > 0 && self.is_color() {
            let mut label = display(field, &value).to_string();
            label.insert(self.digit + 1, ']');
            label.insert(self.digit, '[');
            SharedString::from(label)
        } else {
            display(field, &value)
        };
        let color = if matches!(field.control, Control::Color { .. }) {
            value.as_str().and_then(crate::slots_prefs::parse_seed_hex)
        } else {
            None
        };
        let mut info = match &field.control {
            Control::Number { min, max, .. } => format!(
                "{} … {}",
                number(field.target, i64::from(*min)),
                number(field.target, i64::from(*max))
            ),
            _ => String::new(),
        };
        if let Some(profile) = &self.subject.profile {
            let origin = t(if self.draft.overridden(field) {
                "settings.controller_map.games.profile_label"
            } else if profile.inherited.overridden(field) {
                "settings.addons.slots.inherited"
            } else {
                "settings.addons.slots.default_option"
            });
            info = if info.is_empty() {
                origin.to_string()
            } else {
                format!("{origin} · {info}")
            };
        }
        let aria = SharedString::from(format!("{label} · {shown} {info}"));
        let view = cx.entity();
        let value_area = h_flex()
            .id(("option-value", ix))
            .role(Role::Button)
            .aria_label(aria.clone())
            .flex_1()
            .min_w_0()
            .justify_center()
            .gap_2()
            .cursor_pointer()
            .when_some(color, |row, c| {
                row.child(
                    div()
                        .size(rems(1.1))
                        .rounded_full()
                        .border_1()
                        .border_color(theme.border)
                        .bg(c),
                )
            })
            .child(div().truncate().min_w_0().text_sm().child(shown))
            .on_click(move |_, w, cx| view.update(cx, |ed, cx| ed.act(ix, Action::Pick, w, cx)));
        let dirty = self.draft.overridden(field);
        let handle = cx.entity();
        v_flex()
            .id(("author-option", ix))
            .role(Role::Group)
            .aria_label(aria)
            .w_full()
            .min_w_0()
            .px_2()
            .py_1()
            .rounded_lg()
            .border_1()
            .border_color(if selected {
                theme.primary
            } else {
                theme.border
            })
            .when(selected, |row| row.bg(theme.primary.opacity(0.07)))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .id(("author-label", ix))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(label)
                            .on_click(move |_, w, cx| {
                                handle.update(cx, |ed, cx| {
                                    ed.index = ix;
                                    ed.digit = 0;
                                    ed.focus.focus(w, cx);
                                    cx.notify();
                                })
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(info),
                    )
                    .child(self.button(ix, Action::Reset, !dirty, cx)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .child(self.button(
                        ix,
                        Action::Step(-1),
                        step(&field.control, &value, -1).is_none(),
                        cx,
                    ))
                    .child(value_area)
                    .when(color.is_some(), |row| {
                        row.child(self.button(ix, Action::Pick, false, cx))
                    })
                    .child(self.button(
                        ix,
                        Action::Step(1),
                        step(&field.control, &value, 1).is_none(),
                        cx,
                    )),
            )
            .into_any_element()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fields = &self.subject.schema.fields;
        let start = self.index / PAGE * PAGE;
        let pages = fields.len().div_ceil(PAGE);
        v_flex()
            .id("author-fields")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(
                cx.listener(|ed, _: &gpui_kit::component::dialog::Confirm, w, cx| {
                    if ed.focus.is_focused(w) {
                        ed.save(w, cx);
                    }
                }),
            )
            .gap_2()
            .w_full()
            .min_w_0()
            .children(
                fields
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(PAGE)
                    .map(|(i, f)| self.row(i, f, cx)),
            )
            .when_some(self.subject.hints, |col, hints| {
                col.child(hints(cx, self.is_color()))
            })
            .when(pages > 1, |col| {
                col.child(
                    h_flex()
                        .justify_center()
                        .gap_3()
                        .child(self.button(self.index, Action::Page(-1), false, cx))
                        .child(
                            div()
                                .text_sm()
                                .child(format!("{} / {pages}", 1 + start / PAGE)),
                        )
                        .child(self.button(self.index, Action::Page(1), false, cx)),
                )
            })
    }
}

#[test]
fn desktop_option_units_preserve_extension_integers() {
    assert_eq!(number(Target::Border, 150), "1.50 px");
    assert_eq!(number(Target::Opacity, 75), "75%");
    assert_eq!(number(Target::Typography, 115), "115%");
    assert_eq!(number(Target::Setting, 150), "150");
}

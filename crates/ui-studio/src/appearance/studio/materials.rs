//! Desktop appearance controls use the same constraints and undo journal as the keyboard.
use super::*;
use crate::host::style::KeyboardFocusable as _;
use gpui_kit::{
    Div, StatefulInteractiveElement as _, Subscription,
    component::slider::{Slider, SliderEvent, SliderState},
};
use std::cell::Cell;

#[derive(Clone, Copy)]
enum Finish {
    Font(&'static str),
    Radius(u8),
    Lift(u8),
    Border(f32),
}
impl Finish {
    fn apply(self, d: &mut Design) {
        let desktop = &mut d.draft.desktop;
        match self {
            Self::Font(f) => desktop.font = f.into(),
            Self::Radius(r) => desktop.radius = r.into(),
            Self::Lift(l) => desktop.lift = l.into(),
            Self::Border(b) => desktop.border = b,
        }
    }
    fn active(self, d: &Design) -> bool {
        let a = &d.draft.desktop;
        match self {
            Self::Font(f) => a.font == f,
            Self::Radius(r) => a.radius == f32::from(r),
            Self::Lift(l) => a.lift == f32::from(l),
            Self::Border(b) => a.border == b,
        }
    }
    fn label(self) -> SharedString {
        match self {
            Self::Font(f) => f.into(),
            Self::Radius(n) | Self::Lift(n) => format!("{n} px").into(),
            Self::Border(n) => format!("{n} px").into(),
        }
    }
    fn sample(self, cx: &App) -> Div {
        let color = cx.theme().foreground;
        let mut frame = h_flex().justify_center().h(rems(1.8)).w_full();
        if let Self::Font(font) = self {
            let family = match font {
                "mono" => crate::host::theme::MONO_FONT_FAMILY,
                "system" => ".SystemUIFont",
                "serif" if cfg!(target_os = "linux") => "Noto Serif",
                "serif" => "Georgia",
                _ => crate::host::theme::FONT_FAMILY,
            };
            return frame.font_family(family).text_lg().child("Aa");
        }
        let block = div()
            .w(rems(2.4))
            .h(rems(1.23))
            .rounded_sm()
            .bg(cx.theme().background)
            .border_1()
            .border_color(color.opacity(0.58));
        frame = frame.child(match self {
            Self::Radius(r) => block.rounded(rems(f32::from(r) / 42.)),
            Self::Border(b) => block.border(rems(b / 18.)),
            Self::Lift(l) => {
                let block = block.mb(rems(f32::from(l) / 22.)).bg(cx.theme().popover);
                match l {
                    0 => block,
                    1..=3 => block.shadow_sm(),
                    4..=6 => block.shadow_md(),
                    _ => block.shadow_lg(),
                }
            }
            _ => block,
        });
        frame
    }
}
struct Opacity {
    slider: Entity<SliderState>,
    pending: Rc<Cell<Option<f32>>>,
    _events: Subscription,
}
impl Sheet {
    fn update_material(
        &mut self,
        ix: usize,
        change: impl FnOnce(&mut Design),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = &mut self.studio else { return };
        if self.busy || s.trying || s.pane != Page::Desktop {
            return;
        }
        let mut next = self.session.current().clone();
        change(&mut next);
        if let Err(e) = next.check_options() {
            notify_error(t("settings.addons.target.desktop"), &e, w, cx);
            return;
        }
        s.index = ix;
        self.session.change(|d| *d = next);
        s.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn material(
        &self,
        ix: usize,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let draft = self.session.current();
        let samples = match key {
            Key::Font => ["irori", "system", "serif", "mono"].map(Finish::Font),
            Key::Radius => [0, 6, 12, 24].map(Finish::Radius),
            Key::Lift if draft.controls.contains_key(&Target::Lift) => {
                [0, 2, 4, 6].map(Finish::Lift)
            }
            Key::Lift => [0, 3, 6, 12].map(Finish::Lift),
            Key::Border => [0.5, 1., 2., 4.].map(Finish::Border),
            Key::Opacity => return Some(self.opacity_bar(ix, w, cx).into_any_element()),
            _ => return None,
        };
        let mut line = h_flex().w_full().gap_1().px_1();
        let accent = cx.theme().primary;
        for (i, value) in samples.into_iter().enumerate() {
            let owner = cx.weak_entity();
            let label = value.label();
            let active = value.active(draft);
            let tag = format!("studio-material-{ix}-{i}");
            line = line.child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .rounded_md()
                    .py_1()
                    .bg(if active {
                        accent.opacity(0.14)
                    } else {
                        cx.theme().secondary.opacity(0.54)
                    })
                    .child(value.sample(cx))
                    .child(div().max_w_full().truncate().text_xs().child(label.clone()))
                    .id(ElementId::Name(tag.clone().into()))
                    .role(gpui_kit::Role::Button)
                    .aria_label(format!("{} · {label}", key.title()))
                    .aria_selected(active)
                    .debug_selector(move || tag.clone())
                    .when(!self.busy, |d| {
                        d.keyboard_focusable(cx)
                            .cursor_pointer()
                            .hover(move |d| d.bg(accent.opacity(0.2)))
                            .on_click(move |_, w, cx| {
                                if let Some(owner) = owner.upgrade() {
                                    owner.update(cx, |ed, cx| {
                                        ed.update_material(ix, |d| value.apply(d), w, cx)
                                    })
                                }
                            })
                    }),
            );
        }
        Some(line.into_any_element())
    }

    fn opacity_bar(&self, ix: usize, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let current = (self.session.current().draft.desktop.opacity * 100.).round();
        let owner = cx.weak_entity();
        let state = w.use_keyed_state(("studio-opacity", cx.entity_id()), cx, |w, cx| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(30.)
                    .max(100.)
                    .step(1.)
                    .default_value(current)
            });
            let pending = Rc::new(Cell::new(None));
            let gesture = pending.clone();
            let events = cx.subscribe_in(&slider, w, move |_, _, event: &SliderEvent, w, cx| {
                let Some(owner) = owner.upgrade() else { return };
                owner.update(cx, |ed, cx| match event {
                    SliderEvent::Change(value) => {
                        gesture.set(Some(value.start()));
                        cx.notify();
                    }
                    SliderEvent::Release(value) => {
                        if gesture.take().is_some() {
                            let alpha = value.start().round().clamp(30., 100.) / 100.;
                            ed.update_material(ix, |d| d.draft.desktop.opacity = alpha, w, cx)
                        }
                    }
                })
            });
            Opacity {
                slider,
                pending,
                _events: events,
            }
        });
        let track = state.read(cx);
        let slider = track.slider.clone();
        let amount = track.pending.get().unwrap_or(current);
        if track.pending.get().is_none() && slider.read(cx).value().start() != current {
            slider.update(cx, |s, cx| s.set_value(current, w, cx))
        }
        h_flex()
            .w_full()
            .px_2()
            .gap_2()
            .debug_selector(|| "studio-opacity-bar".into())
            .child(
                div().flex_1().min_w_0().child(
                    Slider::new(&slider)
                        .w_full()
                        .disabled(self.busy)
                        .accessibility_label(Key::Opacity.title()),
                ),
            )
            .child(
                h_flex()
                    .justify_center()
                    .relative()
                    .rounded_md()
                    .overflow_hidden()
                    .w(rems(4.))
                    .h(rems(1.9))
                    .child(
                        gpui_kit::img(art::source(preview::sample(1).image(true)))
                            .absolute()
                            .inset_0()
                            .size_full(),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(cx.theme().background.opacity(amount / 100.)),
                    )
                    .child(div().text_sm().child(format!("{amount:.0}%"))),
            )
    }
}

//! Simulation width is local to the Studio. Dragging the slider only changes
//! viewport geometry. Keep the validated scene and the component tree alive.
use super::*;
use gpui_kit::{
    Subscription,
    component::slider::{Slider, SliderState},
};

pub(super) const MIN: u16 = 320;
pub(super) const MAX: u16 = 5120;

pub(super) fn range_hint() -> SharedString {
    crate::host::i18n::t_args(
        "addons.scene.width_input",
        &[("min", &MIN.to_string()), ("max", &MAX.to_string())],
    )
}

pub(super) fn steps(width: u16) -> Row {
    let label = t("addons.scene.preview_width");
    let step = |delta: i16| {
        let n = width.saturating_add_signed(delta).clamp(MIN, MAX);
        let mark = if delta < 0 { "−" } else { "+" };
        let value = format!("{mark}{}", delta.unsigned_abs());
        let mut b = OptionButton::new(value, Action::AdjustWidth(n), false);
        if n == width {
            b.error = Some(range_hint());
        }
        b.hint = Some(
            b.error
                .clone()
                .unwrap_or_else(|| format!("{label} · {n} px").into()),
        );
        b
    };
    let mut exact = OptionButton::new(format!("{width} px"), Action::ExactWidth, true);
    exact.hint = Some(format!("{label} · {width} px").into());
    vec![step(-16), step(-1), exact, step(1), step(16)]
}

pub(super) fn presets(width: u16, preset: Option<u16>) -> Row {
    let mut row = Vec::with_capacity(7);
    for size in [960u16, 1280, 1440, 1920, 2520, 2560, 3840] {
        let h = samples::height(size, None);
        let mut preset_button = OptionButton::new(
            size.to_string(),
            Action::Width(size),
            width == size && samples::height(width, preset) == h,
        );
        preset_button.hint = Some(format!("{size} × {h} px").into());
        row.push(preset_button);
    }
    row
}

impl State {
    pub(super) fn set_preview_width(&mut self, value: u16, preset: bool) {
        let ws = &mut self.work;
        if preset {
            ws.preset_width = Some(value);
        } else {
            ws.preset_width.get_or_insert(self.width);
        }
        self.width = value;
        for line in &mut ws.rows {
            match line.first().map(|b| &b.action) {
                Some(Action::AdjustWidth(_)) => *line = steps(value),
                Some(Action::Width(_)) => {
                    *line = presets(value, ws.preset_width);
                    break;
                }
                _ => {}
            }
        }
        ws.play.set(Play::Stop);
        ws.problem = None;
        ws.reveal.set(ws.actual_size);
    }
}

struct Track {
    slider: Entity<SliderState>,
    _events: Subscription,
}

pub(super) fn track(
    width: u16,
    busy: bool,
    w: &mut Window,
    cx: &mut Context<Sheet>,
) -> gpui_kit::Div {
    let owner = cx.weak_entity();
    let state = w.use_keyed_state(("preview-width", cx.entity_id()), cx, |w, cx| {
        let slider = cx.new(|_| {
            SliderState::new()
                // Each bound immediately updates the thumb. Raise the default max of 100 first.
                .max(f32::from(MAX))
                .min(f32::from(MIN))
                .step(1.)
                .default_value(f32::from(width))
        });
        // Observing changes includes assistive increment/decrement actions,
        // which set the thumb directly and do not generate pointer events.
        let events = cx.observe_in(&slider, w, move |_, slider, _, cx| {
            let value = slider.read(cx).value().start().round() as u16;
            let Some(view) = owner.upgrade() else { return };
            view.update(cx, |ed, cx| {
                if !ed.busy
                    && let Some(s) = &mut ed.studio
                    && s.pane == Page::Layout
                    && s.work.pane == Pane::Preview
                    && !s.work.legacy
                    && s.work.form.is_none()
                    && (MIN..=MAX).contains(&value)
                    && value != s.width
                {
                    s.set_preview_width(value, false);
                    cx.notify();
                }
            });
        });
        Track {
            slider,
            _events: events,
        }
    });
    let slider = state.read(cx).slider.clone();
    if slider.read(cx).value().start() != f32::from(width) {
        slider.update(cx, |s, cx| s.set_value(f32::from(width), w, cx));
    }
    div()
        .debug_selector(|| "scene-width-slider".into())
        .w_full()
        .h(rems(2.))
        .px_2()
        .flex()
        .items_center()
        .child(
            Slider::new(&slider)
                .w_full()
                .disabled(busy)
                .accessibility_label(t("addons.scene.preview_width")),
        )
}

impl State {
    pub(super) fn adjust_preview(
        &mut self,
        action: &Action,
        w: &mut Window,
        cx: &mut Context<Sheet>,
    ) -> bool {
        if self.work.pane == Pane::Preview
            && let Action::AdjustWidth(n) | Action::Width(n) = *action
        {
            self.set_preview_width(n.clamp(MIN, MAX), matches!(action, Action::Width(_)));
            self.work.reveal_command.set(true);
            self.focus.focus(w, cx);
            cx.notify();
            return true;
        }
        false
    }
}

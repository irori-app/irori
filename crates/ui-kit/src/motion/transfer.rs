//! Transfer meters sample the featured artwork's frames. They never ask for
//! animation frames of their own, even when several downloads update together.
use gpui_kit::base::{
    Progress,
    plot::{
        PathCache,
        shape::{Arc, ArcData},
    },
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, ElementId, Hsla, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window, canvas,
    div, relative, rems,
};
use std::f32::consts::TAU;
use std::time::Instant;

struct Glide {
    from: f32,
    to: f32,
    start: Instant,
}

impl Glide {
    fn sample(&mut self, target: f32, now: Instant, moving: bool) -> f32 {
        let t = (now.duration_since(self.start).as_secs_f32() / 0.18).min(1.);
        let current = self.to + (self.from - self.to) * (1. - t).powi(3);
        if !moving || target < self.to || target >= 100. {
            self.from = target;
            self.to = target;
            return target;
        }
        if target != self.to {
            self.from = current;
            self.to = target;
            self.start = now;
        }
        current
    }
}

fn displayed(id: ElementId, target: f32, moving: bool, window: &mut Window, cx: &mut App) -> f32 {
    let now = Instant::now();
    let animate = moving && !cx.reduce_motion() && window.is_window_active();
    window
        .use_keyed_state(id, cx, |_, _| Glide {
            from: target,
            to: target,
            start: now,
        })
        .update(cx, |state, _| state.sample(target, now, animate))
}

#[derive(IntoElement)]
pub struct TransferBar {
    pub id: ElementId,
    pub percent: Option<f32>,
    pub moving: bool,
}

impl RenderOnce for TransferBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = cx.theme().progress_bar;
        let target = self.percent.unwrap_or_default().clamp(0., 100.);
        let shown = displayed(self.id.clone(), target, self.moving, window, cx);
        let mut track = Progress::new(self.id.clone())
            .relative()
            .value(target)
            .indeterminate(self.percent.is_none())
            .w_full()
            .h(rems(0.44))
            .rounded_full()
            .overflow_hidden()
            .bg(color.opacity(0.2));
        if self.percent.is_some() {
            track = track.child(
                div()
                    .h_full()
                    .w(relative(shown / 100.))
                    .rounded_full()
                    .bg(color),
            );
        } else {
            // A centered or sweeping segment cannot be mistaken for byte progress.
            let left = if self.moving && window.is_window_active() && !cx.reduce_motion() {
                let origin = window.use_keyed_state(self.id, cx, |_, _| Instant::now());
                let phase = origin.read(cx).elapsed().as_secs_f32() * TAU / 1.8;
                0.375 - 0.375 * phase.cos()
            } else {
                0.375
            };
            track = track.child(
                div()
                    .absolute()
                    .left(relative(left))
                    .h_full()
                    .w(relative(0.25))
                    .rounded_full()
                    .bg(color.opacity(0.75)),
            );
        }
        track
    }
}

/// Cache the track and fill separately so only a changing arc needs tessellation.
pub fn transfer_ring(
    id: ElementId,
    percent: f32,
    color: Hsla,
    moving: bool,
    window: &mut Window,
    cx: &mut App,
) -> Progress {
    let target = percent.clamp(0., 100.);
    let shown = displayed(id.clone(), target, moving, window, cx);
    let paths = window.use_keyed_state(id.clone(), cx, |_, _| {
        (PathCache::default(), PathCache::default())
    });
    Progress::new(id)
        .value(target)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    let radius = f32::from(bounds.size.width.min(bounds.size.height)) * 0.5;
                    let arc = Arc::new()
                        .outer_radius(radius)
                        .inner_radius(radius - (radius * 0.3).min(5.));
                    paths.update(cx, |(track, fill), _| {
                        arc.paint_cached(
                            &ArcData::new(&(), 0, 100., 0., TAU),
                            color.opacity(0.2),
                            &bounds,
                            track,
                            window,
                        );
                        if shown > 0. {
                            arc.paint_cached(
                                &ArcData::new(&(), 1, shown, 0., TAU * shown / 100.),
                                color,
                                &bounds,
                                fill,
                                window,
                            );
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_glide_settles_and_snaps_on_pause_reset_and_finish() {
        let now = Instant::now();
        let mut s = Glide {
            from: 20.,
            to: 20.,
            start: now,
        };
        assert_eq!(s.sample(40., now, true), 20.);
        let mid = now + std::time::Duration::from_millis(90);
        assert!((20.0..40.0).contains(&s.sample(40., mid, true)));
        assert_eq!(s.sample(40., mid, false), 40.);
        assert_eq!(s.sample(0., mid, true), 0.);
        assert_eq!(s.sample(100., mid, true), 100.);
    }
}

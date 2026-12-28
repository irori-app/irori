//! Keep focus effects inside the same slot used for virtualization and input.
use super::ui::shadow;
use crate::{Colors, ResolvedFocusStyle};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, Div, InteractiveElement as _, ParentElement as _, SharedString,
    SpringAnimation, Stateful, Styled as _, div, rems,
};
use irori_ui::motion::HOVER_SPRING;

#[derive(Clone, Copy)]
pub struct CoverFrame {
    pub width: f32,
    pub ratio: f32,
    pub gap: f32,
    pub slot_scale: f32,
    pub can_expand: bool,
    pub focused: bool,
    pub playing: bool,
    pub style: ResolvedFocusStyle,
    pub reduce_motion: bool,
}

impl CoverFrame {
    fn dimensions(&self, progress: f32) -> (f32, f32) {
        let f = progress.clamp(0., 1.);
        let scale = if self.reduce_motion {
            1.
        } else {
            self.style.scale
        };
        let rest = (self.slot_scale / scale).min(1.);
        let factor = rest * (1. + (scale - 1.) * f);
        let w = self.width + (self.expanded_width() - self.width) * f;
        (w * factor, self.width * self.ratio * factor)
    }
    fn expanded_width(&self) -> f32 {
        if self.can_expand {
            (self.width * self.ratio / 0.5625).min(self.width * 1.65)
        } else {
            self.width
        }
    }
    /// Width reserved for the tile including its focus allowance and gap.
    pub fn slot_width(&self, progress: f32) -> f32 {
        let progress = progress.clamp(0., 1.);
        let width = self.width + (self.expanded_width() - self.width) * progress;
        width * self.slot_scale + self.gap
    }
    pub fn render(self, id: &SharedString, tile: Stateful<Div>, c: Colors) -> Div {
        let focused = self.focused;
        let h = self.width * self.ratio * self.slot_scale + self.gap;
        let lift = if self.reduce_motion { 0. } else { 0.5 };
        let lifted = tile.with_spring(
            SharedString::from(format!("{id}-focus")),
            SpringAnimation::new(HOVER_SPRING).to(if focused { 1.0 } else { 0.0 }),
            move |el, f: f32| {
                let (w, h) = self.dimensions(f);
                let frame = super::focus_frame_styled(
                    el.w(rems(w)).h(rems(h)).top(rems(-lift * f)),
                    c,
                    f,
                    self.style,
                );
                if self.playing && f < 0.5 {
                    frame
                        .border_color(c.green.opacity(0.92))
                        .shadow(vec![shadow(c.green.opacity(0.32), 0., 12., 1.)])
                } else {
                    frame
                }
            },
        );
        div()
            .when(focused, |el| {
                el.debug_selector(|| "bp-focused-cover-slot".into())
            })
            .h(rems(h))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(lifted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_focus_stays_in_the_reserved_input_and_scroll_slot() {
        for scale in [1., 1.1, 1.18, 1.35] {
            let mut frame = CoverFrame {
                width: 10.,
                ratio: 1.5,
                gap: 1.,
                slot_scale: crate::layout::FOCUS_SCALE,
                can_expand: false,
                focused: true,
                playing: false,
                style: ResolvedFocusStyle {
                    scale,
                    ..Default::default()
                },
                reduce_motion: false,
            };
            let rest = frame.dimensions(0.);
            let focused = frame.dimensions(1.);
            assert!((focused.0 / rest.0 - scale).abs() < 0.001);
            assert!(focused.0 <= frame.width * frame.slot_scale + 0.001);
            assert_eq!(focused, frame.dimensions(1.2));
            let normal = frame.slot_width(0.);
            assert_eq!(normal, frame.slot_width(1.));
            frame.can_expand = true;
            assert!(frame.slot_width(1.) >= normal);
            assert_eq!(frame.slot_width(1.), frame.slot_width(1.3));
            assert_eq!(frame.slot_width(-0.3), normal);
            frame.can_expand = false;
            frame.reduce_motion = true;
            assert_eq!(frame.dimensions(0.), frame.dimensions(1.));
        }
    }
}

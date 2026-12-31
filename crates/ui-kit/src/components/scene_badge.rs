//! Non-interactive labels. A narrow lane clips text within its own bounds
//! while the progress bar remains proportional to the available width.
use gpui_kit::{
    Div, Hsla, ParentElement as _, SharedString, Styled as _,
    assets::IconName,
    component::{Icon, h_flex},
    div,
    prelude::FluentBuilder as _,
    relative, rems,
};

pub struct Badge {
    pub icon: Option<IconName>,
    pub text: SharedString,
    pub fraction: Option<f32>,
}
impl Badge {
    pub fn draw(self, scale: f32, height: f32, background: Hsla, foreground: Hsla) -> Div {
        let rich = self.icon.is_some();
        let h = height.clamp(0., 1.5) * scale;
        let line = h.min(1.1 * scale);
        let text = div()
            .min_w_0()
            .truncate()
            .text_size(rems((line * 0.82).min(0.9 * scale)))
            .line_height(rems(line))
            .child(self.text);
        h_flex()
            .relative()
            .min_w_0()
            .max_w_full()
            .h(rems(h))
            .overflow_hidden()
            .items_center()
            .gap(rems(0.3 * scale))
            .text_color(foreground)
            .when(rich, |el| {
                el.px(rems(0.45 * scale))
                    .rounded(rems(0.38 * scale))
                    .bg(background)
            })
            .children(
                self.icon
                    .map(|icon| Icon::new(icon).size(rems(line * 0.85))),
            )
            .child(text)
            .children(self.fraction.map(|v| {
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w(relative(v.clamp(0., 1.)))
                    .h(rems(0.12 * scale))
                    .bg(foreground)
            }))
    }
}

impl Badge {
    /// A partial response reports only the known count. It must never imply
    /// 100% completion or show an empty progress bar for missing information.
    pub fn progress(progress: Option<(usize, Option<usize>)>, unlocked: SharedString) -> Self {
        let (text, fraction) = match progress {
            Some((done, Some(n))) if n > 0 => (
                format!("{done} / {n}").into(),
                Some((done as f32 / n as f32).min(1.)),
            ),
            Some((done, _)) => (format!("{unlocked} · {done}").into(), None),
            None => ("—".into(), None),
        };
        Self {
            icon: Some(IconName::Trophy),
            text,
            fraction,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_results_do_not_claim_a_percentage() {
        let render = |input| Badge::progress(input, "Unlocked".into());
        let half = render(Some((6, Some(12))));
        assert_eq!(half.fraction, Some(0.5));
        assert_eq!(half.text.as_ref(), "6 / 12");
        for partial in [None, Some((5, None)), Some((0, Some(0)))] {
            assert_eq!(render(partial).fraction, None);
        }
    }
}

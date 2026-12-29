//! A typographic stand-in when there is no artwork. All sizes are rem.
//! No assets, timers or per-game cache. Only called for a visible, missing image.
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, BorderStyle, Bounds, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, canvas, div, fill, linear_color_stop, linear_gradient, outline, point, rems, rgb,
    size,
};

/// One bounded, allocation-free seed for the shelf, jacket and detail view.
fn plate(title: &str) -> usize {
    title
        .bytes()
        .take(96)
        .fold(17usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize))
        % 3
}

fn initials(title: &str) -> String {
    let mut out = String::with_capacity(8);
    // Bound work even for malformed metadata with a huge first word.
    let prefix = title.get(..title.floor_char_boundary(96)).unwrap_or_default();
    for c in prefix
        .split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
    {
        // Avoid uppercase expansions such as ß → SS overflowing the mark.
        out.push(c.to_uppercase().next().unwrap_or(c));
    }
    out
}

pub fn imprint(title: &str, size: f32, ink: Hsla) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .font_extrabold()
        .text_size(rems(size))
        .line_height(rems(size * 1.18))
        .text_color(ink)
        .child(initials(title))
}

/// A separate palette lets TV surfaces keep their own colours when the
/// desktop is light. The title always sits on the darkest end of the wash.
#[derive(Clone, Copy)]
pub struct Jacket {
    pub top: Hsla,
    pub base: Hsla,
    pub ink: Hsla,
    pub accent: Hsla,
}

impl Jacket {
    pub fn night(title: &str, cx: &App) -> Self {
        let swatches = [
            0x354973, 0x65364b, 0x24544d, 0x503e6c, 0x704126, 0x29475d, 0x3c5134, 0x4c4252,
        ];
        let seed = title
            .bytes()
            .take(48)
            .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize));
        Self {
            top: rgb(swatches[seed % swatches.len()]).into(),
            base: cx.theme().background,
            ink: cx.theme().foreground,
            accent: cx.theme().primary,
        }
    }

    /// Three small foil prints. All geometry is relative to the clipped card,
    /// including the corners of the two lower arches. No raster cache or timer.
    pub fn print(self, title: &str) -> impl IntoElement {
        let edition = plate(title);
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let w = bounds.size.width;
                let h = bounds.size.height;
                let unit = w.min(h);
                if unit <= gpui_kit::px(0.) {
                    return;
                }
                let ink = self.ink;
                let center =
                    bounds.origin + point(w * (0.71 + edition as f32 * 0.045), unit * 0.205);
                let r = unit * 0.079;
                let disk = |radius: gpui_kit::Pixels| {
                    Bounds::new(
                        center - point(radius, radius),
                        size(radius * 2., radius * 2.),
                    )
                };
                let ring = |radius| {
                    outline(disk(radius), ink.opacity(0.26), BorderStyle::Solid)
                        .corner_radii(radius)
                };
                if edition == 1 {
                    window.paint_quad(ring(r * 1.36));
                    window.paint_quad(ring(r * 0.8));
                } else {
                    window.paint_quad(fill(disk(r), ink.opacity(0.34)).corner_radii(r));
                    if edition == 2 {
                        window.paint_quad(ring(r * 1.45));
                    }
                }
                // Vary the horizon without moving the type, so repeated initials
                // still have a distinguishable silhouette.
                let offset = (edition as f32 - 1.) * 0.18;
                for (x, y, opacity) in [(0.28 + offset, 0.225, 0.095), (0.83 - offset, 0.152, 0.13)]
                {
                    let radius = w * 0.63;
                    let origin = bounds.origin + point(w * x - radius, h - unit * y);
                    window.paint_quad(
                        fill(
                            Bounds::new(origin, size(radius * 2., radius * 2.)),
                            self.top.blend(ink.opacity(0.38)).opacity(opacity),
                        )
                        .corner_radii(radius),
                    );
                }
            },
        )
        .absolute()
        .inset_0()
    }

    pub fn cover(
        self,
        title: &str,
        badge: impl IntoElement,
        size: (f32, f32),
        captioned: bool,
    ) -> Div {
        if captioned && size.1 >= 5.0 {
            self.poster(title, badge, size.0, size.1)
        } else {
            self.render(title, badge, size.0, size.1)
        }
    }

    /// The parent already displays the full name. One line of typesetting
    /// replaces both the large duplicate title and its flex container.
    pub fn poster(self, title: &str, badge: impl IntoElement, w: f32, h: f32) -> Div {
        let size = (w * 0.38).min(h * 0.31);
        imprint(title, size, self.ink.opacity(0.82))
            .relative()
            .bg(linear_gradient(
                155.,
                linear_color_stop(self.top, 0.06),
                linear_color_stop(self.base, 1.),
            ))
            .when(w >= 5. && h >= w * 0.95, |d| d.child(self.print(title)))
            .border_b_2()
            .border_color(self.top.blend(self.ink.opacity(0.26)))
            .child(
                div()
                    .absolute()
                    .top_2()
                    .left_2()
                    .text_base()
                    .line_height(rems(1.2))
                    .child(badge),
            )
    }

    pub fn render(self, title: &str, badge: impl IntoElement, w: f32, h: f32) -> Div {
        let spacious = h >= 9.0 && w >= 6.0;
        let size = (w * 0.34).min(h * 0.25);
        v_flex()
            .size_full()
            .overflow_hidden()
            .justify_between()
            .bg(linear_gradient(
                156.,
                linear_color_stop(self.top, 0.),
                linear_color_stop(self.base, 1.),
            ))
            .when_else(spacious, |d| d.p_3(), |d| d.px_2().py_1())
            .border_l_2()
            .border_color(self.accent.opacity(0.8))
            .relative()
            .when(spacious, |d| d.child(self.print(title)))
            .child(badge)
            .when(spacious, |d| {
                d.child(
                    div()
                        .w_full()
                        .text_center()
                        .overflow_hidden()
                        .min_h_0()
                        .font_extrabold()
                        .text_size(rems(size))
                        .line_height(rems(size * 1.18))
                        .text_color(self.ink.opacity(0.55))
                        .child(initials(title)),
                )
            })
            .child(
                div()
                    .debug_selector(|| "cover-placeholder-title".into())
                    .flex_shrink_0()
                    .min_w_0()
                    .when_else(w >= 9., |d| d.text_lg(), |d| d.text_sm())
                    .when_else(
                        h >= 7.,
                        |d| d.line_clamp(if h >= 12. { 4 } else { 2 }),
                        |d| d.truncate(),
                    )
                    .font_bold()
                    .text_color(self.ink)
                    .child(title.to_owned()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editions_distinguish_repeated_initials_and_bound_work() {
        let a = ["Alma", "Alvorada", "Ares", "Arena", "Amanhecer"].map(plate);
        assert!((0..3).all(|i| a.contains(&i)));
        let long = "星".repeat(32);
        assert_eq!(plate(&long), plate(&format!("{long} extra")));
    }

    #[test]
    fn imprint_skips_symbols_and_keeps_non_latin_initials() {
        assert_eq!(initials("  … água - Branca IV"), "ÁB");
        assert_eq!(initials("🎲 星 海"), "星海");
        assert_eq!(initials("🕹️ 2048"), "2");
        assert!(initials("  -- ").is_empty());
        assert_eq!(initials(&"🎲".repeat(256)), "");
        assert_eq!(initials(&format!("{} é", "x".repeat(94))), "X");
        assert_eq!(initials(&format!("{} é", "x".repeat(93))), "XÉ");
    }
}

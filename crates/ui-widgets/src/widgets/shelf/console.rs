//! Optional shelf presentation shared by the desktop and the Studio preview.
use super::*;
use gpui_kit::{Pixels, linear_color_stop, linear_gradient};
impl Deck {
    pub(super) fn social_index(&self) -> Option<usize> {
        if !self.panel.desk.shelf.console?.social_header {
            return None;
        }
        self.panel.tiles.iter().position(|t| {
            plan::visible_widget(t) && t.parts.len() == 1 && t.parts[0].source == Source::Friends
        })
    }
    pub(super) fn social(&self, cx: &mut App) -> Option<Div> {
        let i = self.social_index()?;
        let friends = live_tools::friend_strip(
            &self.panel.tiles[i].parts[0],
            self.part_index(i),
            self.live.as_ref()?,
            true,
            cx,
        )?;
        Some(
            div()
                .rounded_full()
                .shadow_md()
                .bg(cx.theme().background)
                .px_3()
                .py_1()
                .child(friends),
        )
    }
}
pub(super) fn finish(
    tile: Div,
    style: ConsoleStyle,
    radius: Pixels,
    selected: bool,
    cx: &App,
) -> Div {
    let t = cx.theme();
    let ring = selected && style.halo;
    let mut frame = div()
        .relative()
        .size_full()
        .rounded(radius)
        .bg(t.background)
        .when(style.raised, |d| d.shadow_lg().p(rems(0.18)));
    if ring {
        frame = frame.p(rems(0.35)).bg(linear_gradient(
            46.,
            linear_color_stop(t.info, 0.),
            linear_color_stop(t.primary, 1.),
        ));
    }
    frame.child(tile)
}
pub(super) fn dots(cx: &App) -> impl IntoElement {
    let tint = cx.theme().foreground.opacity(0.08);
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            use gpui_kit::{Bounds, fill, point, size};
            let step = w.rem_size() * 1.12;
            let r = step * 0.065;
            for y in 0..(bounds.size.height / step).min(96.) as usize {
                for x in 0..(bounds.size.width / step).min(192.) as usize {
                    let origin =
                        bounds.origin + point(step * (x as f32 + 0.5), step * (y as f32 + 0.5));
                    w.paint_quad(fill(Bounds::new(origin, size(r, r)), tint).corner_radii(r * 0.5));
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

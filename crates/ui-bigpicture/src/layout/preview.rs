//! Proportional diagrams shared by the layout picker and the current layout row.
//! Built from simple shapes with no image decoding or idle ticks.
use super::HomeLayout;
use gpui_kit::{
    Div, Hsla, ParentElement as _, Styled as _, div, linear_color_stop, linear_gradient, relative,
    rems,
};

fn block(x: f32, y: f32, w: f32, h: f32, ink: Hsla) -> Div {
    div()
        .absolute()
        .left(relative(x / 100.))
        .top(relative(y / 100.))
        .w(relative(w / 100.))
        .h(relative(h / 100.))
        .rounded(rems(0.14))
        .bg(ink)
}

pub fn layout_preview(layout: HomeLayout, base: Hsla, accent: Hsla, height: f32) -> Div {
    let light = if base.l < 0.5 {
        gpui_kit::white()
    } else {
        gpui_kit::black()
    };
    let tile = light.opacity(0.24);
    let caption = light.opacity(0.64);
    let stage = div()
        .relative()
        .flex_shrink_0()
        .w_full()
        .h(rems(height))
        .overflow_hidden()
        .rounded_md()
        .bg(base)
        .child(div().absolute().inset_0().bg(linear_gradient(
            65.,
            linear_color_stop(accent.opacity(0.0), 0.),
            linear_color_stop(accent.opacity(0.30), 1.),
        )));
    let fill = |active: bool| if active { accent } else { tile };
    match layout {
        HomeLayout::Cinema => stage
            .child(block(7., 34., 40., 8., caption))
            .child(block(7., 47., 24., 4., tile))
            .children((0..4).map(|i| block(7. + 22. * i as f32, 62., 19., 26., fill(i == 0)))),
        HomeLayout::Shelves => stage
            .child(block(7., 10., 41., 7., caption))
            .children((0..5).map(|i| block(7. + 18. * i as f32, 26., 15., 42., fill(i == 0))))
            .children((0..5).map(|i| block(7. + 18. * i as f32, 78., 15., 36., tile))),
        HomeLayout::Wall => stage.children((0..12).map(|i| {
            block(
                6. + 15. * (i % 6) as f32,
                10. + 43. * (i / 6) as f32,
                12.5,
                36.,
                fill(i == 2),
            )
        })),
        HomeLayout::Compact => stage
            .children((0..5).map(|i| block(6., 12. + 16. * i as f32, 45., 11., fill(i == 1))))
            .child(block(61., 12., 25., 59., caption))
            .child(block(61., 79., 28., 6., tile)),
        HomeLayout::Showcase => stage
            .child(block(7., 11., 30., 27., accent))
            .children((0..3).map(|i| block(41. + 16. * i as f32, 11., 13., 27., tile)))
            .child(block(7., 57., 48., 8., caption))
            .child(block(7., 74., 19., 13., accent).rounded_full()),
        HomeLayout::Dock => stage
            .children((0..5).map(|i| {
                let d = (i as f32 - 2.).abs();
                block(
                    3. + i as f32 * 19. + d,
                    10. + d * 8.,
                    18. - d * 2.,
                    48. - d * 9.,
                    fill(i == 2),
                )
            }))
            .child(block(34., 63., 32., 5., caption))
            .children(
                (0..5).map(|i| block(30. + i as f32 * 8.5, 76., 6., 12., tile).rounded_full()),
            ),
        HomeLayout::Crossbar => stage
            .children(
                (0..4)
                    .map(|i| block(10. + 18. * i as f32, 8., 8., 15., fill(i == 1)).rounded_full()),
            )
            .child(block(25., 29., 14., 13., tile))
            .child(block(22., 47., 20., 32., accent))
            .child(block(25., 84., 14., 20., tile))
            .child(block(49., 52., 39., 8., caption))
            .child(block(49., 67., 27., 4., tile)),
        HomeLayout::Tiles => stage
            .child(block(6., 39., 27., 7., caption))
            .child(block(6., 54., 17., 13., accent).rounded_full())
            .children((0..6).map(|i| {
                block(
                    39. + 19. * (i % 3) as f32,
                    19. + 34. * (i / 3) as f32,
                    16.,
                    28.,
                    fill(i == 0),
                )
            })),
        // Retired layouts are excluded from the picker.
        HomeLayout::Spotlight | HomeLayout::Carousel => stage,
    }
}

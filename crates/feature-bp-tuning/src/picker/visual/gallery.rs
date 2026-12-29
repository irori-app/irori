//! Small proportional diagrams of Home. They follow the draft palette and
//! require no cover decoding, extra Home views or idle render ticks.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Div, Hsla, InteractiveElement as _, ParentElement as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, div, linear_color_stop, linear_gradient,
    relative, rems,
};
use irori_ui_bigpicture::{Colors, layout::HomeLayout};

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

fn miniature(layout: HomeLayout, base: Hsla, accent: Hsla, height: f32) -> Div {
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

pub(super) struct Sample {
    pub layout: HomeLayout,
    pub label: SharedString,
    pub tint: Option<Hsla>,
    pub accent: Option<Hsla>,
}

impl Sample {
    pub fn card(
        self,
        id: (&'static str, usize),
        focused: bool,
        c: Colors,
        compact: bool,
    ) -> Stateful<Div> {
        let tint = self.tint.unwrap_or(c.background);
        let accent = self.accent.unwrap_or(c.primary);
        v_flex()
            .id(id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .aria_selected(focused)
            .when(focused, |el| {
                el.debug_selector(|| "bp-editor-choice-focused".into())
                    .aria_active_descendant()
            })
            .flex_1()
            .w_0()
            .min_w_0()
            .gap_1()
            .p_1p5()
            .cursor_pointer()
            .rounded_xl()
            .border_2()
            .border_color(if focused {
                c.primary
            } else {
                c.foreground.opacity(0.10)
            })
            .bg(if focused {
                c.primary.opacity(0.15)
            } else {
                c.foreground.opacity(0.04)
            })
            .when(!focused, |el| {
                el.hover(move |s| {
                    s.bg(c.foreground.opacity(0.11))
                        .border_color(c.foreground.opacity(0.36))
                })
            })
            .child(miniature(
                self.layout,
                tint,
                accent,
                if compact { 2.9 } else { 4.0 },
            ))
            .child(
                h_flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .when(focused, |el| {
                        el.child(
                            div()
                                .w(rems(0.32))
                                .h(rems(0.75))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(c.primary),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.foreground)
                            .child(self.label),
                    ),
            )
    }
}

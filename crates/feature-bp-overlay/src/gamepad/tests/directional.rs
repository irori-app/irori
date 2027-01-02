//! Desktop fallback navigation through real controller dispatch and scroll containers.

use gpui_kit::{
    AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _,
    TestAppContext, Window, div, px,
};
use irori_ui::focus_zones::{Direction, ZoneSlot, register_zone, route_direction_with_layout};
use irori_ui::gamepad::GamepadInput;

use super::route_in_window;

struct Panel {
    sidebar: FocusHandle,
    rail: FocusHandle,
    content: FocusHandle,
    buttons: [FocusHandle; 7],
    scroll: ScrollHandle,
}

fn panel(_: &mut Window, cx: &mut Context<Panel>) -> Panel {
    Panel {
        sidebar: cx.focus_handle(),
        rail: cx.focus_handle().tab_stop(true),
        content: cx.focus_handle(),
        buttons: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        scroll: ScrollHandle::new(),
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        register_zone(ZoneSlot::Sidebar, &self.sidebar, w, cx);
        register_zone(ZoneSlot::Content, &self.content, w, cx);
        let first_row = self.content.clone();
        let row = |range: std::ops::Range<usize>| {
            div()
                .flex()
                .flex_shrink_0()
                .h(px(40.))
                .children(range.map(|i| {
                    div()
                        .id(("control", i))
                        .w(px(80.))
                        .h(px(40.))
                        .track_focus(&self.buttons[i])
                }))
        };
        div()
            .flex()
            .child(
                div()
                    .track_focus(&self.sidebar)
                    .child(div().w(px(40.)).h(px(40.)).track_focus(&self.rail)),
            )
            .child(
                div()
                    .id("content")
                    .track_focus(&self.content)
                    .w(px(240.))
                    .h(px(80.))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(row(0..3).on_key_down(move |event, w, cx| {
                        if event.keystroke.key == "left"
                            && irori_ui::focus_zones::handle_row_arrow(
                                "left", &first_row, false, w, cx,
                            )
                        {
                            cx.stop_propagation();
                        }
                    }))
                    .child(row(3..4))
                    .child(row(4..7)),
            )
    }
}

#[gpui_kit::test]
fn desktop_pad_skips_siblings_keeps_column_and_reveals_the_target(cx: &mut TestAppContext) {
    use GamepadInput::{Down, Left, Right, Up};

    let window = cx.add_window(panel);
    cx.run_until_parked();
    window
        .update(cx, |panel, w, cx| panel.buttons[1].focus(w, cx))
        .unwrap();
    for (input, index, offset) in [
        (Down, 3, 0.),
        (Down, 5, -40.),
        (Down, 5, -40.),
        (Up, 3, -40.),
        (Up, 1, 0.),
        (Up, 1, 0.),
        (Right, 2, 0.),
        (Right, 2, 0.),
        (Down, 3, 0.),
        (Down, 6, -40.),
        (Left, 5, -40.),
        (Left, 4, -40.),
    ] {
        cx.update_window(window.into(), |_, w, cx| route_in_window(input, w, cx))
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |panel, w, _| {
                assert!(panel.buttons[index].is_focused(w), "{input:?} to {index}");
                assert_eq!(panel.scroll.offset().y, px(offset));
            })
            .unwrap();
    }
    cx.update_window(window.into(), |_, w, cx| route_in_window(Left, w, cx))
        .unwrap();
    window
        .update(cx, |panel, w, _| assert!(panel.rail.is_focused(w)))
        .unwrap();
    cx.update_window(window.into(), |_, w, cx| route_in_window(Right, w, cx))
        .unwrap();
    window
        .update(cx, |panel, w, cx| {
            assert!(panel.buttons[4].is_focused(w));
            w.focus_next(cx);
            assert!(panel.buttons[5].is_focused(w));

            // The non-desktop fallback must retain its original Tab semantics.
            assert!(route_direction_with_layout(Direction::Down, false, w, cx));
            assert!(panel.buttons[6].is_focused(w));
        })
        .unwrap();
}

#[gpui_kit::test]
fn rebuilt_list_recovers_the_replacement_before_taking_another_step(cx: &mut TestAppContext) {
    let window = cx.add_window(panel);
    cx.run_until_parked();
    window
        .update(cx, |panel, w, cx| panel.buttons[1].focus(w, cx))
        .unwrap();
    cx.update_window(window.into(), |_, w, cx| {
        route_in_window(GamepadInput::Right, w, cx);
    })
    .unwrap();
    window
        .update(cx, |panel, w, cx| {
            assert!(panel.buttons[2].is_focused(w));
            panel.buttons[2] = cx.focus_handle().tab_stop(true);
            w.blur(cx);
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        route_in_window(GamepadInput::Down, w, cx);
    })
    .unwrap();
    window
        .update(cx, |panel, w, _| assert!(panel.buttons[2].is_focused(w)))
        .unwrap();
    cx.update_window(window.into(), |_, w, cx| {
        route_in_window(GamepadInput::Down, w, cx);
    })
    .unwrap();
    window
        .update(cx, |panel, w, _| assert!(panel.buttons[3].is_focused(w)))
        .unwrap();
}

#[gpui_kit::test]
fn desktop_dialog_keeps_directions_and_shoulders_inside_the_modal(cx: &mut TestAppContext) {
    use gpui_kit::component::{Root, WindowExt as _};

    cx.update(gpui_kit::init);
    let window = cx.add_window(|w, cx| {
        let page = cx.new(|cx| super::Plain {
            first: cx.focus_handle().tab_stop(true),
            second: cx.focus_handle().tab_stop(true),
        });
        Root::new(page, w, cx)
    });
    let buttons = cx
        .update_window(window.into(), |_, w, cx| {
            cx.set_reduce_motion(true);
            let buttons: [FocusHandle; 3] =
                std::array::from_fn(|_| cx.focus_handle().tab_stop(true));
            let handles = buttons.clone();
            w.open_dialog(cx, move |dialog, _, _| {
                let control = |index: usize| {
                    div()
                        .id(("dialog-control", index))
                        .track_focus(&handles[index])
                        .w(px(80.))
                        .h(px(36.))
                };
                dialog.child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().flex().child(control(0)).child(control(1)))
                        .child(control(2)),
                )
            });
            buttons
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        assert!(w.has_active_dialog(cx));
        let trap = gpui_kit::base::active_focus_trap(w, cx).unwrap();
        for button in &buttons {
            assert!(trap.contains(button, w));
        }
        buttons[1].focus(w, cx);
        route_in_window(GamepadInput::Down, w, cx);
        assert!(buttons[2].is_focused(w));
        route_in_window(GamepadInput::Up, w, cx);
        assert!(buttons[1].is_focused(w));
        let count = w
            .tab_stop_bounds()
            .filter(|(h, _)| trap.contains(h, w))
            .count();
        assert!(count >= buttons.len());
        for input in [GamepadInput::NextPage, GamepadInput::PrevPage] {
            for _ in 0..count {
                route_in_window(input, w, cx);
                assert!(trap.contains_focused(w, cx));
            }
            assert!(buttons[1].is_focused(w));
        }
        w.close_dialog(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_propagating_arrow_handler_cannot_move_the_controller_twice(cx: &mut TestAppContext) {
    struct CustomRow([FocusHandle; 3]);

    impl Render for CustomRow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let next = self.0[1].clone();
            div()
                .flex()
                .on_key_down(move |ev, w, cx| {
                    if ev.keystroke.key == "right" {
                        next.focus(w, cx);
                    }
                })
                .children(self.0.iter().enumerate().map(|(index, handle)| {
                    div()
                        .id(("custom", index))
                        .w(px(40.))
                        .h(px(40.))
                        .track_focus(handle)
                }))
        }
    }

    let window = cx.add_window(|w, cx| {
        let row = CustomRow(std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
        row.0[0].focus(w, cx);
        row
    });
    cx.run_until_parked();
    cx.update_window(window.into(), |_, w, cx| {
        route_in_window(GamepadInput::Right, w, cx);
    })
    .unwrap();
    window
        .update(cx, |row, w, _| assert!(row.0[1].is_focused(w)))
        .unwrap();
}

#[gpui_kit::test]
fn sheet_navigation_resumes_after_closing_a_nested_dialog(cx: &mut TestAppContext) {
    use gpui_kit::component::{Root, WindowExt as _};

    cx.update(gpui_kit::init);
    let window = cx.add_window(|w, cx| {
        let page = cx.new(|cx| super::Plain {
            first: cx.focus_handle().tab_stop(true),
            second: cx.focus_handle().tab_stop(true),
        });
        Root::new(page, w, cx)
    });
    cx.run_until_parked();
    cx.update_window(window.into(), |_, w, cx| {
        cx.set_reduce_motion(true);
        let background = w.tab_stop_bounds().next().unwrap().0.clone();
        background.focus(w, cx);
        let top = cx.focus_handle().tab_stop(true);
        let bottom = cx.focus_handle().tab_stop(true);
        let (a, b) = (top.clone(), bottom.clone());
        w.open_sheet(cx, move |sheet, _, _| {
            sheet.child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().w(px(96.)).h(px(36.)).track_focus(&a))
                    .child(div().w(px(96.)).h(px(36.)).track_focus(&b)),
            )
        });
        w.refresh();
        w.draw(cx).clear(cx);
        assert!(w.has_active_sheet(cx));
        top.focus(w, cx);
        route_in_window(GamepadInput::Down, w, cx);
        assert!(bottom.is_focused(w), "Down must move inside the sheet");
        let popup = cx.focus_handle().tab_stop(true);
        let button = popup.clone();
        w.open_dialog(cx, move |dialog, _, _| {
            dialog.child(div().w(px(72.)).h(px(36.)).track_focus(&button))
        });
        w.refresh();
        w.draw(cx).clear(cx);
        popup.focus(w, cx);
        let trap = gpui_kit::base::active_focus_trap(w, cx).unwrap();
        for input in [
            GamepadInput::Down,
            GamepadInput::NextPage,
            GamepadInput::PrevPage,
        ] {
            route_in_window(input, w, cx);
            assert!(trap.contains_focused(w, cx));
        }
        w.close_dialog(cx);
        assert!(bottom.is_focused(w));
        w.refresh();
        w.draw(cx).clear(cx);
        route_in_window(GamepadInput::Up, w, cx);
        assert!(top.is_focused(w));
        w.close_sheet(cx);
        assert!(background.is_focused(w));
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_row_that_probes_then_restores_focus_can_exit_to_the_sidebar(cx: &mut TestAppContext) {
    let window = cx.add_window(panel);
    cx.run_until_parked();
    window
        .update(cx, |panel, w, cx| panel.buttons[0].focus(w, cx))
        .unwrap();
    cx.update_window(window.into(), |_, w, cx| {
        route_in_window(GamepadInput::Left, w, cx)
    })
    .unwrap();
    window
        .update(cx, |panel, w, _| assert!(panel.rail.is_focused(w)))
        .unwrap();
}

#[gpui_kit::test]
fn bursts_before_repaint_keep_the_same_column_without_scroll_drift(cx: &mut TestAppContext) {
    use GamepadInput::{Down, Up};

    let window = cx.add_window(panel);
    cx.run_until_parked();
    window
        .update(cx, |panel, w, cx| panel.buttons[2].focus(w, cx))
        .unwrap();
    cx.update_window(window.into(), |_, w, cx| {
        for _ in 0..100 {
            for dir in [Down, Down, Down, Up, Up, Up] {
                route_in_window(dir, w, cx);
            }
        }
    })
    .unwrap();
    window
        .update(cx, |panel, w, _| {
            assert!(panel.buttons[2].is_focused(w));
            assert_eq!(panel.scroll.offset().y, px(0.));
        })
        .unwrap();
}

#[gpui_kit::test]
fn a_resize_grip_stays_in_tab_order_but_never_traps_a_direction(cx: &mut TestAppContext) {
    struct Split([FocusHandle; 4]);

    impl Render for Split {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let [container, left, grip, right] = &self.0;
            register_zone(ZoneSlot::Content, container, w, cx);
            div()
                .track_focus(container)
                .flex()
                .child(div().w(px(80.)).h(px(36.)).track_focus(left))
                .child(
                    div()
                        .cursor_col_resize()
                        .w(px(6.))
                        .h(px(640.))
                        .track_focus(grip),
                )
                .child(div().w(px(80.)).h(px(36.)).track_focus(right))
        }
    }

    let window =
        cx.add_window(|_, cx| Split(std::array::from_fn(|i| cx.focus_handle().tab_stop(i != 0))));
    cx.run_until_parked();
    window
        .update(cx, |v, w, cx| {
            let [_, left, grip, right] = &v.0;
            right.focus(w, cx);
            assert!(route_direction_with_layout(Direction::Left, true, w, cx));
            assert!(left.is_focused(w));
            w.focus_next(cx);
            assert!(grip.is_focused(w));
            w.focus_next(cx);
            assert!(right.is_focused(w));
        })
        .unwrap();
}

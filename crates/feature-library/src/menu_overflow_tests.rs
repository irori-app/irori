//! Headless GPUI regression tests verifying that right-edge context menus and
//! nested submenus (`Manage >`, `Saves >`) flip cleanly inside visible window
//! bounds and clamp height on compact viewports.

use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::{
    AppContext as _, Bounds, InteractiveElement as _, IntoElement, Modifiers, MouseButton,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, div, point, px, size,
};
use irori_settings_schema::settings::{CoverShape, LibraryLayout};
use irori_ui::components::context_game::MENU_WIDTH_REM;
use irori_ui::style::{clamped_submenu_max_h, visible_bounds};

use crate::ui_tests::start;
use crate::view::LibraryView;

#[gpui_kit::test]
fn library_rightmost_tile_manage_submenu_flips_inside_viewport(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1100.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    window.set_rem_size(px(18.));
                    cx.new(|cx| LibraryView::new(window, cx))
                },
            )
        })
        .expect("window opens");

    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .expect("draw succeeds");
            cx.run_until_parked();
        }
    };

    settle(cx);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.show_layout_for_test(LibraryLayout::Grid, cx);
            v.set_cover_shape(CoverShape::Portrait, cx);
            cx.notify();
        });
    });
    settle(cx);

    // Outer Wilds (`gog:5`) is installed and sits in the rightmost column of the 5-card grid.
    let mut vcx = VisualTestContext::from_window(window, cx);
    let tile_bounds = vcx
        .debug_bounds("tile:gog:5")
        .expect("rightmost grid tile should be laid out");
    let visible = vcx.update(|window, _| visible_bounds(window));

    // Right-click near the right edge of the rightmost tile so the parent menu lands close to
    // the right window boundary and `Manage >` cannot fit on the right.
    let press = point(tile_bounds.right() - px(12.), tile_bounds.center().y);
    vcx.simulate_mouse_down(press, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(press, MouseButton::Right, Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let parent_banner = vcx
        .debug_bounds("context-banner")
        .expect("context menu banner should open");
    assert!(
        parent_banner.right() <= visible.right(),
        "parent menu must stay inside visible right edge: {parent_banner:?} vs {visible:?}"
    );

    // Move keyboard selection down through game_menu rows until `Manage >` opens its submenu
    // and renders `manage-submenu-mods`.
    let mut manage_row = None;
    for _ in 0..10 {
        vcx.simulate_keystrokes("down");
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        if let Some(bounds) = vcx.debug_bounds("manage-submenu-mods") {
            manage_row = Some(bounds);
            break;
        }
    }

    let manage_row = manage_row.expect("Manage > submenu should open and render Mods row");
    assert!(
        manage_row.left() >= visible.left() && manage_row.right() <= visible.right(),
        "Manage submenu must stay horizontally inside viewport: {manage_row:?} vs {visible:?}"
    );
    assert!(
        manage_row.top() >= visible.top() && manage_row.bottom() <= visible.bottom(),
        "Manage submenu must stay vertically inside viewport: {manage_row:?} vs {visible:?}"
    );
    assert!(
        manage_row.right() <= parent_banner.left(),
        "Manage submenu on rightmost tile must flip left of parent menu instead of overlapping: {manage_row:?} vs {parent_banner:?}"
    );
}

#[gpui_kit::test]
fn right_edge_context_menu_nested_submenus_cascade_left_and_respect_compact_height(
    cx: &mut TestAppContext,
) {
    let _backend = start(cx);

    struct RightEdgeMenuHarness;

    impl Render for RightEdgeMenuHarness {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div()
                .id("right-edge-surface")
                .size_full()
                .context_menu(|menu, window, cx| {
                    let width = window.rem_size() * MENU_WIDTH_REM;
                    let max_h = clamped_submenu_max_h(window);
                    menu.min_w(width)
                        .max_w(width)
                        .item(
                            PopupMenuItem::element(|_, _| {
                                div()
                                    .debug_selector(|| "parent-marker".into())
                                    .w_full()
                                    .h(px(26.))
                                    .child("Play")
                            })
                            .on_click(|_, _, _| {}),
                        )
                        .submenu("Manage", window, cx, move |sub, window, cx| {
                            let mut sub = sub.scrollable(true).max_h(max_h).submenu(
                                "Saves",
                                window,
                                cx,
                                |nested, _, _| {
                                    nested.item(
                                        PopupMenuItem::element(|_, _| {
                                            div()
                                                .debug_selector(|| "nested-marker".into())
                                                .w(px(220.))
                                                .h(px(24.))
                                                .child("Back up now")
                                        })
                                        .on_click(|_, _, _| {}),
                                    )
                                },
                            );
                            for i in 0..24 {
                                sub = sub.item(
                                    PopupMenuItem::element(move |_, _| {
                                        div()
                                            .debug_selector(move || format!("manage-item-{i}"))
                                            .w(px(240.))
                                            .h(px(24.))
                                            .child(format!("Manage action {i}"))
                                    })
                                    .on_click(|_, _, _| {}),
                                );
                            }
                            sub
                        })
                })
        }
    }

    let (window, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1200.), px(600.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    window.set_rem_size(px(18.));
                    cx.new(|_| RightEdgeMenuHarness)
                },
            )
        })
        .expect("window opens");

    let mut vcx = VisualTestContext::from_window(window, cx);
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let visible = vcx.update(|window, _| visible_bounds(window));

    // Right-click near the bottom-right corner so the parent menu snaps to the right edge.
    let press = point(visible.right() - px(40.), visible.bottom() - px(60.));
    vcx.simulate_mouse_down(press, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(press, MouseButton::Right, Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let parent = vcx
        .debug_bounds("parent-marker")
        .expect("parent menu should open");
    assert!(
        parent.right() <= visible.right(),
        "{parent:?} vs {visible:?}"
    );

    // Step selection down until `Manage` opens and paints its bounds, then press `right` to
    // focus `Manage` and open the 2nd-level `Saves` submenu (index 0).
    let mut sub1_first = None;
    for _ in 0..4 {
        vcx.simulate_keystrokes("down");
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        if let Some(bounds) = vcx.debug_bounds("manage-item-0") {
            sub1_first = Some(bounds);
            break;
        }
    }
    let sub1_first = sub1_first.expect("Manage submenu should be open");

    vcx.simulate_keystrokes("right");
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let sub2 = vcx
        .debug_bounds("nested-marker")
        .expect("Nested Saves submenu should be open");

    assert!(
        sub1_first.left() >= visible.left() && sub1_first.right() <= parent.left(),
        "Manage submenu should flip left of parent: {sub1_first:?} vs {parent:?}"
    );
    assert!(
        sub2.left() >= visible.left() && sub2.right() <= sub1_first.left(),
        "Nested Saves submenu should cascade left of Manage instead of overlapping parent: {sub2:?} vs {sub1_first:?}"
    );
    assert!(
        sub2.top() >= visible.top() && sub2.bottom() <= visible.bottom(),
        "Nested Saves submenu must stay vertically inside viewport: {sub2:?} vs {visible:?}"
    );
}

#[gpui_kit::test]
fn anchored_margin_clamp_and_narrow_cascade_bounce_back_right(cx: &mut TestAppContext) {
    use gpui_kit::{Anchor, Edges, anchored, deferred};

    struct MarginAndBounceHarness {
        parent_left: gpui_kit::Pixels,
        parent_width: gpui_kit::Pixels,
    }

    impl Render for MarginAndBounceHarness {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let parent_w = self.parent_width;
            let sub1_w = px(260.);
            let sub2_w = px(240.);
            div()
                .size_full()
                .child(
                    deferred(
                        anchored()
                            .position(point(px(596.), px(496.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div()
                                    .id("margin-box")
                                    .debug_selector(|| "margin-box".into())
                                    .w(px(200.))
                                    .h(px(100.)),
                            ),
                    )
                    .with_priority(1),
                )
                .child(
                    div()
                        .absolute()
                        .left(self.parent_left)
                        .top(px(80.))
                        .w(parent_w)
                        .h(px(200.))
                        .debug_selector(|| "bounce-parent".into())
                        .child(
                            div().relative().ml(px(12.)).mt(px(40.)).child(
                                deferred(
                                    anchored()
                                        .anchor(Anchor::TopLeft)
                                        .snap_to_window_with_margin(Edges::all(px(4.)))
                                        .child(
                                            div()
                                                .id("bounce-sub1")
                                                .debug_selector(|| "bounce-sub1".into())
                                                .left(parent_w - px(8.))
                                                .top(px(-4.))
                                                .w(sub1_w)
                                                .h(px(160.))
                                                .child(
                                                    div().relative().ml(px(12.)).mt(px(20.)).child(
                                                        deferred(
                                                            anchored()
                                                                .anchor(Anchor::TopLeft)
                                                                .snap_to_window_with_margin(
                                                                    Edges::all(px(4.)),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id("bounce-sub2")
                                                                        .debug_selector(|| {
                                                                            "bounce-sub2".into()
                                                                        })
                                                                        .left(sub1_w - px(8.))
                                                                        .top(px(-4.))
                                                                        .w(sub2_w)
                                                                        .h(px(120.)),
                                                                ),
                                                        )
                                                        .with_priority(3),
                                                    ),
                                                ),
                                        ),
                                )
                                .with_priority(2),
                            ),
                        ),
                )
        }
    }

    let (window, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(800.), px(600.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|_| MarginAndBounceHarness {
                        parent_left: px(400.),
                        parent_width: px(380.),
                    })
                },
            )
        })
        .expect("window opens");

    let mut vcx = VisualTestContext::from_window(window, cx);
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    // Item falling inside the 8px right/bottom margin band (796px / 596px) must clamp to 792/592.
    let margin_box = vcx
        .debug_bounds("margin-box")
        .expect("margin-box should render");
    assert_eq!(margin_box.right(), px(792.));
    assert_eq!(margin_box.bottom(), px(592.));

    // On an 800px window, sub1 flips left of parent, and sub2 lacks room on the left so it
    // bounces back right of sub1 while staying inside the 4px margin.
    let parent = vcx.debug_bounds("bounce-parent").expect("parent");
    let sub1 = vcx.debug_bounds("bounce-sub1").expect("sub1");
    let sub2 = vcx.debug_bounds("bounce-sub2").expect("sub2");
    assert!(sub1.right() <= parent.left() && sub1.left() >= px(4.));
    assert!(sub2.left() >= sub1.right() && sub2.right() <= px(796.));
}

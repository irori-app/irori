use super::*;
use gpui_kit::{Context, TestAppContext, VisualTestContext, px, size};

struct BarHarness {
    layout: WindowButtonLayout,
    show_divider: bool,
}

impl Render for BarHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            DesktopTitleBar::new(self.layout, div().size_full().into_any_element())
                .divider(self.show_divider),
        )
    }
}

#[gpui_kit::test]
fn drag_area_never_overlaps_window_buttons_and_buttons_fill_bar_height(cx: &mut TestAppContext) {
    let _ = crate::shell::title_bar_tests::start(cx);

    let right_layout = WindowButtonLayout {
        left: [None; 3],
        right: [
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
            Some(WindowButton::Close),
        ],
    };
    let left_layout = WindowButtonLayout {
        left: [
            Some(WindowButton::Close),
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
        ],
        right: [None; 3],
    };

    for (label, layout, check_right_edge) in [
        ("right-controls", right_layout, true),
        ("left-controls", left_layout, false),
    ] {
        let window = cx.open_window(size(px(900.), px(64.)), |_, _| BarHarness {
            layout,
            show_divider: true,
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            window.set_rem_size(px(18.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let bar = vcx
            .debug_bounds("desktop-title-bar")
            .expect("desktop-title-bar rendered");
        let drag = vcx
            .debug_bounds("title-bar-drag-area")
            .expect("title-bar-drag-area rendered");
        let min = vcx
            .debug_bounds("window-button-minimize")
            .expect("minimize rendered");
        let max = vcx
            .debug_bounds("window-button-maximize")
            .expect("maximize rendered");
        let close = vcx
            .debug_bounds("window-button-close")
            .expect("close rendered");

        for (name, bounds) in [("minimize", min), ("maximize", max), ("close", close)] {
            let horiz_overlap = bounds.left() < drag.right() && bounds.right() > drag.left();
            let vert_overlap = bounds.top() < drag.bottom() && bounds.bottom() > drag.top();
            assert!(
                !(horiz_overlap && vert_overlap),
                "{label}: drag area {drag:?} must not overlap {name} button {bounds:?}"
            );
            assert!(
                (f32::from(bounds.top()) - f32::from(bar.top())).abs() < 0.5
                    && (f32::from(bounds.bottom()) - f32::from(bar.bottom())).abs() < 0.5,
                "{label}: {name} button {bounds:?} must span full title bar height {bar:?}"
            );
        }

        if check_right_edge {
            assert!(
                (f32::from(close.right()) - f32::from(bar.right())).abs() < 0.5,
                "{label}: close button {close:?} must reach the right edge of {bar:?} (Fitts's law)"
            );
            assert!(
                vcx.debug_bounds("title-bar-controls-divider").is_some(),
                "{label}: divider renders before right-side window buttons by default"
            );
        }
    }

    // Onboarding suppresses the divider so no orphan line sits next to window buttons.
    let hidden_div_win = cx.open_window(size(px(900.), px(64.)), |_, _| BarHarness {
        layout: right_layout,
        show_divider: false,
    });
    let mut hidden_vcx = VisualTestContext::from_window(hidden_div_win.into(), cx);
    hidden_vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    hidden_vcx.run_until_parked();
    assert!(
        hidden_vcx
            .debug_bounds("title-bar-controls-divider")
            .is_none(),
        "divider must be omitted when .divider(false) is set"
    );
}

fn layout_of(left: &[WindowButton], right: &[WindowButton]) -> WindowButtonLayout {
    WindowButtonLayout {
        left: to_side_array(left),
        right: to_side_array(right),
    }
}

fn assert_single_complete_set(label: &str, layout: WindowButtonLayout) {
    let all: Vec<WindowButton> = layout
        .left
        .iter()
        .chain(layout.right.iter())
        .flatten()
        .copied()
        .collect();
    assert_eq!(
        all.len(),
        3,
        "{label}: expected exactly 3 buttons, got {all:?}"
    );
    for required in [
        WindowButton::Minimize,
        WindowButton::Maximize,
        WindowButton::Close,
    ] {
        assert_eq!(
            all.iter().filter(|b| **b == required).count(),
            1,
            "{label}: expected exactly one {required:?} in {layout:?}"
        );
    }
    assert_eq!(
        normalize_layout(Some(layout)),
        layout,
        "{label}: normalize_layout must be idempotent"
    );
}

#[test]
fn normalize_layout_completes_partial_and_empty_layouts_preserving_side_and_order() {
    use WindowButton::{Close, Maximize, Minimize};

    let cases: &[(&str, Option<WindowButtonLayout>, WindowButtonLayout)] = &[
        ("none", None, layout_of(&[], &[Minimize, Maximize, Close])),
        (
            "empty :",
            Some(layout_of(&[], &[])),
            layout_of(&[], &[Minimize, Maximize, Close]),
        ),
        (
            "gnome :close",
            Some(layout_of(&[], &[Close])),
            layout_of(&[], &[Minimize, Maximize, Close]),
        ),
        (
            "left close:",
            Some(layout_of(&[Close], &[])),
            layout_of(&[Close, Minimize, Maximize], &[]),
        ),
        (
            "partial :minimize,close",
            Some(layout_of(&[], &[Minimize, Close])),
            layout_of(&[], &[Minimize, Maximize, Close]),
        ),
        (
            "partial :maximize,close",
            Some(layout_of(&[], &[Maximize, Close])),
            layout_of(&[], &[Minimize, Maximize, Close]),
        ),
        (
            "partial :minimize,maximize",
            Some(layout_of(&[], &[Minimize, Maximize])),
            layout_of(&[], &[Minimize, Maximize, Close]),
        ),
        (
            "partial close,maximize:",
            Some(layout_of(&[Close, Maximize], &[])),
            layout_of(&[Close, Minimize, Maximize], &[]),
        ),
        (
            "partial close,minimize:",
            Some(layout_of(&[Close, Minimize], &[])),
            layout_of(&[Close, Minimize, Maximize], &[]),
        ),
        (
            "partial minimize,maximize:",
            Some(layout_of(&[Minimize, Maximize], &[])),
            layout_of(&[Close, Minimize, Maximize], &[]),
        ),
        (
            "split close:minimize",
            Some(layout_of(&[Close], &[Minimize])),
            layout_of(&[Close], &[Minimize, Maximize]),
        ),
        (
            "split close:maximize",
            Some(layout_of(&[Close], &[Maximize])),
            layout_of(&[Close], &[Minimize, Maximize]),
        ),
        (
            "split minimize:close",
            Some(layout_of(&[Minimize], &[Close])),
            layout_of(&[Minimize], &[Maximize, Close]),
        ),
        (
            "split maximize:close",
            Some(layout_of(&[Maximize], &[Close])),
            layout_of(&[Maximize], &[Minimize, Close]),
        ),
        (
            "reversed partial :close,minimize",
            Some(layout_of(&[], &[Close, Minimize])),
            layout_of(&[], &[Close, Minimize, Maximize]),
        ),
        (
            "reversed partial maximize,minimize:",
            Some(layout_of(&[Maximize, Minimize], &[])),
            layout_of(&[Close, Maximize, Minimize], &[]),
        ),
        (
            "full custom :close,maximize,minimize",
            Some(layout_of(&[], &[Close, Maximize, Minimize])),
            layout_of(&[], &[Close, Maximize, Minimize]),
        ),
        (
            "full custom minimize,maximize,close:",
            Some(layout_of(&[Minimize, Maximize, Close], &[])),
            layout_of(&[Minimize, Maximize, Close], &[]),
        ),
        (
            "full split maximize,minimize:close",
            Some(layout_of(&[Maximize, Minimize], &[Close])),
            layout_of(&[Maximize, Minimize], &[Close]),
        ),
        (
            "holes and duplicates",
            Some(WindowButtonLayout {
                left: [None, Some(Close), Some(Close)],
                right: [Some(Close), None, None],
            }),
            layout_of(&[Close, Minimize, Maximize], &[]),
        ),
    ];

    for &(label, input, expected) in cases {
        let actual = normalize_layout(input);
        assert_eq!(actual, expected, "{label}: unexpected normalized layout");
        assert_single_complete_set(label, actual);
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    for (raw, expected) in [
        (
            "appmenu:close",
            layout_of(&[], &[Minimize, Maximize, Close]),
        ),
        ("close:", layout_of(&[Close, Minimize, Maximize], &[])),
        (
            ":minimize,close",
            layout_of(&[], &[Minimize, Maximize, Close]),
        ),
        (
            "close,maximize:",
            layout_of(&[Close, Minimize, Maximize], &[]),
        ),
        ("close:minimize", layout_of(&[Close], &[Minimize, Maximize])),
        (":", layout_of(&[], &[Minimize, Maximize, Close])),
    ] {
        let parsed = WindowButtonLayout::parse(raw).expect("valid desktop button-layout");
        assert_eq!(
            normalize_layout(Some(parsed)),
            expected,
            "parsed {raw:?} should normalize cleanly"
        );
    }
}

#[test]
fn shown_still_hides_buttons_unsupported_by_wm_after_normalization() {
    use WindowButton::{Close, Maximize, Minimize};

    let gnome_right = normalize_layout(Some(layout_of(&[], &[Close])));
    let gnome_left = normalize_layout(Some(layout_of(&[Close], &[])));
    let split = normalize_layout(Some(layout_of(&[Close], &[Minimize])));

    let all = WindowControls::default();
    assert_eq!(shown(&gnome_right.right, all), [Minimize, Maximize, Close]);
    assert_eq!(shown(&gnome_left.left, all), [Close, Minimize, Maximize]);

    let tiling = WindowControls {
        minimize: false,
        maximize: false,
        ..all
    };
    assert_eq!(shown(&gnome_right.right, tiling), [Close]);
    assert_eq!(shown(&gnome_left.left, tiling), [Close]);
    assert!(shown(&split.right, tiling).is_empty());
    assert_eq!(shown(&split.left, tiling), [Close]);

    let no_min = WindowControls {
        minimize: false,
        ..all
    };
    assert_eq!(shown(&gnome_right.right, no_min), [Maximize, Close]);

    let no_max = WindowControls {
        maximize: false,
        ..all
    };
    assert_eq!(shown(&gnome_right.right, no_max), [Minimize, Close]);
    assert_eq!(shown(&split.right, no_max), [Minimize]);
}

#[test]
fn button_spec_swaps_maximize_icon_and_tooltip_to_restore_when_maximized() {
    let normal_max = button_spec(WindowButton::Maximize, false);
    assert!(matches!(normal_max.icon, IconName::WindowMaximize));
    assert_eq!(normal_max.tip_key, "shell.window.maximize");
    assert_eq!(normal_max.area, WindowControlArea::Max);
    assert_eq!(normal_max.group_name, "window-button-maximize");
    assert_eq!(normal_max.face_id, "maximize-face");

    let restored_max = button_spec(WindowButton::Maximize, true);
    assert!(matches!(restored_max.icon, IconName::WindowRestore));
    assert_eq!(restored_max.tip_key, "shell.window.restore");
    assert_eq!(restored_max.area, WindowControlArea::Max);
    assert_eq!(restored_max.group_name, "window-button-maximize");
    assert_eq!(restored_max.face_id, "maximize-face");

    let min = button_spec(WindowButton::Minimize, true);
    assert!(matches!(min.icon, IconName::WindowMinimize));
    assert_eq!(min.tip_key, "shell.window.minimize");
    assert_eq!(min.area, WindowControlArea::Min);

    let close = button_spec(WindowButton::Close, true);
    assert!(matches!(close.icon, IconName::WindowClose));
    assert_eq!(close.tip_key, "shell.window.close");
    assert_eq!(close.area, WindowControlArea::Close);
}

#[gpui_kit::test]
fn desktop_layout_normalizes_and_respects_decorations(cx: &mut TestAppContext) {
    let _ = crate::shell::title_bar_tests::start(cx);
    cx.read(|cx| {
        #[cfg(target_os = "linux")]
        {
            assert!(
                desktop_layout(cx, false).is_none(),
                "SSD Linux windows keep server decorations"
            );
            let csd = desktop_layout(cx, true).expect("CSD Linux windows use DesktopTitleBar");
            assert_single_complete_set("linux-csd", csd);
        }
        #[cfg(target_os = "windows")]
        {
            let win = desktop_layout(cx, false).expect("Windows uses DesktopTitleBar");
            assert_single_complete_set("windows", win);
        }
        #[cfg(target_os = "macos")]
        {
            assert!(desktop_layout(cx, true).is_none());
        }
    });
}

#[gpui_kit::test]
fn partial_layouts_render_all_three_non_overlapping_buttons_and_faces(cx: &mut TestAppContext) {
    use WindowButton::{Close, Minimize};

    let _ = crate::shell::title_bar_tests::start(cx);
    let cases = [
        ("gnome :close", layout_of(&[], &[Close]), true),
        ("left close:", layout_of(&[Close], &[]), false),
        (
            "split close:minimize",
            layout_of(&[Close], &[Minimize]),
            true,
        ),
        ("empty :", layout_of(&[], &[]), true),
    ];

    for (label, raw_layout, expect_divider) in cases {
        for rem_px in [18.0_f32, 20.0, 22.0] {
            let window = cx.open_window(size(px(960.), px(64.)), |_, _| BarHarness {
                layout: raw_layout,
                show_divider: true,
            });
            let mut vcx = VisualTestContext::from_window(window.into(), cx);
            vcx.update(|window, cx| {
                window.set_rem_size(px(rem_px));
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();

            let bar = vcx
                .debug_bounds("desktop-title-bar")
                .expect("desktop-title-bar rendered");
            let drag = vcx
                .debug_bounds("title-bar-drag-area")
                .expect("title-bar-drag-area rendered");
            let min = vcx
                .debug_bounds("window-button-minimize")
                .expect("minimize rendered");
            let max = vcx
                .debug_bounds("window-button-maximize")
                .expect("maximize rendered");
            let close = vcx
                .debug_bounds("window-button-close")
                .expect("close rendered");
            let min_face = vcx.debug_bounds("minimize-face").expect("minimize face");
            let max_face = vcx.debug_bounds("maximize-face").expect("maximize face");
            let close_face = vcx.debug_bounds("close-face").expect("close face");

            assert_eq!(
                vcx.debug_bounds("title-bar-controls-divider").is_some(),
                expect_divider,
                "{label} @ {rem_px}px: unexpected right divider state"
            );

            let slots = [("minimize", min), ("maximize", max), ("close", close)];
            let faces = [
                ("minimize-face", min_face, min),
                ("maximize-face", max_face, max),
                ("close-face", close_face, close),
            ];

            for (name, bounds) in slots {
                assert!(
                    f32::from(bounds.left()) >= f32::from(bar.left()) - 0.5
                        && f32::from(bounds.right()) <= f32::from(bar.right()) + 0.5
                        && f32::from(bounds.top()) >= f32::from(bar.top()) - 0.5
                        && f32::from(bounds.bottom()) <= f32::from(bar.bottom()) + 0.5,
                    "{label} @ {rem_px}px: {name} {bounds:?} clipped outside {bar:?}"
                );
                assert!(
                    !(bounds.left() < drag.right() && bounds.right() > drag.left()),
                    "{label} @ {rem_px}px: {name} {bounds:?} overlapped drag {drag:?}"
                );
            }

            for (name, face, slot) in faces {
                assert!(
                    f32::from(face.left()) >= f32::from(slot.left()) - 0.5
                        && f32::from(face.right()) <= f32::from(slot.right()) + 0.5
                        && f32::from(face.top()) >= f32::from(bar.top()) - 0.5
                        && f32::from(face.bottom()) <= f32::from(bar.bottom()) + 0.5,
                    "{label} @ {rem_px}px: {name} {face:?} overflowed slot {slot:?} / bar {bar:?}"
                );
            }

            // Every pair of faces must be horizontally disjoint.
            for i in 0..faces.len() {
                for j in (i + 1)..faces.len() {
                    let (na, a, _) = faces[i];
                    let (nb, b, _) = faces[j];
                    assert!(
                        a.right() <= b.left() || b.right() <= a.left(),
                        "{label} @ {rem_px}px: {na} {a:?} overlapped {nb} {b:?}"
                    );
                }
            }

            // Verify relative side placement and order.
            match label {
                "gnome :close" | "empty :" => {
                    assert!(drag.right() <= min.left());
                    assert!(min.right() <= max.left());
                    assert!(max.right() <= close.left());
                }
                "left close:" => {
                    assert!(close.right() <= min.left());
                    assert!(min.right() <= max.left());
                    assert!(max.right() <= drag.left());
                }
                "split close:minimize" => {
                    assert!(close.right() <= drag.left());
                    assert!(drag.right() <= min.left());
                    assert!(min.right() <= max.left());
                }
                _ => unreachable!(),
            }
        }
    }
}

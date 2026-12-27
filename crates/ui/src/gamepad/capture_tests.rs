use gpui_kit::TestAppContext;

use super::*;

#[gpui_kit::test]
fn guard_drop_and_replacement_keep_capture_state_consistent(cx: &mut TestAppContext) {
    let seen = Rc::new(RefCell::new(Vec::<(u8, PadButton)>::new()));
    let s1 = seen.clone();
    let g1 = cx.update(|cx| {
        assert!(!is_capturing(cx));
        capture_buttons(cx, move |button, _, _| {
            s1.borrow_mut().push((1, button));
        })
    });
    cx.update(|cx| {
        assert!(is_capturing(cx));
        assert!(deliver(
            PadButton::East,
            ControllerKind::Xbox,
            PadIdentity::default(),
            cx
        ));
    });

    // Replacing with a second guard keeps capture active even after dropping the first.
    let s2 = seen.clone();
    let g2 = cx.update(|cx| {
        capture_buttons(cx, move |button, _, _| {
            s2.borrow_mut().push((2, button));
        })
    });
    drop(g1);
    cx.update(|cx| {
        assert!(is_capturing(cx));
        assert!(deliver(
            PadButton::LeftShoulder,
            ControllerKind::Xbox,
            PadIdentity::default(),
            cx
        ));
    });

    drop(g2);
    cx.update(|cx| {
        assert!(!is_capturing(cx));
        assert!(!deliver(
            PadButton::South,
            ControllerKind::Xbox,
            PadIdentity::default(),
            cx
        ));
    });

    assert_eq!(
        *seen.borrow(),
        vec![(1, PadButton::East), (2, PadButton::LeftShoulder)]
    );
}

#[gpui_kit::test]
fn dropping_guard_inside_callback_releases_without_reentrancy_panic(cx: &mut TestAppContext) {
    let holder: Rc<RefCell<Option<ButtonCapture>>> = Rc::new(RefCell::new(None));
    let holder_in_cb = holder.clone();
    let captured = Rc::new(Cell::new(None));
    let captured_in_cb = captured.clone();

    let guard = cx.update(|cx| {
        capture_buttons(cx, move |button, _, _| {
            captured_in_cb.set(Some(button));
            *holder_in_cb.borrow_mut() = None;
        })
    });
    *holder.borrow_mut() = Some(guard);

    cx.update(|cx| {
        assert!(is_capturing(cx));
        assert!(deliver(
            PadButton::RightShoulder,
            ControllerKind::Xbox,
            PadIdentity::default(),
            cx
        ));
        assert!(!is_capturing(cx));
        assert!(!deliver(
            PadButton::South,
            ControllerKind::Xbox,
            PadIdentity::default(),
            cx
        ));
    });
    assert_eq!(captured.get(), Some(PadButton::RightShoulder));
}

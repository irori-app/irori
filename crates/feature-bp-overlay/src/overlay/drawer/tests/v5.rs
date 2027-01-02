//! Live performance remains accessible by controller without an external HUD.
use super::super::panel::Control;
use super::*;
use irori_services_media_tuning::performance::{FrameReading, Reading};

#[gpui_kit::test]
fn panel_opens_and_returns_to_each_entry_point(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.live.hud = None;
        for tab in [DrawerTab::Menu, DrawerTab::Performance, DrawerTab::System] {
            v.select_tab(tab, cx);
            let item = DrawerRow::Panel(Control::Open);
            v.restore_focus(Some(item.clone()), cx);
            assert_eq!(v.focused_item(cx), Some(item.clone()));
            v.on_gamepad_input(GamepadInput::Confirm, cx);
            assert_eq!(v.stack.current(), DrawerPane::NativePanel);
            assert_eq!(v.focused_item(cx), Some(DrawerRow::Panel(Control::Scope)));
            v.on_gamepad_input(GamepadInput::Down, cx);
            assert_eq!(v.focused_item(cx), Some(DrawerRow::Panel(Control::Style)));
            v.on_gamepad_input(GamepadInput::Back, cx);
            assert_eq!(v.focused_item(cx), Some(item));
        }
    });
    assert!(result.is_ok());
}
#[gpui_kit::test]
fn preview_uses_real_samples_and_clears_on_loss(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.activate_row(DrawerRow::Panel(Control::Open), cx);
        let mut history = irori_services_media_tuning::performance::FrameWindow::default();
        let Some((fps, low)) = history.record(&[20.; 100]) else {
            panic!("expected a live rate")
        };
        let mut reading = Reading {
            frames: Some(FrameReading {
                fps,
                low,
                ms: 20.,
                source: "X11 Present",
            }),
            ..Default::default()
        };
        reading.system.cpu = Some(23);
        v.history.push(&reading);
        v.sample = reading.system;
        cx.notify()
    });
    assert!(result.is_ok());
    cx.run_until_parked();
    assert!(
        handle
            .update(cx, |v, _, cx| {
                v.reset_samples();
                assert!(v.sample.cpu.is_none());
                cx.notify();
            })
            .is_ok()
    );
}

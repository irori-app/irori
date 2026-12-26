use std::time::{Duration, Instant};

use chrono::NaiveDate;
use gpui_kit::{
    AppContext as _, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px,
    size,
};
use irori_core::{GameId, Runner};
use irori_services::sessions;
use irori_services_backups::{BackupsServiceExt as _, ManualSessionDate};

use super::parse::{
    ManualPrecision, convert_date_input, default_date_input, parse_duration, parse_manual_date,
    parse_positive_duration,
};
use super::{DialogTab, PlaytimeDialog};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

#[test]
fn parses_durations_and_manual_dates_strictly() {
    assert_eq!(parse_duration("12", "30"), Some(12 * 3600 + 30 * 60));
    assert_eq!(parse_duration(" 3 ", ""), Some(3 * 3600));
    assert_eq!(parse_duration("", ""), Some(0));
    assert_eq!(parse_positive_duration("", ""), None);
    assert_eq!(parse_positive_duration("0", "0"), None);
    assert_eq!(parse_positive_duration("0", "45"), Some(45 * 60));
    assert_eq!(parse_duration("1.5", "0"), None);
    assert_eq!(parse_duration("1", "60"), None);
    assert_eq!(parse_duration("-1", "0"), None);
    assert_eq!(parse_duration("10000000000000000", "0"), None);
    assert_eq!(parse_duration("1000000", "0"), Some(1_000_000 * 3600));
    assert_eq!(parse_duration("1000000", "1"), None);

    assert_eq!(
        parse_manual_date(ManualPrecision::Day, "2026-03-15"),
        Some(ManualSessionDate::Day(d("2026-03-15")))
    );
    assert_eq!(parse_manual_date(ManualPrecision::Day, "2026-02-30"), None);
    assert_eq!(parse_manual_date(ManualPrecision::Day, "2026-03"), None);
    assert_eq!(
        parse_manual_date(ManualPrecision::Month, "2026-03"),
        Some(ManualSessionDate::Month {
            year: 2026,
            month: 3
        })
    );
    assert_eq!(parse_manual_date(ManualPrecision::Month, "2026-13"), None);
    assert_eq!(parse_manual_date(ManualPrecision::Month, "2026-00"), None);
    assert_eq!(parse_manual_date(ManualPrecision::Month, "1969-12"), None);

    let today = d("2026-05-18");
    assert_eq!(
        default_date_input(ManualPrecision::Day, today),
        "2026-05-18"
    );
    assert_eq!(default_date_input(ManualPrecision::Month, today), "2026-05");
    assert_eq!(
        convert_date_input("2026-03-15", ManualPrecision::Month, today),
        "2026-03"
    );
    assert_eq!(
        convert_date_input("2026-03", ManualPrecision::Day, today),
        "2026-03-01"
    );
    assert_eq!(
        convert_date_input("2026-05", ManualPrecision::Day, today),
        "2026-05-18"
    );
}

#[gpui_kit::test]
fn playtime_dialog_logs_edits_removes_manual_sessions_and_saves_total(cx: &mut TestAppContext) {
    let env = crate::ui_tests::start(cx);
    let backend = &env.backend;
    sessions::replace_all(&[]).expect("clear sessions");

    let id = GameId::new(Runner::Gog, "playtime-dialog-ui-test");
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(900.), px(700.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, dialog) = cx.update(|cx| {
        let mut entity_out = None;
        let win = gpui_kit::open_window(options, cx, |window, cx| {
            let e = cx.new(|cx| PlaytimeDialog::new(id.clone(), 0, 0, false, window, cx));
            entity_out = Some(e.clone());
            e
        })
        .expect("open window");
        (win.0, entity_out.expect("dialog created"))
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let settle = |vcx: &mut VisualTestContext, rounds: usize| {
        for _ in 0..rounds {
            vcx.run_until_parked();
            vcx.update(|w, cx| {
                w.refresh();
                let _ = w.draw(cx);
            });
            std::thread::sleep(Duration::from_millis(15));
        }
    };
    let wait_for = |vcx: &mut VisualTestContext, cond: &dyn Fn(&mut VisualTestContext) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            settle(vcx, 2);
            if cond(vcx) {
                return;
            }
        }
        panic!("timed out waiting for playtime dialog async update");
    };

    wait_for(&mut vcx, &|vcx| {
        vcx.update(|_, cx| !dialog.read(cx).loading_entries)
    });

    // Switch to Sessions tab and add a Date-precision manual session (2h 30m on 2026-03-15).
    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.set_tab(DialogTab::Sessions, window, cx);
            d.date_input
                .update(cx, |s, cx| s.set_value("2026-03-15", window, cx));
            d.log_hours.update(cx, |s, cx| s.set_value("2", window, cx));
            d.log_minutes
                .update(cx, |s, cx| s.set_value("30", window, cx));
            d.save_manual_entry(window, cx);
        });
    });
    wait_for(&mut vcx, &|vcx| {
        vcx.update(|_, cx| dialog.read(cx).entries.len() == 1 && !dialog.read(cx).saving)
    });
    assert_eq!(
        backend
            .userdata
            .snapshot()
            .playtime
            .get(&id.key())
            .unwrap()
            .total_minutes,
        150
    );

    // Switch to Month precision and log 10h for 2026-04.
    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.set_precision(ManualPrecision::Month, window, cx);
            d.date_input
                .update(cx, |s, cx| s.set_value("2026-04", window, cx));
            d.log_hours
                .update(cx, |s, cx| s.set_value("10", window, cx));
            d.log_minutes
                .update(cx, |s, cx| s.set_value("0", window, cx));
            d.save_manual_entry(window, cx);
        });
    });
    wait_for(&mut vcx, &|vcx| {
        vcx.update(|_, cx| dialog.read(cx).entries.len() == 2 && !dialog.read(cx).saving)
    });
    assert_eq!(
        backend
            .userdata
            .snapshot()
            .playtime
            .get(&id.key())
            .unwrap()
            .total_minutes,
        750
    );

    // Edit the March entry from 2h 30m to 3h 0m.
    let march_entry = backend
        .list_manual_sessions(&id)
        .into_iter()
        .find(|e| matches!(e.date, ManualSessionDate::Day(_)))
        .expect("march day entry");
    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.start_editing(&march_entry, window, cx);
            d.log_hours.update(cx, |s, cx| s.set_value("3", window, cx));
            d.log_minutes
                .update(cx, |s, cx| s.set_value("0", window, cx));
            d.save_manual_entry(window, cx);
        });
    });
    wait_for(&mut vcx, &|vcx| {
        vcx.update(|_, cx| !dialog.read(cx).saving && dialog.read(cx).editing_id.is_none())
            && backend
                .userdata
                .snapshot()
                .playtime
                .get(&id.key())
                .is_some_and(|r| r.total_minutes == 780)
    });

    // Remove the edited day entry; only the 10h month entry remains.
    let edited_day = backend
        .list_manual_sessions(&id)
        .into_iter()
        .find(|e| matches!(e.date, ManualSessionDate::Day(_)))
        .expect("edited day entry");
    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.remove_manual_entry(edited_day.id.clone(), window, cx);
        });
    });
    wait_for(&mut vcx, &|vcx| {
        vcx.update(|_, cx| dialog.read(cx).entries.len() == 1 && !dialog.read(cx).saving)
    });
    assert_eq!(
        backend
            .userdata
            .snapshot()
            .playtime
            .get(&id.key())
            .unwrap()
            .total_minutes,
        600
    );

    // Switch back to Total tab and verify hours reflects 10h, then save an override to 12h.
    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.set_tab(DialogTab::Total, window, cx);
            assert_eq!(d.hours.read(cx).value().as_ref(), "10");
            d.hours.update(cx, |s, cx| s.set_value("12", window, cx));
            d.save_total(window, cx);
        });
    });
    wait_for(&mut vcx, &|_| {
        backend
            .userdata
            .snapshot()
            .playtime
            .get(&id.key())
            .is_some_and(|r| r.total_minutes == 720)
    });
    assert_eq!(
        backend.userdata.snapshot().playtime_adjust.get(&id.key()),
        Some(&(2 * 3600))
    );
}

#[gpui_kit::test]
fn open_playtime_dialog_modal_validates_hours_and_closes_on_enter(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;

    let env = crate::ui_tests::start(cx);
    let backend = &env.backend;
    sessions::replace_all(&[]).expect("clear sessions");

    let id = GameId::new(Runner::Gog, "2");
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(960.), px(720.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let root = cx.new(|_| gpui_kit::Empty);
            cx.new(|cx| gpui_kit::component::Root::new(root, window, cx))
        })
        .expect("open root window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let redraw = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    };

    vcx.update(|window, cx| super::open_playtime_dialog(id.clone(), window, cx));
    redraw(&mut vcx);
    redraw(&mut vcx);
    assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));

    // Hours input is focused on open; invalid input keeps dialog open.
    vcx.update(|window, cx| {
        let focused = window
            .focused_input(cx)
            .expect("playtime hours input focused on open");
        focused
            .as_input()
            .expect("hours InputState")
            .update(cx, |s, cx| s.set_value("not-a-number", window, cx));
    });
    redraw(&mut vcx);
    vcx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::input::Enter {
                secondary: false,
                shift: false,
            }),
            cx,
        );
    });
    redraw(&mut vcx);
    assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));

    // Valid hours saves and closes the modal.
    vcx.update(|window, cx| {
        let focused = window
            .focused_input(cx)
            .expect("playtime hours input still focused");
        focused
            .as_input()
            .expect("hours InputState")
            .update(cx, |s, cx| s.set_value("12", window, cx));
    });
    redraw(&mut vcx);
    vcx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::input::Enter {
                secondary: false,
                shift: false,
            }),
            cx,
        );
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while vcx.update(|w, cx| w.has_active_dialog(cx)) {
        assert!(Instant::now() < deadline, "playtime dialog did not close");
        redraw(&mut vcx);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        backend
            .userdata
            .snapshot()
            .playtime
            .get(&id.key())
            .map(|p| p.total_minutes),
        Some(12 * 60)
    );
}

use super::*;
use gpui_kit::{TestAppContext, VisualTestContext, px, size};

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn about_tools_are_collapsible_and_display_column_reflows(cx: &mut TestAppContext) {
    let (window, panel) = crate::ui_tests::open(cx, |_, cx| {
        let mut p = AboutSystemPanel::new(cx);
        let mut info = SystemInfo::default();
        info.software.wine = Some("11".into());
        p.info = Some(Arc::new(info));
        p
    });
    let mut vcx = VisualTestContext::from_window(window, cx);
    for width in [1440., 960., 1920.] {
        vcx.simulate_resize(size(px(width), px(1500.)));
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        assert!(
            vcx.debug_bounds("about-tools-body").is_none(),
            "Gaming tools should start collapsed"
        );
        let trigger = vcx.debug_bounds("about-tools-summary").unwrap();
        let gpu = vcx.debug_bounds("about-graphics-column").unwrap();
        let report = vcx.debug_bounds("about-report").unwrap();
        if width == 960. {
            assert!(trigger.bottom() <= gpu.top());
        } else {
            assert!(trigger.right() <= gpu.left());
            assert!(
                report.top() >= gpu.bottom(),
                "Help & feedback should span below both hardware columns on wide screens"
            );
        }
        for expected in [true, false] {
            vcx.simulate_click(trigger.center(), Default::default());
            vcx.run_until_parked();
            vcx.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            });
            assert_eq!(vcx.debug_bounds("about-tools-body").is_some(), expected);
        }
    }
    assert!(vcx.read(|cx| panel.read(cx).info.is_some()));
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let bounds = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    vcx.simulate_click(bounds.center(), Default::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
}

#[gpui_kit::test]
fn about_feedback_allows_review_and_cancel_without_opening_a_browser(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let (window, panel) = crate::ui_tests::open(cx, |_, cx| AboutSystemPanel::new(cx));
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut vcx = VisualTestContext::from_window(window, cx);
    vcx.simulate_resize(size(px(1440.), px(1300.)));
    for way in [Feedback::Idea, Feedback::Question, Feedback::Report] {
        vcx.update(|window, cx| {
            if way == Feedback::Report {
                draft::edit(
                    way,
                    "bug",
                    feedback::report_body(&Default::default()),
                    window,
                    cx,
                );
            } else {
                panel.update(cx, |p, cx| p.open_feedback(way, window, cx));
            }
        });
        vcx.run_until_parked();
        click(&mut vcx, "about-review-draft");
        assert!(vcx.debug_bounds("review-accept").is_some());
        click(&mut vcx, "review-cancel");
        assert!(vcx.debug_bounds("review-accept").is_none());
        click(&mut vcx, "about-cancel-draft");
        assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    }
}

#[gpui_kit::test]
fn about_version_copies_build_and_reset_works_without_highlighting(cx: &mut TestAppContext) {
    let (window, _panel) = crate::ui_tests::open(cx, |_, cx| AppUpdatePanel::new(cx));
    let mut vcx = VisualTestContext::from_window(window, cx);
    let default = crate::changed_defaults::default_app().check_for_app_updates;
    vcx.update(|window, cx| {
        irori_ui::models(cx).app_update.clone().update(cx, |m, cx| {
            m.status.kind = irori_services::InstallKind::Manual;
            cx.notify();
        });
        let backend = irori_ui::backend(cx);
        backend.settings.update_app(|s| {
            s.ui.highlight_changed_settings = false;
            s.check_for_app_updates = !default;
        });
        irori_ui::models(cx).settings.clone().update(cx, |m, cx| {
            m.app = backend.settings.app();
            cx.notify();
        });
        window.refresh();
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    click(&mut vcx, "about-copy-version");
    assert!(vcx.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|c| c.text())
            .is_some_and(|s| s.contains(env!("CARGO_PKG_VERSION")))
    }));
    click(&mut vcx, "reset-iroriCheckForAppUpdates");
    assert_eq!(
        vcx.read(|cx| irori_ui::backend(cx).settings.app().check_for_app_updates),
        default
    );
}

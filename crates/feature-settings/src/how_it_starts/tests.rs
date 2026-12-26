use super::*;
use gpui_kit::{TestAppContext, VisualTestContext, px, size};
use irori_core::Runner;

#[gpui_kit::test]
fn launch_preview_expands_arguments_and_copies_the_masked_command(cx: &mut TestAppContext) {
    let how = HowItStarts {
        command: vec![
            "/tmp/Game with spaces".into(),
            "--language".into(),
            "pt BR".into(),
        ],
        env: vec![("STORE_TOKEN".into(), "***".into())],
        masked: 1,
        ..Default::default()
    };
    let expected = how.as_command();
    let (handle, _) = crate::ui_tests::open(cx, move |_, cx| HowItStartsPanel {
        id: GameId::new(Runner::Sideload, "preview"),
        load: Load::Ready(how),
        revision: 0,
        pending: None,
        refresh_focus: cx.focus_handle(),
        refreshed: false,
        expanded: false,
        cmd_expanded: false,
        vars_expanded: false,
        scroll: UniformListScrollHandle::new(),
        _subscriptions: vec![],
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(450.), px(920.)));
    vcx.run_until_parked();
    let click = |vcx: &mut VisualTestContext, id: &'static str| {
        let bounds = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("Missing {id}"));
        assert!(
            bounds.left() >= px(0.) && bounds.right() <= px(450.),
            "{id}: {bounds:?}"
        );
        vcx.simulate_click(bounds.center(), Default::default());
        vcx.run_until_parked();
    };
    assert!(vcx.debug_bounds("how-it-starts-copy").is_none());
    click(&mut vcx, "how-toggle");
    assert!(vcx.debug_bounds("how-it-starts-refresh").is_some());
    assert!(vcx.debug_bounds("how-it-starts-cmd").is_some());
    assert!(vcx.debug_bounds("how-it-starts-parts").is_none());
    click(&mut vcx, "how-it-starts-details");
    assert!(vcx.debug_bounds("how-it-starts-parts").is_some());
    click(&mut vcx, "how-it-starts-details");
    assert!(vcx.debug_bounds("how-it-starts-parts").is_none());
    click(&mut vcx, "how-it-starts-vars");
    click(&mut vcx, "how-it-starts-copy");
    assert_eq!(
        vcx.read_from_clipboard().and_then(|clip| clip.text()),
        Some(expected)
    );
}

#[gpui_kit::test]
fn launch_manual_refresh_keeps_focus_and_detail_disclosures(cx: &mut TestAppContext) {
    let ready = || HowItStarts {
        command: vec!["test.exe".into(), "--lang".into(), "fr".into()],
        env: vec![("LANG".into(), "fr".into())],
        ..Default::default()
    };
    let (handle, panel) = crate::ui_tests::open(cx, move |_, cx| HowItStartsPanel {
        id: GameId::new(Runner::Sideload, "preview-refresh"),
        load: Load::Ready(ready()),
        revision: 0,
        pending: None,
        refresh_focus: cx.focus_handle(),
        refreshed: false,
        expanded: true,
        cmd_expanded: true,
        vars_expanded: true,
        scroll: UniformListScrollHandle::new(),
        _subscriptions: vec![],
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(480.), px(900.)));
    vcx.run_until_parked();
    let button = vcx.debug_bounds("how-it-starts-refresh").unwrap();
    vcx.simulate_click(button.center(), Default::default());
    // The test backend has no installed title. Complete its request using
    // the same callback with a known successful command.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.pending = None;
            p.accept_preview(true, Err(anyhow::anyhow!("test unavailable")));
            assert!(matches!(p.load, Load::Failed(_)));
            assert!(!p.refreshed);
            p.accept_preview(true, Ok(ready()));
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("preview-refreshed").is_some());
    assert!(vcx.debug_bounds("how-it-starts-parts").is_some());
    vcx.update(|window, cx| {
        let p = panel.read(cx);
        assert!(p.refresh_focus.is_focused(window));
        assert!(p.expanded && p.cmd_expanded && p.vars_expanded);
    });
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    vcx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("preview-refreshed").is_none());
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.pending = None;
            p.accept_preview(false, Ok(ready()));
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("preview-refreshed").is_none());
}

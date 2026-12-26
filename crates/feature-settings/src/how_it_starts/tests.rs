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
    let (handle, _) = crate::ui_tests::open(cx, move |_, _| HowItStartsPanel {
        id: GameId::new(Runner::Sideload, "preview"),
        load: Load::Ready(how),
        revision: 0,
        pending: None,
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

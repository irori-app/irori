use super::*;
#[test]
fn failed_data_preserves_the_control_labels() {
    for sample in [Sample::Loading, Sample::Error, Sample::Empty] {
        for kind in [
            Kind::Filters,
            Kind::Links,
            Kind::Shortcuts,
            Kind::Groups,
            Kind::Rows,
        ] {
            assert!(status(kind, sample).is_none());
        }
    }
}

#[test]
fn focus_uses_one_visible_interactive_block_in_resolved_order() {
    let doc = Preset::Compact
        .scene(Template::Home)
        .prepare("screen.home")
        .unwrap();
    let mut ws = Workspace::default();
    let plan = geometry::resolve(
        &doc,
        viewport(1280, 100, 16.),
        ws.facts(),
        &Default::default(),
        geometry::intrinsic,
    )
    .unwrap();
    assert_eq!(focused(&plan, &ws), None);
    ws.sample = Sample::Focus;
    let mut nodes = plan.nodes.iter().filter(|p| p.kind.interactive());
    let first = nodes.next().unwrap().id;
    let second = nodes.next().unwrap().id;
    assert_eq!(focused(&plan, &ws), Some(first));
    ws.selected = second.to_owned();
    assert_eq!(focused(&plan, &ws), Some(second));
    ws.selected = "absent".to_owned();
    assert_eq!(focused(&plan, &ws), Some(first));
}

#[test]
fn portable_editing_narrows_only_wide_samples_and_preserves_preview_settings() {
    let mut ws = Workspace {
        zoom: 100,
        variant: Some("portable".into()),
        ..Default::default()
    };
    ws.preset_width = Some(2560);
    assert_eq!(ws.sample_size(1280, 16.), (960, 600));
    assert_eq!(ws.sample_width(1200, 16.), 960);
    assert_eq!(ws.sample_width(1199, 16.), 1199);
    assert_eq!(ws.sample_width(1280, 18.), 1280);
    ws.zoom = 75;
    assert_eq!(ws.sample_width(1920, 16.), 720);
    ws.pane = Pane::Preview;
    assert_eq!(ws.sample_size(1920, 16.), (1920, 540));
    ws.pane = Pane::Design;
    ws.variant = None;
    assert_eq!(ws.sample_width(1920, 16.), 1920);
}

#[test]
fn target_width_uses_one_zoom_and_an_exclusive_portable_breakpoint() {
    let portable = Conditions {
        below_rem: Some(75),
        ..Default::default()
    };
    for (px, rem, zoom, expected) in [
        (1199, 16., 100, true),
        (1200, 16., 100, false),
        (1201, 16., 100, false),
        (1280, 16., 100, false),
        (1280, 18., 100, true),
        (1280, 16., 150, true),
    ] {
        let facts = Facts {
            usable_rem: viewport(px, zoom, rem).usable_rem(),
            ..Default::default()
        };
        assert_eq!(portable.matches(facts), expected);
    }
    assert_eq!(height(1280, None), 800);
    assert_eq!(height(2520, None), 1080);
    assert_eq!(height(2560, None), 720);
    assert_eq!(height(2576, Some(2560)), 725);
    assert_eq!(height(1296, Some(1280)), 810);
    assert_eq!(height(2560, Some(1920)), 1440);
}

use gpui::{
    Font, TAFFY_SHRINK_THRESHOLD, TestAppContext, TextRun, px,
    test_taffy_clear_drops_measured_contexts, test_taffy_clear_shrinks_dense_frame,
};

#[test]
fn taffy_clear_drops_measured_contexts_below_shrink_threshold() {
    let (dropped, remaining_nodes) = test_taffy_clear_drops_measured_contexts();
    assert!(
        dropped,
        "clear() must release NodeContext closures even below TAFFY_SHRINK_THRESHOLD"
    );
    assert_eq!(remaining_nodes, 0);
}

#[test]
fn taffy_clear_shrinks_buffers_after_dense_frame() {
    let (remaining_nodes, max_aux_capacity) =
        test_taffy_clear_shrinks_dense_frame(TAFFY_SHRINK_THRESHOLD + 256);
    assert_eq!(remaining_nodes, 0);
    assert_eq!(max_aux_capacity, 0);
}

#[test]
fn shape_text_does_not_overallocate_decoration_runs() {
    let mut cx = TestAppContext::single();
    let (_window, cx) = cx.add_window_view(|_, _| gpui::Empty);
    cx.update(|window, _| {
        let text_system = window.text_system();
        let font = Font {
            family: ".SystemUIFont".into(),
            ..Default::default()
        };
        let runs = [TextRun {
            len: 11,
            font,
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        let lines = text_system
            .shape_text("hello world".into(), px(14.0), &runs, None, None)
            .expect("shape_text should succeed");
        assert_eq!(lines.len(), 1);
        let (len, cap) = lines[0].decoration_runs_len_and_capacity();
        assert_eq!(len, 1);
        assert!(
            cap <= 4,
            "expected tight decoration_runs capacity, got {cap}"
        );

        let empty_lines = text_system
            .shape_text("".into(), px(14.0), &[], None, None)
            .expect("empty shape_text should succeed");
        assert_eq!(empty_lines.len(), 1);
        assert_eq!(empty_lines[0].decoration_runs_len_and_capacity(), (0, 0));
    });
}

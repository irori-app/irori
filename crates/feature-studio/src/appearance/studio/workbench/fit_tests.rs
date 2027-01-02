use super::frame_new;
#[test]
fn responsive_columns_keep_the_stage_usable() {
    for w in [59., 71., 80., 106., 284.] {
        let full = frame_new(w, 45., false, false, false);
        let design = frame_new(w, 45., true, true, false);
        let motion = frame_new(w, 45., true, true, true);
        assert!(design.canvas >= 22. && design.tree >= 10. && design.inspector >= 17.);
        assert!((design.canvas + design.tree + design.inspector + 1.5 - full.canvas).abs() < 0.001);
        assert_eq!(design.timeline, 0.);
        assert!(motion.timeline > 0. && motion.timeline < motion.height / 2.);
    }
    let small = frame_new(43., 28., false, true, true);
    assert_eq!((small.tree, small.inspector, small.timeline), (0., 0., 0.));
    assert_eq!(
        frame_new(300., 80., false, false, false).canvas,
        frame_new(110., 60., false, false, false).canvas
    );
}
